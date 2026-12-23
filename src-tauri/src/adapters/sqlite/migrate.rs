//! 结构迁移。每一步自带事务并更新 `user_version`，失败时停在上一个完整版本。

use std::path::{Path, PathBuf};

use rusqlite::Connection;

use super::{StoreError, StoreResult};

/// 下标加一即版本号。已经发布的步骤不得修改，只能追加。
const STEPS: [&str; 4] = [
    include_str!("../../../../docs/schema.sql"),
    include_str!("../../../migrations/0002_local_preferences.sql"),
    include_str!("../../../migrations/0003_manual_materials.sql"),
    include_str!("../../../migrations/0004_recorded_order.sql"),
];

/// 文件现在的版本，新文件为 0。不认识的版本一律拒绝，这一步只读取，不改动文件。
pub fn check(connection: &Connection) -> StoreResult<usize> {
    let found = version(connection)?;
    let supported = STEPS.len();
    match usize::try_from(found) {
        Ok(version) if version <= supported => Ok(version),
        Ok(_) => Err(StoreError::TooNew { found, supported }),
        Err(_) => Err(StoreError::UnknownFormat(found)),
    }
}

pub fn run(connection: &mut Connection, file: Option<&Path>) -> StoreResult<()> {
    let found = check(connection)?;
    if let Some(file) = file.filter(|_| (1..STEPS.len()).contains(&found)) {
        back_up(connection, &backup_path(file, found))?;
    }
    for step in &STEPS[found..] {
        if let Err(error) = connection.execute_batch(step) {
            if !connection.is_autocommit() {
                connection.execute_batch("ROLLBACK")?;
            }
            return Err(error.into());
        }
    }
    Ok(())
}

fn version(connection: &Connection) -> StoreResult<i64> {
    Ok(connection.pragma_query_value(None, "user_version", |row| row.get(0))?)
}

/// 升级前的完整副本，与数据文件放在一起，例如 `devdock.sqlite3.v1.bak`。
pub fn backup_path(file: &Path, version: usize) -> PathBuf {
    let mut name = file.as_os_str().to_owned();
    name.push(format!(".v{version}.bak"));
    PathBuf::from(name)
}

fn back_up(connection: &Connection, target: &Path) -> StoreResult<()> {
    match std::fs::remove_file(target) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
            return Err(StoreError::Backup(error));
        }
        _ => {}
    }
    connection.execute("VACUUM INTO ?1", [target.to_string_lossy()])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v1_with_data(file: &Path) {
        let connection = Connection::open(file).unwrap();
        connection.execute_batch(STEPS[0]).unwrap();
        connection
            .execute_batch(&format!(
                "INSERT INTO roots VALUES ('r', '/w', '/w');
                 INSERT INTO projects VALUES ('p', 'r', '/w/a', '/w/a', '改过的名字', 1, 7);
                 INSERT INTO projects VALUES ('plain', 'r', '/w/b', '/w/b', 'b', 0, NULL);
                 INSERT INTO repositories VALUES ('g', 'p', '/w/a/.git');
                 INSERT INTO materials VALUES ('m', 'r', '/w/a-review-aaaaaaa', '/w/a-review-aaaaaaa');
                 INSERT INTO material_links VALUES ('m', 'p', 'aaaaaaa', '{oid}', 'confirmed');
                 INSERT INTO bookmarks (id, project_id, cwd_display_path, note, saved_ms)
                   VALUES ('k', 'p', '/w/a', '核对健康检查', 9);",
                oid = "a".repeat(40),
            ))
            .unwrap();
    }

    fn text(connection: &Connection, sql: &str) -> String {
        connection.query_row(sql, [], |row| row.get(0)).unwrap()
    }

    #[test]
    fn upgrade_keeps_user_data_and_leaves_a_backup() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("devdock.sqlite3");
        v1_with_data(&file);

        let mut connection = Connection::open(&file).unwrap();
        run(&mut connection, Some(&file)).unwrap();

        assert_eq!(version(&connection).unwrap(), STEPS.len() as i64);
        assert_eq!(
            text(&connection, "SELECT name FROM projects WHERE id='p'"),
            "改过的名字"
        );
        assert_eq!(
            text(&connection, "SELECT state FROM material_links"),
            "confirmed"
        );
        assert_eq!(
            text(&connection, "SELECT note FROM bookmarks"),
            "核对健康检查"
        );
        assert_eq!(
            text(&connection, "SELECT git_access FROM projects WHERE id='p'"),
            "allowed"
        );
        assert_eq!(
            text(
                &connection,
                "SELECT git_access FROM projects WHERE id='plain'"
            ),
            "ask"
        );
        assert_eq!(text(&connection, "PRAGMA integrity_check"), "ok");

        // 备份可以单独打开，并且仍是升级前的结构。
        let backup = Connection::open(backup_path(&file, 1)).unwrap();
        assert_eq!(version(&backup).unwrap(), 1);
        assert_eq!(text(&backup, "SELECT note FROM bookmarks"), "核对健康检查");
        assert!(backup.prepare("SELECT git_access FROM projects").is_err());
    }

    #[test]
    fn interrupted_upgrade_can_be_retried_from_the_old_version() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("devdock.sqlite3");
        v1_with_data(&file);
        let mut connection = Connection::open(&file).unwrap();
        // 占用新表的名字，让升级在中途失败。
        connection
            .execute_batch("CREATE TABLE settings (x)")
            .unwrap();

        assert!(run(&mut connection, Some(&file)).is_err());
        assert_eq!(version(&connection).unwrap(), 1);
        assert!(
            connection
                .prepare("SELECT git_access FROM projects")
                .is_err()
        );

        connection.execute_batch("DROP TABLE settings").unwrap();
        run(&mut connection, Some(&file)).unwrap();
        assert_eq!(
            text(&connection, "SELECT note FROM bookmarks"),
            "核对健康检查"
        );
    }

    /// 一条旧的关联：目录名、短号、提交，以及升级后应当有的标记。
    struct OldLink {
        folder: &'static str,
        hint: &'static str,
        oid: Option<&'static str>,
        manual: bool,
    }

    fn old_link(
        folder: &'static str,
        hint: &'static str,
        oid: Option<&'static str>,
        manual: bool,
    ) -> OldLink {
        OldLink {
            folder,
            hint,
            oid,
            manual,
        }
    }

    #[test]
    fn links_the_scanner_could_not_have_written_become_manual() {
        const MIXED: &str = "a1b2c3d4a1b2c3d4a1b2c3d4a1b2c3d4a1b2c3d4";
        const DIGITS: &str = "2024010120240101202401012024010120240101";
        const LETTERS: &str = "deadbeefdeadbeefdeadbeefdeadbeefdeadbeef";
        let cases = [
            // 扫描写得出的：旁边的目录，短号能解析，或者同时含数字和字母。
            old_link("/w/App-a1b2c3d", "a1b2c3d", Some(MIXED), false),
            old_link("/w/App-b1b2c3d", "b1b2c3d", None, false),
            old_link("/w/App-20240101", "20240101", Some(DIGITS), false),
            old_link("/w/App-deadbee", "deadbee", Some(LETTERS), false),
            old_link("/w/App-a1b2c3d-b1b2c3d", "a1b2c3d b1b2c3d", None, false),
            // 没有线索、日期和单词没有解析到，或者指定了另一个版本。
            old_link("/w/资料", "", None, true),
            old_link("/w/说明", "", Some(MIXED), true),
            old_link("/w/App-20250202", "20250202", None, true),
            old_link("/w/App-feedbac", "feedbac", None, true),
            old_link("/w/App-20260303", "20260303", Some(MIXED), true),
            // 不在项目旁边的目录，扫描从来不匹配。
            old_link("/w/docs/App-a1b2c3d", "a1b2c3d", Some(MIXED), true),
            old_link("/w/App/a1b2c3d", "a1b2c3d", Some(MIXED), true),
            old_link("/elsewhere/App-b1b2c3d", "b1b2c3d", None, true),
        ];
        // Windows 的路径用反斜杠，判断结果应当一样。
        for (separator, top) in [("/", ""), ("\\", "c:")] {
            let place = |path: &str| format!("{top}{}", path.replace('/', separator));
            let dir = tempfile::tempdir().unwrap();
            let file = dir.path().join("devdock.sqlite3");
            let mut connection = Connection::open(&file).unwrap();
            for step in &STEPS[..2] {
                connection.execute_batch(step).unwrap();
            }
            connection
                .execute(
                    "INSERT INTO roots (id, path_key, display_path) VALUES ('r', ?1, ?1)",
                    [place("/w")],
                )
                .unwrap();
            connection
                .execute(
                    "INSERT INTO projects (id, root_id, path_key, display_path, name)
                     VALUES ('p', 'r', ?1, ?1, 'App')",
                    [place("/w/App")],
                )
                .unwrap();
            connection
                .execute(
                    "INSERT INTO repositories VALUES ('g', 'p', ?1)",
                    [place("/w/App/.git")],
                )
                .unwrap();
            for case in &cases {
                let path = place(case.folder);
                connection
                    .execute(
                        "INSERT INTO materials VALUES (?1, 'r', ?2, ?2)",
                        [case.folder, &path],
                    )
                    .unwrap();
                connection
                    .execute(
                        "INSERT INTO material_links VALUES (?1, 'p', ?2, ?3, 'candidate')",
                        rusqlite::params![case.folder, case.hint, case.oid],
                    )
                    .unwrap();
            }

            run(&mut connection, Some(&file)).unwrap();
            for case in &cases {
                let found: (String, Option<String>, String, bool) = connection
                    .query_row(
                        "SELECT rev_hint, full_oid, state, manual FROM material_links
                         WHERE material_id = ?1",
                        [case.folder],
                        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
                    )
                    .unwrap();
                let expected = (
                    case.hint.to_owned(),
                    case.oid.map(str::to_owned),
                    "candidate".to_owned(),
                    case.manual,
                );
                assert_eq!(found, expected, "{}", place(case.folder));
            }
            // 升级前的副本还是第 2 版的结构。
            let backup = Connection::open(backup_path(&file, 2)).unwrap();
            assert_eq!(version(&backup).unwrap(), 2);
            let sql = "SELECT CAST(count(*) AS TEXT) FROM material_links";
            assert_eq!(text(&backup, sql), cases.len().to_string());
            assert!(backup.prepare("SELECT manual FROM material_links").is_err());
        }
    }

    #[test]
    fn earlier_records_keep_their_order() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("devdock.sqlite3");
        let mut connection = Connection::open(&file).unwrap();
        for step in &STEPS[..3] {
            connection.execute_batch(step).unwrap();
        }
        connection
            .execute_batch(
                "INSERT INTO roots (id, path_key, display_path) VALUES ('r', '/w', '/w');
                 INSERT INTO projects (id, root_id, path_key, display_path, name, last_opened_ms)
                   VALUES ('p', 'r', '/w/p', '/w/p', 'p', 20),
                     ('never', 'r', '/w/n', '/w/n', 'n', NULL),
                     ('last', 'r', '/w/q', '/w/q', 'q', 90),
                     ('tie-b', 'r', '/w/b', '/w/b', 'B', 50),
                     ('tie-c', 'r', '/w/c', '/w/c', 'c', 50),
                     ('tie-a', 'r', '/w/a', '/w/a', 'a', 50);
                 INSERT INTO tasks (id, project_id, name, spec_json)
                   VALUES ('test', 'p', '测试', '{}'), ('serve', 'p', '服务', '{}');
                 -- 第三次运行之前，系统时间往回调过。编号里的时间也跟着变小。
                 INSERT INTO runs (id, project_id, task_id, task_revision, task_name,
                     cwd_display_path, started_ms, ended_ms, outcome)
                   VALUES ('b', 'p', 'test', 1, '测试', '/w/p', 100, 110, 'succeeded'),
                     ('c', 'p', 'test', 1, '测试', '/w/p', 200, 210, 'succeeded'),
                     ('a', 'p', 'test', 1, '测试', '/w/p', 50, 60, 'failed'),
                     ('aa', 'p', 'serve', 1, '服务', '/w/p', 70, NULL, NULL);
                 INSERT INTO bookmarks (id, project_id, cwd_display_path, note, saved_ms)
                   VALUES ('oldest', 'p', '/w/p', '一', 10), ('newest', 'p', '/w/p', '二', 30),
                     ('tie-2', 'p', '/w/p', '三', 20), ('tie-1', 'p', '/w/p', '四', 20);",
            )
            .unwrap();
        run(&mut connection, Some(&file)).unwrap();

        let listed = |table: &str, order: &str| {
            let sql = format!(
                "SELECT group_concat(id || ' ' || {order}, ', ')
                 FROM (SELECT id, {order} FROM {table} ORDER BY {order} DESC)"
            );
            text(&connection, &sql)
        };
        // 运行按写入的先后，其余沿用升级之前的排列。
        assert_eq!(listed("runs", "started_seq"), "aa 4, a 3, c 2, b 1");
        assert_eq!(
            listed("bookmarks", "saved_seq"),
            "newest 4, tie-1 3, tie-2 2, oldest 1"
        );
        assert_eq!(
            listed("projects", "last_opened_seq"),
            "last 5, tie-a 4, tie-b 3, tie-c 2, p 1, never 0"
        );
        // 时间照旧。
        let times =
            "SELECT group_concat(started_ms) FROM (SELECT started_ms FROM runs ORDER BY rowid)";
        assert_eq!(text(&connection, times), "100,200,50,70");
        let backup = Connection::open(backup_path(&file, 3)).unwrap();
        assert_eq!(version(&backup).unwrap(), 3);
        assert!(backup.prepare("SELECT started_seq FROM runs").is_err());
        assert_eq!(text(&backup, times), "100,200,50,70");
    }

    #[test]
    fn unknown_versions_are_refused_untouched() {
        let mut connection = Connection::open_in_memory().unwrap();
        for (found, too_new) in [(99, true), (-1, false), (i64::from(i32::MIN), false)] {
            connection
                .pragma_update(None, "user_version", found)
                .unwrap();
            let refused = run(&mut connection, None).unwrap_err();
            match refused {
                StoreError::TooNew { found: seen, .. } => assert!(too_new && seen == found),
                StoreError::UnknownFormat(seen) => assert!(!too_new && seen == found),
                other => panic!("{other}"),
            }
            assert_eq!(version(&connection).unwrap(), found);
            let sql = "SELECT CAST(count(*) AS TEXT) FROM sqlite_schema";
            assert_eq!(text(&connection, sql), "0");
        }
    }
}
