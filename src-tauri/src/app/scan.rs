//! 扫描一个工作区。
//!
//! 顺序为：发现目录、写入项目、核实已许可的仓库、匹配资料、核对缺失项。每一步只写入已经
//! 核实的内容，中途取消或部分失败时，其余记录保持原样。
//!
//! 工作区可以互相嵌套，一个仓库的工作树也可以分布在几个工作区里。项目只登记一次，报告按目录的
//! 位置列出，不看它最初是从哪个工作区登记的。

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use futures_util::{StreamExt, stream};
use serde::Serialize;
use tokio_util::sync::CancellationToken;
use ts_rs::TS;

use super::material::Matching;
use super::repository::display_under;
use super::updates::Change;
use super::{App, blocking};
use crate::adapters::fs::discover::{Discovery, FoundProject, GitMarker, Issue, Skipped, discover};
use crate::adapters::fs::{self, Presence};
use crate::adapters::sqlite::{NewProject, Registration, StoreError};
use crate::domain::catalog::{Catalog, GitAccess, Membership, Project, Root, containing};
use crate::domain::ids::{ProjectId, RootId};
use crate::domain::location::PathKey;
use crate::domain::marker::Marker;
use crate::domain::scan::Generation;
use crate::error::{AppError, AppResult, ErrorCode};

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
    /// 登记在这个工作区的位置上、目录也还在的全部项目，不论是从哪个工作区登记的。
    pub projects: Vec<ScannedProject>,
    /// 这里的工作树，它的项目在别处或者找不到了。
    pub linked: Vec<LinkedFolder>,
    /// 还没有登记的普通目录。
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
    /// 这个工作区里属于同一仓库的其他目录。许可之前根据 `.git` 文件推断，许可后由 Git 核实。
    pub linked: Vec<String>,
}

impl ScannedProject {
    fn new(project: &Project, rel: String) -> Self {
        Self {
            project_id: project.id.clone(),
            name: project.name.clone(),
            rel,
            markers: project.markers.clone(),
            git_access: project.git_access,
            linked: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct LinkedFolder {
    pub rel: String,
    /// 它归入的项目。
    pub project_id: ProjectId,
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct MissingItem {
    pub kind: MissingKind,
    pub project_id: ProjectId,
    pub display_path: String,
}

impl MissingItem {
    /// 找不到的这个位置是否仍然登记着。移除或者改到别处之后，就不必再提。
    pub(super) fn is_registered(&self, catalog: &Catalog) -> bool {
        let id = &self.project_id;
        let here = |path: &str| path == self.display_path;
        match self.kind {
            MissingKind::Project => catalog.project(id).is_some_and(|it| here(&it.display_path)),
            MissingKind::Worktree => catalog.worktrees_of(id).any(|it| here(&it.display_path)),
            MissingKind::Material => catalog.links_of(id).any(|it| here(&it.display_path)),
        }
    }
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

    /// 给用户看的扫描结果：上一轮扫描之后移除、合并或改到别处的，不再列出。
    pub async fn scan_report(&self, root: &RootId) -> AppResult<Option<ScanReport>> {
        let Some(mut report) = self.last_report(root) else {
            return Ok(None);
        };
        let catalog = self.store.catalog().await?;
        let registered = |id: &ProjectId| catalog.project(id).is_some();
        report.projects.retain(|item| registered(&item.project_id));
        report.linked.retain(|item| registered(&item.project_id));
        report.missing.retain(|item| item.is_registered(&catalog));
        Ok(Some(report))
    }

    pub async fn scan_root(&self, root: &RootId, sink: ScanSink) -> AppResult<ScanReport> {
        let root = self.store.root(root).await?;
        let running = Running::begin(self, &root.id);
        let catalog = self.store.catalog().await?;
        let inside = catalog.places().filter(|key| root.key.contains(key));
        self.follow_case(&root.key, inside.cloned().collect())
            .await?;
        let root = self.store.root(&root.id).await?;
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

        // 在列出目录之前领取。扫描期间另外刷新过的项目，以后来的读取为准。
        let reading = self.readings.begin();
        let discovery = self.enumerate(root, ticket, &sink).await?;
        let mut issues = discovery.issues;
        let mut cancelled = discovery.cancelled;
        let groups = self.group(discovery.projects).await?;

        let writer = self.store.scan_writer(&ticket.generation, &reading);
        let rows = writer
            .apply_projects(
                &root.id,
                groups
                    .main
                    .iter()
                    .map(|item| NewProject {
                        key: item.key.clone(),
                        display_path: display_under(root, &item.key),
                        markers: item.markers.clone(),
                        membership: item.membership(),
                    })
                    .collect(),
            )
            .await?;

        // 核实已许可的仓库。未许可的项目到此为止，不会运行任何 Git 命令。
        let mut allowed = Vec::new();
        let mut replaced = HashSet::new();
        for (item, row) in groups.main.iter().zip(rows) {
            match row {
                Registration::Project(project) => allowed.push(project),
                Registration::Worktree => {}
                Registration::Held { project } => {
                    replaced.insert(item.key.clone());
                    issues.push(Issue {
                        rel: item.rel.clone(),
                        code: ErrorCode::RepoChanged,
                        message: format!(
                            "这里原来是「{project}」的工作树，现在换成了别的内容，但还有任务或书签绑定着它。\
                             删除或改绑它们之后再扫描，这里会作为新项目列出。"
                        ),
                    });
                }
            }
        }
        // 工作树的归属项目可能登记在别的工作区。它的工作树有增减，也要一起核实。
        allowed.extend(groups.owners.values().map(|owner| owner.project.clone()));
        allowed.retain(|project| project.git_access == GitAccess::Allowed);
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
        let mut unreadable = HashSet::new();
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
                Some((project, Err(error))) => {
                    issues.push(match groups.owners.get(&project.key) {
                        Some(owner) => Issue {
                            rel: owner.linked[0].clone(),
                            code: error.code,
                            message: format!(
                                "这是「{}」的工作树，但那个仓库没有核实成功。{}",
                                project.name, error.message
                            ),
                        },
                        None => issue_for(root, &project.key, error),
                    });
                    unreadable.insert(project.id);
                }
            }
        }
        drop(verified);

        for parent in parents {
            if ticket.cancel.is_cancelled() {
                break;
            }
            let siblings: Vec<_> = discovery
                .folders
                .iter()
                .filter(|folder| folder.key.parent().as_ref() == Some(&parent))
                .cloned()
                .collect();
            if siblings.is_empty() {
                continue;
            }
            let matching = Matching {
                generation: &ticket.generation,
                reading: &reading,
                cancel: &ticket.cancel,
                unreadable: &unreadable,
            };
            match self.match_folders(&parent, &siblings, matching).await {
                Ok(failed) => {
                    let failed = failed.into_iter();
                    issues.extend(failed.map(|(key, error)| issue_for(root, &key, error)));
                }
                Err(error) if !ticket.generation.is_current() => return Err(error),
                Err(error) => issues.push(issue_for(root, &parent, error)),
            }
        }

        let finished_ms = self.clock.now_ms();
        // 停止的要求可能在任何一步之后到来。写下完成时间之前再看一次。
        cancelled |= ticket.cancel.is_cancelled();
        let completeness = match (cancelled, issues.is_empty()) {
            (true, _) => Completeness::Cancelled,
            (false, false) => Completeness::Partial,
            (false, true) => Completeness::Complete,
        };
        // 有目录没有读到时，只在报告里说明，不能说成刚刚完整扫描过。
        if completeness == Completeness::Complete {
            writer.finish_scan(&root.id, finished_ms).await?;
        }

        let known = self.known_in(root).await?;
        // 这一轮走到过的目录。它们现在是不是工作树，以刚刚看到的为准。
        let mut walked: HashSet<_> = discovery.folders.iter().map(|it| it.key.clone()).collect();
        walked.extend(groups.found.iter().map(|entry| entry.item.key.clone()));
        let mut found = groups.found;
        found.retain(|entry| !replaced.contains(&entry.item.key));
        let (projects, linked) = known.arrange(root, found, &walked);
        let folders = discovery.folders.into_iter();
        let folders = folders
            .filter(|folder| !known.covers(root, &folder.key))
            .map(|folder| ScannedFolder {
                material_of: known.material_of(&folder.key),
                rel: folder.rel,
            })
            .collect();
        let report = ScanReport {
            root_id: root.id.clone(),
            generation: number,
            finished_ms,
            completeness,
            projects,
            linked,
            folders,
            skipped: discovery.skipped,
            missing: known.missing,
            issues,
        };
        if !ticket.generation.is_current() {
            return Err(StoreError::Superseded.into());
        }
        let mut session = self.session.lock().unwrap();
        for other in session.reports.values_mut() {
            // 互相嵌套的工作区里，另一份报告可能还写着刚刚看到的目录找不到。
            let present = || known.present.iter().map(|(_, item)| item);
            other
                .missing
                .retain(|item| !present().any(|seen| seen == item));
        }
        session.reports.insert(root.id.clone(), report.clone());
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

    /// 把 `.git` 文件指向已知仓库的目录并到它的项目下，避免一个仓库出现多张卡片。
    async fn group(&self, found: Vec<FoundProject>) -> AppResult<Groups> {
        let projects = self.store.projects().await?;
        let mut owners: HashMap<PathKey, PathKey> = HashMap::new();
        for project in &projects {
            if project.markers.contains(&Marker::Git) {
                owners.insert(project.key.child(".git"), project.key.clone());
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
        // 已经由 Git 核实过的归属最可靠。
        for (common, owner) in self.store.common_dirs().await? {
            if let Some(owner) = projects.iter().find(|project| project.id == owner) {
                owners.insert(common, owner.key.clone());
            }
        }

        let mut groups = Groups::default();
        let mut elsewhere: BTreeMap<PathKey, Vec<String>> = BTreeMap::new();
        for item in found {
            let owner = match item.membership() {
                Membership::Repository(common) => owners.get(&common),
                Membership::None | Membership::Unclear => None,
            };
            let owner = owner.filter(|owner| **owner != item.key).cloned();
            if let Some(owner) = &owner {
                let linked = elsewhere.entry(owner.clone()).or_default();
                linked.push(item.rel.clone());
            }
            if owner.is_none() || !matches!(item.git, Some(GitMarker::Linked { .. })) {
                groups.main.push(item.clone());
            }
            groups.found.push(Grouped { item, owner });
        }
        for project in projects {
            if groups.main.iter().any(|item| item.key == project.key) {
                continue;
            }
            if let Some(linked) = elsewhere.remove(&project.key) {
                let key = project.key.clone();
                groups.owners.insert(key, Owner { project, linked });
            }
        }
        Ok(groups)
    }

    /// 汇总登记过的内容，并逐项核对它们在这个工作区里的目录是否还在。
    async fn known_in(&self, root: &Root) -> AppResult<Known> {
        let catalog = self.store.catalog().await?;
        let mut expected = Vec::new();
        for project in &catalog.projects {
            let own = root.key.contains(&project.key);
            let mut expect = |kind, key: &PathKey, display_path: &str| {
                // 其他工作区的项目，只核对它在这里的工作树和资料。
                if let Some(base) =
                    containing(&catalog.roots, key).filter(|_| own || root.key.contains(key))
                {
                    let item = MissingItem {
                        kind,
                        project_id: project.id.clone(),
                        display_path: display_path.to_owned(),
                    };
                    expected.push((base.key.clone(), key.clone(), item));
                }
            };
            expect(MissingKind::Project, &project.key, &project.display_path);
            for tree in catalog.worktrees_of(&project.id) {
                if tree.key != project.key {
                    expect(MissingKind::Worktree, &tree.key, &tree.display_path);
                }
            }
            for link in catalog.links_of(&project.id) {
                expect(MissingKind::Material, &link.key, &link.display_path);
            }
        }
        let (missing, present) = blocking(move || {
            let (mut missing, mut present) = (Vec::new(), Vec::new());
            for (base, key, item) in expected {
                match fs::presence(&base, &key) {
                    Presence::Missing => missing.push(item),
                    Presence::Present => present.push((key, item)),
                    Presence::Unknown => {}
                }
            }
            Ok::<_, AppError>((missing, present))
        })
        .await?;
        Ok(Known {
            catalog,
            missing,
            present,
        })
    }
}

/// 一轮扫描找到的项目目录，按仓库归组。
#[derive(Default)]
struct Groups {
    /// 找到的全部目录，按发现的顺序。
    found: Vec<Grouped>,
    /// 其中要登记成项目的。已知仓库的工作树不在内。
    main: Vec<FoundProject>,
    /// 有工作树在这里，自己却不在 `main` 里的归属项目。
    owners: BTreeMap<PathKey, Owner>,
}

struct Grouped {
    item: FoundProject,
    /// 根据 `.git` 推断的归属项目的位置。自己就是归属项目时为空。
    owner: Option<PathKey>,
}

struct Owner {
    project: Project,
    /// 这个工作区里属于它的目录。至少有一个。
    linked: Vec<String>,
}

/// 一轮扫描结束时登记着的全部内容。
struct Known {
    catalog: Catalog,
    missing: Vec<MissingItem>,
    present: Vec<(PathKey, MissingItem)>,
}

impl Known {
    fn at(&self, key: &PathKey) -> Option<&Project> {
        let mut projects = self.catalog.projects.iter();
        projects.find(|project| &project.key == key)
    }

    /// 位于某个已登记的项目里面，不需要再单独登记。整个工作区登记为项目时，里面的目录仍然列出。
    fn covers(&self, root: &Root, key: &PathKey) -> bool {
        self.catalog.projects.iter().any(|project| {
            project.key != root.key && root.key.contains(&project.key) && project.key.contains(key)
        })
    }

    fn material_of(&self, key: &PathKey) -> Vec<ProjectId> {
        let links = self.catalog.links.iter().filter(|link| &link.key == key);
        links.map(|link| link.project_id.clone()).collect()
    }

    /// 这个工作区里有哪些项目，还有哪些目录是别处项目的工作树。以登记的结果为准，还没有许可的按
    /// `.git` 推断。
    ///
    /// 除了找到的，登记过、目录也还在的都要列出：手工登记的普通目录没有项目标记，工作区自身可能就是其中
    /// 一个，从别的工作区登记的也可能在这一轮没有走到的地方。`walked` 是走到过的全部目录。
    fn arrange(
        &self,
        root: &Root,
        found: Vec<Grouped>,
        walked: &HashSet<PathKey>,
    ) -> (Vec<ScannedProject>, Vec<LinkedFolder>) {
        let mut projects: Vec<ScannedProject> = Vec::new();
        let mut linked = Vec::new();
        for Grouped { item, owner } in found {
            if let Some(project) = self.at(&item.key) {
                projects.push(ScannedProject::new(project, item.rel));
                continue;
            }
            let mut trees = self.catalog.worktrees.iter();
            let registered = trees
                .find(|tree| tree.key == item.key)
                .map(|tree| tree.project_id.clone());
            let inferred = || Some(self.at(&owner?)?.id.clone());
            linked.extend(registered.or_else(inferred).map(|project_id| LinkedFolder {
                rel: item.rel,
                project_id,
            }));
        }
        let mut present: Vec<_> = self.present.iter().collect();
        present.sort_by_key(|(key, _)| key);
        for (key, item) in present {
            let Some(rel) = root.key.relative(key) else {
                continue;
            };
            let project_id = item.project_id.clone();
            match item.kind {
                MissingKind::Project => {
                    let listed = projects.iter().any(|item| item.project_id == project_id);
                    let project = self.at(key).filter(|_| !listed);
                    projects.extend(project.map(|project| ScannedProject::new(project, rel)));
                }
                MissingKind::Worktree if !walked.contains(key) => {
                    linked.push(LinkedFolder { rel, project_id });
                }
                MissingKind::Worktree | MissingKind::Material => {}
            }
        }
        // 归属项目也在这里的，并到它的条目里。
        linked.retain(|folder| {
            let owner = projects
                .iter_mut()
                .find(|project: &&mut ScannedProject| project.project_id == folder.project_id);
            match owner {
                Some(project) => project.linked.push(folder.rel.clone()),
                None => return true,
            }
            false
        });
        (projects, linked)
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
