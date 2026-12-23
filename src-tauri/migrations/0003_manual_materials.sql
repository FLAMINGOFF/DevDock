-- v3：记下哪些资料关联由用户手工添加。
-- v2 用「没有短号」代表手工添加。名称里带日期或短号的手工资料因此会被重扫当成失效的自动建议删掉。
-- 只增加一列，原有数据原样保留。
BEGIN;

-- 重扫只能收回 manual = 0 的候选。
ALTER TABLE material_links ADD COLUMN manual INTEGER NOT NULL DEFAULT 0 CHECK (manual IN (0,1));

-- 旧记录没有留下来源。扫描不可能写出的，只会是用户手工添加的：
-- 1. 没有线索。扫描只为名称里有线索的目录写入建议。
-- 2. 线索是日期、编号或单词（纯数字或纯字母），却没有解析到对应的提交。这样的线索只有解析成功才会
--    成为建议。
-- 3. 和项目不在同一个上级目录。扫描只匹配项目旁边的目录。rtrim 去掉最后一级名称，留下上级目录。
-- 其余的分不清来源，按自动建议处理。它们的名称仍然符合规则，重扫会再次得到同样的建议。
UPDATE material_links SET manual = 1
WHERE rev_hint = ''
  OR ((rev_hint NOT GLOB '*[^0-9]*' OR rev_hint NOT GLOB '*[^A-Za-z]*')
    AND (full_oid IS NULL OR full_oid NOT LIKE rev_hint || '%'))
  OR (SELECT rtrim(m.path_key, replace(replace(m.path_key, '/', ''), char(92), ''))
        FROM materials m WHERE m.id = material_id)
    <> (SELECT rtrim(p.path_key, replace(replace(p.path_key, '/', ''), char(92), ''))
        FROM projects p WHERE p.id = project_id);

PRAGMA user_version = 3;
COMMIT;
