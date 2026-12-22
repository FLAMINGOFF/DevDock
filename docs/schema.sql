-- DevDock v0.1 单机设计草案。运行环境使用带 JSON 函数的 SQLite 3.38+。
-- 每个连接在事务外开启外键。ID 由应用生成，位置键由平台层规范化，移动目录后核实再更新。
-- 所有 *_ms 表示 UTC Unix 毫秒。任务执行授权、进程句柄、凭据和日志原文均留在库外。
PRAGMA foreign_keys = ON;
BEGIN;

CREATE TABLE roots (
  id TEXT PRIMARY KEY,
  path_key TEXT NOT NULL UNIQUE,
  display_path TEXT NOT NULL
) STRICT;

CREATE TABLE projects (
  id TEXT PRIMARY KEY,
  root_id TEXT NOT NULL REFERENCES roots(id),
  path_key TEXT NOT NULL UNIQUE,
  display_path TEXT NOT NULL,
  name TEXT NOT NULL,
  pinned INTEGER NOT NULL DEFAULT 0 CHECK (pinned IN (0,1)),
  last_opened_ms INTEGER
) STRICT;
CREATE INDEX projects_root ON projects(root_id);

-- 每个项目至多关联一个本地仓库。独立克隆分开记录，同仓库的工作树共享公共目录。
CREATE TABLE repositories (
  id TEXT PRIMARY KEY,
  project_id TEXT NOT NULL UNIQUE REFERENCES projects(id),
  common_dir_key TEXT NOT NULL UNIQUE
) STRICT;

-- project_id 同时定位仓库。只为已核实的工作树建行，当前分支及 HEAD 是可刷新的缓存。
CREATE TABLE worktrees (
  id TEXT PRIMARY KEY,
  project_id TEXT NOT NULL REFERENCES repositories(project_id),
  path_key TEXT NOT NULL UNIQUE,
  display_path TEXT NOT NULL,
  branch TEXT,
  head_oid TEXT CHECK (length(head_oid) IN (40,64) AND head_oid NOT GLOB '*[^0-9a-f]*'),
  checked_ms INTEGER NOT NULL,
  UNIQUE (project_id, id)
) STRICT;

CREATE TABLE materials (
  id TEXT PRIMARY KEY,
  root_id TEXT NOT NULL REFERENCES roots(id),
  path_key TEXT NOT NULL UNIQUE,
  display_path TEXT NOT NULL
) STRICT;
CREATE INDEX materials_root ON materials(root_id);

-- 保留原始提示和无法解析的候选。确认前应用须核实提交存在并得到用户确认。
-- 每份资料在每个仓库保留一条关联，多个资料目录可以指向同一提交。
CREATE TABLE material_links (
  material_id TEXT NOT NULL REFERENCES materials(id),
  project_id TEXT NOT NULL REFERENCES repositories(project_id),
  rev_hint TEXT NOT NULL,
  full_oid TEXT CHECK (length(full_oid) IN (40,64) AND full_oid NOT GLOB '*[^0-9a-f]*'),
  state TEXT NOT NULL DEFAULT 'candidate' CHECK (state IN ('candidate','confirmed','ignored')),
  CHECK (state <> 'confirmed' OR full_oid IS NOT NULL),
  PRIMARY KEY (project_id, material_id)
) STRICT;
CREATE INDEX links_by_commit ON material_links(project_id, full_oid, state);

-- 空 worktree_id 代表项目根。组合外键阻止使用其他项目的工作树。
-- spec_json 只保存非敏感的结构化启动模板，字段、路径和权限由运行层另行校验。
CREATE TABLE tasks (
  id TEXT PRIMARY KEY,
  project_id TEXT NOT NULL REFERENCES projects(id),
  worktree_id TEXT,
  name TEXT NOT NULL,
  spec_json TEXT NOT NULL CHECK (json_valid(spec_json) AND json_type(spec_json) = 'object'),
  revision INTEGER NOT NULL DEFAULT 1 CHECK (revision > 0),
  FOREIGN KEY (project_id, worktree_id) REFERENCES worktrees(project_id, id),
  UNIQUE (project_id, id)
) STRICT;

-- 历史记录只用于展示。崩溃后将未结束记录标为 interrupted，重新启动必须重新确认。
-- 创建运行记录时从同一个任务版本复制名称与目标目录。历史列表直接读取快照字段。
CREATE TABLE runs (
  id TEXT PRIMARY KEY,
  project_id TEXT NOT NULL REFERENCES projects(id),
  task_id TEXT NOT NULL,
  task_revision INTEGER NOT NULL CHECK (task_revision > 0),
  task_name TEXT NOT NULL CHECK (length(trim(task_name)) > 0),
  worktree_id TEXT,
  cwd_display_path TEXT NOT NULL CHECK (length(trim(cwd_display_path)) > 0),
  started_ms INTEGER NOT NULL,
  ended_ms INTEGER,
  outcome TEXT CHECK (outcome IN ('succeeded','failed','stopped','interrupted')),
  exit_code INTEGER,
  error_code TEXT,
  CHECK ((ended_ms IS NULL) = (outcome IS NULL)),
  CHECK (ended_ms IS NULL OR ended_ms >= started_ms),
  FOREIGN KEY (project_id, task_id) REFERENCES tasks(project_id, id),
  FOREIGN KEY (project_id, worktree_id) REFERENCES worktrees(project_id, id)
) STRICT;
CREATE INDEX runs_history ON runs(task_id, started_ms DESC);
CREATE UNIQUE INDEX runs_active ON runs(task_id) WHERE ended_ms IS NULL;

-- 保存和恢复时，应用须核实任务工作目录与书签一致，复查任务版本、HEAD 和资料关联状态。
-- 可引用已有候选。关联被忽略时，历史书签保留引用，界面提示重新选择资料。
-- 资料文件路径统一使用 / 分隔。实际打开前必须重新解析路径并核实位于已授权资料目录内。
CREATE TABLE bookmarks (
  id TEXT PRIMARY KEY,
  project_id TEXT NOT NULL REFERENCES projects(id),
  worktree_id TEXT,
  cwd_display_path TEXT NOT NULL CHECK (length(trim(cwd_display_path)) > 0),
  material_id TEXT,
  material_display_path TEXT CHECK (length(trim(material_display_path)) > 0),
  material_oid TEXT CHECK (length(material_oid) IN (40,64) AND material_oid NOT GLOB '*[^0-9a-f]*'),
  material_relpath TEXT CHECK (length(trim(material_relpath)) > 0
    AND instr(material_relpath, ':') = 0 AND instr(material_relpath, char(92)) = 0
    AND instr('/' || material_relpath || '/', '//') = 0
    AND instr('/' || material_relpath || '/', '/./') = 0
    AND instr('/' || material_relpath || '/', '/../') = 0),
  task_id TEXT,
  task_revision INTEGER CHECK (task_revision > 0),
  head_oid TEXT CHECK (length(head_oid) IN (40,64) AND head_oid NOT GLOB '*[^0-9a-f]*'),
  note TEXT NOT NULL DEFAULT '',
  saved_ms INTEGER NOT NULL,
  CHECK ((task_id IS NULL) = (task_revision IS NULL)),
  CHECK ((material_id IS NULL) = (material_display_path IS NULL)),
  CHECK (material_id IS NOT NULL OR (material_oid IS NULL AND material_relpath IS NULL)),
  FOREIGN KEY (project_id, worktree_id) REFERENCES worktrees(project_id, id),
  FOREIGN KEY (project_id, material_id) REFERENCES material_links(project_id, material_id),
  FOREIGN KEY (project_id, task_id) REFERENCES tasks(project_id, id)
) STRICT;
CREATE INDEX bookmarks_recent ON bookmarks(project_id, saved_ms DESC);

PRAGMA user_version = 1;
COMMIT;
