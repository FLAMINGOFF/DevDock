//! 扫描一个工作区。
//!
//! 顺序为：发现目录、写入项目、核实已许可的仓库、匹配资料、核对缺失项。每一步只写入已经
//! 核实的内容，中途取消或部分失败时，其余记录保持原样。

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use futures_util::{StreamExt, stream};
use serde::Serialize;
use tokio_util::sync::CancellationToken;
use ts_rs::TS;

use super::access::containing;
use super::repository::display_under;
use super::updates::Change;
use super::{App, blocking};
use crate::adapters::fs::discover::{Discovery, FoundProject, GitMarker, Issue, Skipped, discover};
use crate::adapters::fs::{self, Presence};
use crate::adapters::sqlite::NewProject;
use crate::domain::catalog::{GitAccess, Project, Root};
use crate::domain::ids::{ProjectId, RootId};
use crate::domain::location::PathKey;
use crate::domain::marker::Marker;
use crate::domain::scan::Generation;
use crate::error::{AppError, AppResult};

pub type ScanSink = Arc<dyn Fn(ScanEvent) + Send + Sync>;

#[derive(Debug, Clone, Serialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ScanEvent {
    Started {
        root_id: RootId,
        generation: u64,
    },
    /// 已检查的目录数与发现的项目数。
    Progress {
        generation: u64,
        folders: usize,
        projects: usize,
    },
    /// 某个项目核实完毕，可以重新读取。
    Verified {
        generation: u64,
        project_id: ProjectId,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum Completeness {
    Complete,
    /// 有目录读取失败，详见 `issues`。
    Partial,
    Cancelled,
}

/// 一轮扫描的结果，供「扫描结果」页展示。
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ScanReport {
    pub root_id: RootId,
    pub generation: u64,
    pub finished_ms: i64,
    pub completeness: Completeness,
    pub projects: Vec<ScannedProject>,
    pub folders: Vec<ScannedFolder>,
    pub skipped: Vec<Skipped>,
    pub missing: Vec<MissingItem>,
    pub issues: Vec<Issue>,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ScannedProject {
    pub project_id: ProjectId,
    pub name: String,
    pub rel: String,
    pub markers: Vec<Marker>,
    pub git_access: GitAccess,
    /// 根据 `.git` 文件推断属于本仓库的目录。许可后由 Git 核实。
    pub linked: Vec<String>,
}

impl ScannedProject {
    fn new(project: &Project, rel: String, linked: Vec<String>) -> Self {
        Self {
            project_id: project.id.clone(),
            name: project.name.clone(),
            rel,
            markers: project.markers.clone(),
            git_access: project.git_access,
            linked,
        }
    }
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ScannedFolder {
    pub rel: String,
    /// 已作为资料出现在这些项目中。
    pub material_of: Vec<ProjectId>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum MissingKind {
    Project,
    Worktree,
    Material,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct MissingItem {
    pub kind: MissingKind,
    pub project_id: ProjectId,
    pub display_path: String,
}

/// 每个根最新一轮扫描的代数与取消句柄。
#[derive(Default)]
pub(super) struct Registry(Mutex<HashMap<RootId, Slot>>);

struct Slot {
    ticket: Ticket,
    running: bool,
    started: SystemTime,
}

#[derive(Clone)]
struct Ticket {
    generation: Generation,
    cancel: CancellationToken,
}

impl Registry {
    fn begin(&self, root: &RootId) -> Ticket {
        let mut slots = self.0.lock().unwrap();
        let generation = match slots.get(root) {
            Some(previous) => {
                previous.ticket.cancel.cancel();
                previous.ticket.generation.next()
            }
            None => Generation::first(),
        };
        let ticket = Ticket {
            generation,
            cancel: CancellationToken::new(),
        };
        slots.insert(
            root.clone(),
            Slot {
                ticket: ticket.clone(),
                running: true,
                started: SystemTime::now(),
            },
        );
        ticket
    }

    /// 已有更新的一轮时，旧的一轮结束不影响状态。
    fn finish(&self, root: &RootId, ticket: &Ticket) {
        if ticket.generation.is_current()
            && let Some(slot) = self.0.lock().unwrap().get_mut(root)
        {
            slot.running = false;
        }
    }

    pub fn cancel(&self, root: &RootId) {
        if let Some(slot) = self.0.lock().unwrap().get(root) {
            slot.ticket.cancel.cancel();
        }
    }

    /// 最近一轮扫描开始的时刻，用来和文件系统记录的修改时间比较。
    pub fn last_started(&self, root: &RootId) -> Option<SystemTime> {
        let slots = self.0.lock().unwrap();
        slots.get(root).map(|slot| slot.started)
    }

    pub fn is_running(&self, root: &RootId) -> bool {
        self.0
            .lock()
            .unwrap()
            .get(root)
            .is_some_and(|slot| slot.running)
    }
}

/// 一轮正在进行的扫描。无论成功、出错还是中途放弃，结束时都会更新状态并通知界面。
struct Running<'a> {
    app: &'a App,
    root: RootId,
    ticket: Ticket,
}

impl<'a> Running<'a> {
    fn begin(app: &'a App, root: &RootId) -> Self {
        let running = Self {
            app,
            root: root.clone(),
            ticket: app.scans.begin(root),
        };
        running.announce();
        running
    }

    fn announce(&self) {
        self.app.updates.publish(Change::Scan {
            root_id: self.root.clone(),
            running: self.app.scans.is_running(&self.root),
        });
    }
}

impl Drop for Running<'_> {
    fn drop(&mut self) {
        self.app.scans.finish(&self.root, &self.ticket);
        // 中途出错时，已核实的部分也写进了数据库。
        self.app.updates.publish(Change::Catalog);
        self.announce();
    }
}

impl App {
    pub fn cancel_scan(&self, root: &RootId) {
        self.scans.cancel(root);
    }

    /// 最近一轮扫描的报告。应用重启后为空，直到再次扫描。
    pub fn last_report(&self, root: &RootId) -> Option<ScanReport> {
        self.session.lock().unwrap().reports.get(root).cloned()
    }

    pub async fn scan_root(&self, root: &RootId, sink: ScanSink) -> AppResult<ScanReport> {
        let root = self.store.root(root).await?;
        let running = Running::begin(self, &root.id);
        let report = self.scan(&root, &running.ticket, sink).await?;
        // 文件名索引只影响搜索，建立失败时搜索会标明结果不完整。
        let _ = self.index_materials().await;
        Ok(report)
    }

    async fn scan(&self, root: &Root, ticket: &Ticket, sink: ScanSink) -> AppResult<ScanReport> {
        let number = ticket.generation.number();
        sink(ScanEvent::Started {
            root_id: root.id.clone(),
            generation: number,
        });

        let discovery = self.enumerate(root, ticket, &sink).await?;
        let (main, linked) = self.group_linked(discovery.projects).await?;
        let mut issues = discovery.issues;
        let mut cancelled = discovery.cancelled;

        let writer = self.store.scan_writer(ticket.generation.clone());
        self.follow_case_renames(root, &main).await?;
        let rows = writer
            .apply_projects(
                &root.id,
                main.iter()
                    .map(|item| NewProject {
                        key: item.key.clone(),
                        display_path: display_under(root, &item.key),
                        markers: item.markers.clone(),
                    })
                    .collect(),
            )
            .await?;

        // 核实已许可的仓库。未许可的项目到此为止，不会运行任何 Git 命令。
        let allowed: Vec<Project> = rows
            .iter()
            .flatten()
            .filter(|project| project.git_access == GitAccess::Allowed)
            .cloned()
            .collect();
        let mut verified = stream::iter(allowed)
            .map(|project| async {
                if ticket.cancel.is_cancelled() {
                    return None;
                }
                let outcome = self
                    .verify_repository(&project, &ticket.generation, false)
                    .await;
                Some((project, outcome))
            })
            .buffer_unordered(4);
        let mut parents = HashSet::new();
        while let Some(result) = verified.next().await {
            match result {
                None => cancelled = true,
                Some((project, Ok(project_id))) => {
                    parents.extend(project.key.parent());
                    sink(ScanEvent::Verified {
                        generation: number,
                        project_id,
                    });
                }
                Some((_, Err(error))) if !ticket.generation.is_current() => return Err(error),
                Some((project, Err(error))) => issues.push(issue_for(root, &project.key, error)),
            }
        }
        drop(verified);

        for parent in parents {
            if cancelled || ticket.cancel.is_cancelled() {
                cancelled = true;
                break;
            }
            let siblings: Vec<_> = discovery
                .folders
                .iter()
                .filter(|folder| folder.key.parent().as_ref() == Some(&parent))
                .cloned()
                .collect();
            if let Err(error) = self
                .match_folders(&parent, &siblings, &ticket.generation)
                .await
            {
                if !ticket.generation.is_current() {
                    return Err(error);
                }
                issues.push(issue_for(root, &parent, error));
            }
        }

        let finished_ms = self.clock.now_ms();
        if !cancelled {
            writer.finish_scan(&root.id, finished_ms).await?;
        }
        let completeness = match (cancelled, issues.is_empty()) {
            (true, _) => Completeness::Cancelled,
            (false, false) => Completeness::Partial,
            (false, true) => Completeness::Complete,
        };
        let known = self.known_in(root).await?;
        let mut projects: Vec<_> = main
            .into_iter()
            .filter_map(|item| {
                let linked = linked.get(&item.key).cloned().unwrap_or_default();
                Some(ScannedProject::new(known.at(&item.key)?, item.rel, linked))
            })
            .collect();
        let mut folders = Vec::new();
        for folder in discovery.folders {
            // 手工登记过的普通目录算作项目，其余才列为可登记的目录。
            match known.at(&folder.key) {
                Some(project) => projects.push(ScannedProject::new(project, folder.rel, vec![])),
                None if known.covers(root, &folder.key) => {}
                None => folders.push(ScannedFolder {
                    material_of: known
                        .material_of
                        .get(&folder.key)
                        .cloned()
                        .unwrap_or_default(),
                    rel: folder.rel,
                }),
            }
        }
        let report = ScanReport {
            root_id: root.id.clone(),
            generation: number,
            finished_ms,
            completeness,
            projects,
            folders,
            skipped: discovery.skipped,
            missing: known.missing,
            issues,
        };
        if ticket.generation.is_current() {
            let mut session = self.session.lock().unwrap();
            session.reports.insert(root.id.clone(), report.clone());
        }
        Ok(report)
    }

    async fn enumerate(
        &self,
        root: &Root,
        ticket: &Ticket,
        sink: &ScanSink,
    ) -> AppResult<Discovery> {
        let (key, limits) = (root.key.clone(), self.limits.clone());
        let (ticket, sink) = (ticket.clone(), Arc::clone(sink));
        blocking(move || {
            // 根不可用时直接报告，不把里面的项目当成已删除。
            fs::verify(&key, &key).map_err(|error| {
                AppError::new(error.code(), format!("工作区暂时无法访问。{error}"))
            })?;
            Ok::<_, AppError>(discover(
                &key,
                &limits,
                &|| ticket.cancel.is_cancelled(),
                &|folders, projects| {
                    sink(ScanEvent::Progress {
                        generation: ticket.generation.number(),
                        folders,
                        projects,
                    });
                },
            ))
        })
        .await
    }

    /// 把 `.git` 文件指向已知主仓库的目录并到主项目下，避免一个仓库出现多张卡片。
    async fn group_linked(
        &self,
        found: Vec<FoundProject>,
    ) -> AppResult<(Vec<FoundProject>, HashMap<PathKey, Vec<String>>)> {
        let mut owners: HashMap<PathKey, PathKey> = HashMap::new();
        for project in self.store.projects().await? {
            if project.markers.contains(&Marker::Git) {
                owners.insert(project.key.child(".git"), project.key);
            }
        }
        for item in &found {
            let common = match &item.git {
                Some(GitMarker::Directory) => item.key.child(".git"),
                Some(GitMarker::Elsewhere { git_dir: Some(dir) }) => dir.clone(),
                _ => continue,
            };
            owners.insert(common, item.key.clone());
        }
        let mut main = Vec::new();
        let mut linked: HashMap<PathKey, Vec<String>> = HashMap::new();
        for item in found {
            match &item.git {
                Some(GitMarker::Linked { common }) if owners.contains_key(common) => linked
                    .entry(owners[common].clone())
                    .or_default()
                    .push(item.rel),
                _ => main.push(item),
            }
        }
        Ok((main, linked))
    }

    /// 只改了大小写的目录沿用原来的项目。两种写法是否为同一目录由文件系统判断。
    async fn follow_case_renames(&self, root: &Root, found: &[FoundProject]) -> AppResult<()> {
        for project in self.store.projects().await? {
            let Some(renamed) = found
                .iter()
                .find(|item| project.key.differs_only_by_case(&item.key))
            else {
                continue;
            };
            let old = project.key.clone();
            let actual =
                blocking(move || Ok::<_, AppError>(fs::locate(old.as_path()).ok())).await?;
            if actual.as_ref() == Some(&renamed.key) {
                self.store
                    .rekey_project(
                        &project.id,
                        &renamed.key,
                        &display_under(root, &renamed.key),
                    )
                    .await?;
            }
        }
        Ok(())
    }

    /// 汇总该根已登记的内容，并逐项核对目录是否还在。
    async fn known_in(&self, root: &Root) -> AppResult<Known> {
        let roots = self.store.roots().await?;
        let mut known = Known::default();
        let mut expected = Vec::new();
        for project in self.store.projects().await? {
            if project.root_id != root.id {
                continue;
            }
            let mut expect = |kind, key: &PathKey, display_path: &str| {
                if let Some(base) = containing(&roots, key) {
                    let item = MissingItem {
                        kind,
                        project_id: project.id.clone(),
                        display_path: display_path.to_owned(),
                    };
                    expected.push((base.key.clone(), key.clone(), item));
                }
            };
            expect(MissingKind::Project, &project.key, &project.display_path);
            for item in self.store.worktrees(&project.id).await? {
                if item.key != project.key {
                    expect(MissingKind::Worktree, &item.key, &item.display_path);
                }
            }
            for item in self.store.links(&project.id).await? {
                expect(MissingKind::Material, &item.key, &item.display_path);
                known
                    .material_of
                    .entry(item.key)
                    .or_default()
                    .push(project.id.clone());
            }
            known.projects.push(project);
        }
        known.missing = blocking(move || {
            Ok::<_, AppError>(
                expected
                    .into_iter()
                    .filter(|(base, key, _)| fs::presence(base, key) == Presence::Missing)
                    .map(|(_, _, item)| item)
                    .collect(),
            )
        })
        .await?;
        Ok(known)
    }
}

#[derive(Default)]
struct Known {
    projects: Vec<Project>,
    material_of: HashMap<PathKey, Vec<ProjectId>>,
    missing: Vec<MissingItem>,
}

impl Known {
    fn at(&self, key: &PathKey) -> Option<&Project> {
        self.projects.iter().find(|project| &project.key == key)
    }

    /// 位于某个已登记的项目里面，不需要再单独登记。整个工作区登记为项目时，里面的目录仍然列出。
    fn covers(&self, root: &Root, key: &PathKey) -> bool {
        self.projects
            .iter()
            .any(|project| project.key != root.key && project.key.contains(key))
    }
}

fn issue_for(root: &Root, key: &PathKey, error: AppError) -> Issue {
    Issue {
        rel: root
            .key
            .relative(key)
            .unwrap_or_else(|| key.as_str().to_owned()),
        code: error.code,
        message: error.message,
    }
}
