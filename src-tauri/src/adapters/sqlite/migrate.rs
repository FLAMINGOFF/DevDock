//! 结构迁移。每一步自带事务并更新 `user_version`，失败时停在上一个完整版本。

use std::path::{Path, PathBuf};

use rusqlite::Connection;

use super::{StoreError, StoreResult};

/// 下标加一即版本号。已经发布的步骤不得修改，只能追加。
const STEPS: [&str; 2] = [
    include_str!("../../../../docs/schema.sql"),
    include_str!("../../../migrations/0002_local_preferences.sql"),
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
