-- v2：记录扫描时间、Git 查询许可、移除状态和本机偏好。
-- 只增加列和表，v1 的数据原样保留。docs/schema.sql 是 v1，新库依次执行两者。
BEGIN;

-- 冷启动先展示上次索引，用它标明时间。空值代表还没有完成过扫描。
ALTER TABLE roots ADD COLUMN scanned_ms INTEGER;

-- 技术栈证据，来自文件名，可随时由重扫刷新。
ALTER TABLE projects ADD COLUMN markers_json TEXT NOT NULL DEFAULT '[]'
  CHECK (json_valid(markers_json) AND json_type(markers_json) = 'array');

-- 是否允许对该项目运行只读 Git 查询。它与任务执行授权无关，后者从不入库。
ALTER TABLE projects ADD COLUMN git_access TEXT NOT NULL DEFAULT 'ask'
  CHECK (git_access IN ('ask','allowed','denied'));

-- 从列表移除后保留记录，重扫不会让它重新出现。
ALTER TABLE projects ADD COLUMN hidden INTEGER NOT NULL DEFAULT 0 CHECK (hidden IN (0,1));

-- v1 只在取得许可后才为仓库建行，所以已有仓库行等于已经许可。
UPDATE projects SET git_access = 'allowed' WHERE id IN (SELECT project_id FROM repositories);

-- 本机偏好，例如编辑器位置。不得保存凭据。
CREATE TABLE settings (
  key TEXT PRIMARY KEY,
  value_json TEXT NOT NULL CHECK (json_valid(value_json))
) STRICT;

PRAGMA user_version = 2;
COMMIT;
