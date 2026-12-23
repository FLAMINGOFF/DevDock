//! 任务模板的维护，以及任务页的快照。保存模板不会运行任何东西。

use std::io::Read;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use ts_rs::TS;

use super::access::verify_in_roots;
use super::run::RunView;
use super::updates::Change;
use super::{App, blocking};
use crate::adapters::sqlite::TaskEdit;
use crate::domain::catalog::{Catalog, Project};
use crate::domain::ids::{ProjectId, RunId, TaskId, WorktreeId};
use crate::domain::marker::Marker;
use crate::domain::run::{RunEnd, RunRecord};
use crate::domain::task::{BrokenSpec, Program, Task, TaskKind, TaskSpec, check_name};
use crate::error::{AppError, AppResult, ErrorCode};

/// 任务页里每个任务列出最近这么多次运行。
const RECENT: usize = 10;
const MAX_MANIFEST: u64 = 512 * 1024;
const MAX_SCRIPTS: usize = 40;

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TaskDraft {
    /// 修改已有任务时，传入编号和看到的版本号。
    pub seen: Option<TaskSeen>,
    pub project_id: ProjectId,
    /// 为空代表项目根目录。
    pub worktree_id: Option<WorktreeId>,
    pub name: String,
    pub spec: TaskSpec,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TaskSeen {
    pub id: TaskId,
    pub revision: u32,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TaskBoard {
    pub tasks: Vec<TaskView>,
    /// 根据技术栈给出的模板，由用户决定是否添加。
    pub suggestions: Vec<TaskSuggestion>,
    /// `package.json` 里的脚本名称。只列出来，不运行。
    pub scripts: Vec<String>,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TaskView {
    pub id: TaskId,
    pub project_id: ProjectId,
    pub worktree_id: Option<WorktreeId>,
    pub name: String,
    /// 内容不能识别时为空，原因见 `broken`。修复之前不能运行。
    pub spec: Option<TaskSpec>,
    pub broken: Option<BrokenSpec>,
    pub revision: u32,
    /// 使用默认端口时的命令，只用于显示。
    pub command: String,
    /// 任务绑定的目录。
    pub directory: String,
    /// 最近的一次运行，正在进行或刚刚结束。它没有启动起来，或者是在这次打开 DevDock 之前运行的，
    /// 就没有输出可看，这里为空。
    pub run: Option<RunView>,
    /// 最近的在前。
    pub history: Vec<RunSummary>,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RunSummary {
    pub id: RunId,
    pub task_name: String,
    pub task_revision: u32,
    /// 当时的任务目录。
    pub directory: String,
    pub started_ms: i64,
    pub end: Option<RunEnd>,
    /// 输出还在内存里，可以查看。
    pub has_output: bool,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TaskSuggestion {
    pub name: String,
    /// 依据的文件，例如 `go.mod`。
    pub evidence: String,
    pub command: String,
    pub spec: TaskSpec,
}

impl App {
    pub async fn task_board(&self, project: &ProjectId) -> AppResult<TaskBoard> {
        let catalog = self.store.catalog().await?;
        let project = catalog
            .project(project)
            .ok_or_else(|| AppError::not_found("项目"))?;
        let (tasks, runs) = self.store.task_board(&project.id).await?;
        let suggestions = suggestions(project, &tasks);
        let scripts = self.scripts(&catalog, project).await;
        Ok(TaskBoard {
            tasks: tasks
                .into_iter()
                .map(|task| self.task_view(&catalog, task, &runs))
                .collect(),
            suggestions,
            scripts,
        })
    }

    fn task_view(&self, catalog: &Catalog, task: Task, runs: &[RunRecord]) -> TaskView {
        let directory = catalog.directory(&task.project_id, task.worktree_id.as_ref());
        let recent = runs.iter().filter(|run| run.task_id == task.id);
        let history: Vec<_> = recent.take(RECENT).map(|run| self.summary(run)).collect();
        // 最近一次没有启动起来时，内存里留着的是更早那次的输出，不能和最新的结论放在一起。
        let run = self.runs.latest(&task.id).filter(|run| {
            let newest = history.first();
            !run.ended() || newest.is_none_or(|newest| newest.id == run.record.id)
        });
        let (spec, broken) = match task.spec {
            Ok(spec) => (Some(spec), None),
            Err(broken) => (None, Some(broken)),
        };
        let command = spec.as_ref().map(|spec| spec.command_line(spec.port));
        TaskView {
            run: run.map(|run| run.view()),
            history,
            command: command.unwrap_or_default(),
            directory: directory.map_or_else(String::new, |(_, path)| path.to_owned()),
            id: task.id,
            project_id: task.project_id,
            worktree_id: task.worktree_id,
            name: task.name,
            spec,
            broken,
            revision: task.revision,
        }
    }

    fn summary(&self, run: &RunRecord) -> RunSummary {
        RunSummary {
            id: run.id.clone(),
            task_name: run.task_name.clone(),
            task_revision: run.task_revision,
            directory: run.cwd_display_path.clone(),
            started_ms: run.started_ms,
            end: run.end.clone().or_else(|| self.runs.unsaved_end(&run.id)),
            has_output: self.runs.find(&run.id).is_some(),
        }
    }

    pub async fn save_task(&self, draft: TaskDraft) -> AppResult<TaskId> {
        let name = draft.name.trim().to_owned();
        check_name(&name).map_err(AppError::invalid)?;
        draft.spec.check().map_err(AppError::invalid)?;
        let catalog = self.store.catalog().await?;
        // 目录必须属于这个项目，并且仍在已添加的工作区内。
        let (key, _) = catalog
            .directory(&draft.project_id, draft.worktree_id.as_ref())
            .ok_or_else(|| AppError::not_found("任务目录"))?;
        verify_in_roots(&catalog.roots, key).await?;
        let task = self
            .store
            .save_task(TaskEdit {
                seen: draft.seen.map(|seen| (seen.id, seen.revision)),
                project_id: draft.project_id,
                worktree_id: draft.worktree_id,
                name,
                spec: draft.spec,
            })
            .await?;
        self.tasks_changed(&task.project_id);
        // 引用它的书签显示任务现在的名称。
        self.updates.publish(Change::Catalog);
        Ok(task.id)
    }

    /// 连同运行摘要一起删除。正在运行的任务要先停止。
    pub async fn delete_task(&self, id: &TaskId) -> AppResult<()> {
        let task = self.store.task(id).await?;
        self.save_ends().await?;
        self.store.delete_task(id).await?;
        self.runs.forget(id);
        self.tasks_changed(&task.project_id);
        // 引用它的书签也变了。
        self.updates.publish(Change::Catalog);
        Ok(())
    }

    pub(super) fn tasks_changed(&self, project: &ProjectId) {
        self.updates.publish(Change::Tasks {
            project_id: project.clone(),
        });
    }

    /// 读不到或格式不对时当作没有脚本。
    async fn scripts(&self, catalog: &Catalog, project: &Project) -> Vec<String> {
        if !project.markers.contains(&Marker::Node) {
            return Vec::new();
        }
        let read = async {
            let dir = verify_in_roots(&catalog.roots, &project.key).await?;
            blocking(move || script_names(&dir.join("package.json"))).await
        };
        read.await.unwrap_or_default()
    }
}

/// 只给出约定俗成的测试命令。已经有相同的任务时不再建议。
fn suggestions(project: &Project, existing: &[Task]) -> Vec<TaskSuggestion> {
    let known: [(Marker, &str, &str, &[&str]); 2] = [
        (Marker::Go, "go.mod", "go", &["test", "./..."]),
        (Marker::Rust, "Cargo.toml", "cargo", &["test"]),
    ];
    known
        .into_iter()
        .filter(|(marker, ..)| project.markers.contains(marker))
        .map(|(_, evidence, tool, args)| {
            let spec = TaskSpec::new(
                TaskKind::Once,
                Program::Tool { name: tool.into() },
                args.iter().map(|arg| (*arg).to_owned()).collect(),
            );
            TaskSuggestion {
                name: "运行测试".into(),
                evidence: evidence.into(),
                command: spec.command_line(None),
                spec,
            }
        })
        .filter(|suggestion| {
            let wanted = &suggestion.spec;
            let mut known = existing.iter().filter_map(|task| task.spec.as_ref().ok());
            known.all(|spec| (&spec.program, &spec.args) != (&wanted.program, &wanted.args))
        })
        .collect()
}

fn script_names(file: &Path) -> AppResult<Vec<String>> {
    if !std::fs::symlink_metadata(file)?.is_file() {
        return Err(AppError::new(ErrorCode::PathMissing, "没有 package.json。"));
    }
    let mut text = Vec::new();
    std::fs::File::open(file)?
        .take(MAX_MANIFEST)
        .read_to_end(&mut text)?;
    let manifest: Value = serde_json::from_slice(&text)
        .map_err(|_| AppError::invalid("package.json 不是有效的 JSON。"))?;
    let scripts = manifest.get("scripts").and_then(Value::as_object);
    Ok(scripts
        .into_iter()
        .flat_map(|scripts| scripts.keys())
        .take(MAX_SCRIPTS)
        .cloned()
        .collect())
}
