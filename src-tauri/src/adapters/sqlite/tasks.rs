//! 任务模板与运行摘要。
//!
//! 摘要只用于展示，不含日志、授权和进程编号，因此读到旧记录也不可能据此控制进程。

use rusqlite::{OptionalExtension, Row, Transaction, params};

use super::catalog::{collect, unknown_value};
use super::{ProjectStore, StoreError, StoreResult};
use crate::domain::ids::{ProjectId, RunId, TaskId, WorktreeId};
use crate::domain::run::{Outcome, RunEnd, RunRecord};
use crate::domain::task::{Task, TaskSpec};
use crate::error::ErrorCode;

/// 每个任务保留最近这么多次运行。
const HISTORY: u32 = 50;

/// 新建任务，或修改用户看到的那个版本。
#[derive(Debug, Clone)]
pub struct TaskEdit {
    pub seen: Option<(TaskId, u32)>,
    pub project_id: ProjectId,
    pub worktree_id: Option<WorktreeId>,
    pub name: String,
    pub spec: TaskSpec,
}

/// 准备登记的一次运行。名称和目标目录从任务当前的记录复制。
#[derive(Debug, Clone)]
pub struct NewRun {
    pub id: RunId,
    pub task_id: TaskId,
    pub task_revision: u32,
    pub cwd_display_path: String,
    pub started_ms: i64,
}

impl ProjectStore {
    pub async fn task(&self, id: &TaskId) -> StoreResult<Task> {
        let id = id.clone();
        self.read(move |tx| task(tx, &id)).await
    }

    /// 一个项目的全部任务，以及它们的运行摘要，最近的在前。
    pub async fn task_board(
        &self,
        project: &ProjectId,
    ) -> StoreResult<(Vec<Task>, Vec<RunRecord>)> {
        let project = project.clone();
        self.read(move |tx| {
            let mut tasks = all(tx)?;
            tasks.retain(|task| task.project_id == project);
            let runs = collect(
                tx,
                &format!("{SELECT_RUN} WHERE project_id = ?1 ORDER BY started_seq DESC"),
                [project.as_str()],
                run_from_row,
            )?;
            Ok((tasks, runs))
        })
        .await
    }

    /// 内容没有变化时保持原来的版本号。
    pub async fn save_task(&self, edit: TaskEdit) -> StoreResult<Task> {
        self.write(move |tx| {
            let Some((id, seen)) = &edit.seen else {
                let id = TaskId::new();
                tx.execute(
                    "INSERT INTO tasks (id, project_id, worktree_id, name, spec_json)
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![
                        id.as_str(),
                        edit.project_id.as_str(),
                        edit.worktree_id.as_ref().map(WorktreeId::as_str),
                        edit.name,
                        written(&edit.spec),
                    ],
                )?;
                return task(tx, &id);
            };
            let current = task(tx, id)?;
            if current.revision != *seen || current.project_id != edit.project_id {
                return Err(StoreError::Stale);
            }
            let same = (&current.worktree_id, &current.name, current.spec.as_ref())
                == (&edit.worktree_id, &edit.name, Ok(&edit.spec));
            if !same {
                tx.execute(
                    "UPDATE tasks SET worktree_id = ?2, name = ?3, spec_json = ?4,
                       revision = revision + 1 WHERE id = ?1",
                    params![
                        id.as_str(),
                        edit.worktree_id.as_ref().map(WorktreeId::as_str),
                        edit.name,
                        written(&edit.spec),
                    ],
                )?;
            }
            task(tx, id)
        })
        .await
    }

    /// 连同运行摘要一起删除。引用它的书签保留其余内容。
    pub async fn delete_task(&self, id: &TaskId) -> StoreResult<()> {
        let id = id.clone();
        self.write(move |tx| {
            task(tx, &id)?;
            require_idle(tx, "task_id = ?1", id.as_str())?;
            for statement in [
                "UPDATE bookmarks SET task_id = NULL, task_revision = NULL WHERE task_id = ?1",
                "DELETE FROM runs WHERE task_id = ?1",
                "DELETE FROM tasks WHERE id = ?1",
            ] {
                tx.execute(statement, [id.as_str()])?;
            }
            Ok(())
        })
        .await
    }

    /// 登记一次运行。任务已有未结束的记录时不再登记，返回那条记录。
    ///
    /// 先后以登记时的序号为准。系统时间可能被调回，`started_ms` 只用来显示。
    pub async fn begin_run(&self, run: NewRun) -> StoreResult<RunRecord> {
        self.write(move |tx| {
            if let Some(active) = active(tx, &run.task_id)? {
                return Ok(active);
            }
            let added = tx.execute(
                "INSERT INTO runs (id, project_id, task_id, task_revision, task_name,
                   worktree_id, cwd_display_path, started_ms, started_seq)
                 SELECT ?1, project_id, id, revision, name, worktree_id, ?4, ?5,
                   (SELECT coalesce(max(started_seq), 0) + 1 FROM runs)
                 FROM tasks WHERE id = ?2 AND revision = ?3",
                params![
                    run.id.as_str(),
                    run.task_id.as_str(),
                    run.task_revision,
                    run.cwd_display_path,
                    run.started_ms,
                ],
            )?;
            if added == 0 {
                return Err(StoreError::Stale);
            }
            tx.execute(
                "DELETE FROM runs WHERE task_id = ?1 AND ended_ms IS NOT NULL AND id NOT IN
                   (SELECT id FROM runs WHERE task_id = ?1
                    ORDER BY started_seq DESC LIMIT ?2)",
                params![run.task_id.as_str(), HISTORY],
            )?;
            active(tx, &run.task_id)?.ok_or(StoreError::NotFound("运行记录"))
        })
        .await
    }

    pub async fn finish_run(&self, id: &RunId, end: RunEnd) -> StoreResult<()> {
        let id = id.clone();
        self.write(move |tx| {
            // 系统时间可能被调回，结束时间不早于开始时间。
            tx.execute(
                "UPDATE runs SET ended_ms = max(started_ms, ?2), outcome = ?3, exit_code = ?4,
                   error_code = ?5 WHERE id = ?1 AND ended_ms IS NULL",
                params![
                    id.as_str(),
                    end.ended_ms,
                    end.outcome.as_str(),
                    end.exit_code,
                    end.error.map(ErrorCode::name),
                ],
            )?;
            Ok(())
        })
        .await
    }

    /// 启动时调用。上次没有正常退出的运行不可能还在受管，一律标为中断。
    pub async fn interrupt_unfinished(&self, at_ms: i64) -> StoreResult<usize> {
        self.write(move |tx| {
            Ok(tx.execute(
                "UPDATE runs SET ended_ms = max(started_ms, ?1), outcome = 'interrupted'
                 WHERE ended_ms IS NULL",
                [at_ms],
            )?)
        })
        .await
    }

    pub async fn active_runs(&self) -> StoreResult<Vec<RunRecord>> {
        self.read(|tx| {
            collect(
                tx,
                &format!("{SELECT_RUN} WHERE ended_ms IS NULL ORDER BY started_seq"),
                [],
                run_from_row,
            )
        })
        .await
    }
}

const SELECT_TASK: &str =
    "SELECT id, project_id, worktree_id, name, spec_json, revision FROM tasks";
const SELECT_RUN: &str = "SELECT id, project_id, task_id, task_revision, task_name, worktree_id,
    cwd_display_path, started_ms, ended_ms, outcome, exit_code, error_code FROM runs";

/// 行号按写入的先后递增，因此先建的在前。
pub(super) fn all(tx: &Transaction<'_>) -> StoreResult<Vec<Task>> {
    collect(
        tx,
        &format!("{SELECT_TASK} ORDER BY rowid"),
        [],
        task_from_row,
    )
}

/// 有未结束的运行时拒绝。`condition` 里用 `?1` 指代 `value`。
pub(super) fn require_idle(tx: &Transaction<'_>, condition: &str, value: &str) -> StoreResult<()> {
    let running: bool = tx.query_row(
        &format!("SELECT EXISTS (SELECT 1 FROM runs WHERE ended_ms IS NULL AND {condition})"),
        [value],
        |row| row.get(0),
    )?;
    if running {
        return Err(StoreError::Running);
    }
    Ok(())
}

fn task(tx: &Transaction<'_>, id: &TaskId) -> StoreResult<Task> {
    tx.query_row(
        &format!("{SELECT_TASK} WHERE id = ?1"),
        [id.as_str()],
        task_from_row,
    )
    .optional()?
    .ok_or(StoreError::NotFound("任务"))
}

fn active(tx: &Transaction<'_>, task: &TaskId) -> StoreResult<Option<RunRecord>> {
    Ok(tx
        .query_row(
            &format!("{SELECT_RUN} WHERE task_id = ?1 AND ended_ms IS NULL"),
            [task.as_str()],
            run_from_row,
        )
        .optional()?)
}

fn written(spec: &TaskSpec) -> String {
    serde_json::to_string(spec).expect("任务模板总能序列化")
}

/// 一条任务的内容不能使用时，不影响读取其余任务和项目。
fn task_from_row(row: &Row<'_>) -> rusqlite::Result<Task> {
    let spec: String = row.get(4)?;
    Ok(Task {
        id: TaskId::from(row.get::<_, String>(0)?),
        project_id: ProjectId::from(row.get::<_, String>(1)?),
        worktree_id: row.get::<_, Option<String>>(2)?.map(WorktreeId::from),
        name: row.get(3)?,
        spec: TaskSpec::read(&spec),
        revision: row.get(5)?,
    })
}

fn run_from_row(row: &Row<'_>) -> rusqlite::Result<RunRecord> {
    let ended: Option<i64> = row.get(8)?;
    let outcome: Option<String> = row.get(9)?;
    Ok(RunRecord {
        id: RunId::from(row.get::<_, String>(0)?),
        project_id: ProjectId::from(row.get::<_, String>(1)?),
        task_id: TaskId::from(row.get::<_, String>(2)?),
        task_revision: row.get(3)?,
        task_name: row.get(4)?,
        worktree_id: row.get::<_, Option<String>>(5)?.map(WorktreeId::from),
        cwd_display_path: row.get(6)?,
        started_ms: row.get(7)?,
        end: match (ended, outcome) {
            (Some(ended_ms), Some(outcome)) => Some(RunEnd {
                ended_ms,
                outcome: Outcome::parse(&outcome).ok_or_else(|| unknown_value("outcome"))?,
                // Windows 的退出码是 32 位无符号数，两种写法指的是同一个值。
                exit_code: row.get::<_, Option<i64>>(10)?.map(|code| code as i32),
                error: row
                    .get::<_, Option<String>>(11)?
                    .and_then(|name| ErrorCode::from_name(&name)),
            }),
            _ => None,
        },
    })
}
