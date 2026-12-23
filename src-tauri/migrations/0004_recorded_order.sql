-- v4：记下运行、书签和打开项目的先后，时间只用来显示。
-- 系统时间会被校正，也可能往回调。按时间排序时，调回之后的那次运行会排到旧的后面，旧结果看起来
-- 反而是最新的，新的还会先被清理。
-- 只增加三列、重建两个索引，原有数据原样保留。
BEGIN;

-- 每次运行一个序号，后启动的更大。全部任务共用一组，正在进行的运行之间也能分出先后。
ALTER TABLE runs ADD COLUMN started_seq INTEGER NOT NULL DEFAULT 0 CHECK (started_seq >= 0);
-- 行号按写入的先后递增，和系统时间无关。
UPDATE runs SET started_seq = rowid;
DROP INDEX runs_history;
CREATE UNIQUE INDEX runs_history ON runs(task_id, started_seq DESC);

-- 每次保存一个序号，改动已有的书签也算。旧记录只留下了时间，沿用原来的排列。
ALTER TABLE bookmarks ADD COLUMN saved_seq INTEGER NOT NULL DEFAULT 0 CHECK (saved_seq >= 0);
UPDATE bookmarks SET saved_seq = ranked.place
FROM (SELECT id, row_number() OVER (ORDER BY saved_ms, id DESC) AS place FROM bookmarks) AS ranked
WHERE ranked.id = bookmarks.id;
DROP INDEX bookmarks_recent;
CREATE UNIQUE INDEX bookmarks_recent ON bookmarks(project_id, saved_seq DESC);

-- 每次主动打开项目一个序号，0 代表还没有打开过。旧记录同样沿用原来的排列。
ALTER TABLE projects ADD COLUMN last_opened_seq INTEGER NOT NULL DEFAULT 0
  CHECK (last_opened_seq >= 0);
UPDATE projects SET last_opened_seq = ranked.place
FROM (SELECT id, row_number() OVER
        (ORDER BY last_opened_ms, name COLLATE NOCASE DESC, id DESC) AS place
      FROM projects WHERE last_opened_ms IS NOT NULL) AS ranked
WHERE ranked.id = projects.id;

PRAGMA user_version = 4;
COMMIT;
