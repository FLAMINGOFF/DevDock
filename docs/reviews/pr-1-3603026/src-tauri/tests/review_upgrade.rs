//! Upgrade the same v1 task shape as tests/test_schema.py, then use the Rust API.
mod support;
use support::Bench;

#[tokio::test]
async fn a_v1_placeholder_task_does_not_block_the_entire_overview() {
    for with_task in [false, true] {
        let bench = Bench::new();
        bench.folder("App", &["go.mod"]);
        let path = bench.database();
        {
            let db = rusqlite::Connection::open(&path).unwrap();
            db.execute_batch(include_str!("../../docs/schema.sql"))
                .unwrap();
            let root = bench.work();
            db.execute(
                "INSERT INTO roots VALUES ('root',?1,?1)",
                [root.to_str().unwrap()],
            )
            .unwrap();
            db.execute(
                "INSERT INTO projects(id,root_id,path_key,display_path,name)
                VALUES ('app','root',?1,?1,'App')",
                [root.join("App").to_str().unwrap()],
            )
            .unwrap();
            if with_task {
                db.execute(
                    "INSERT INTO tasks VALUES ('demo','app',NULL,'Demo','{}',1)",
                    [],
                )
                .unwrap();
            }
        }
        let app = bench.open();
        let result = app.overview().await;
        if let Err(error) = result {
            panic!(
                "v1 database after upgrade, placeholder task = {with_task}, overview failed: {error:?}"
            );
        }
    }
}
