"""DevDock v0.1 schema contracts. All fixtures are synthetic and live in memory."""

import sqlite3
import unittest
from pathlib import Path


SCHEMA = (Path(__file__).resolve().parents[1] / "docs" / "schema.sql").read_text("utf-8")
OID = "a" * 40


class SchemaTests(unittest.TestCase):
    def setUp(self):
        self.db = sqlite3.connect(":memory:")
        self.addCleanup(self.db.close)
        self.db.executescript(SCHEMA)
        self.sql = self.db.execute
        self.assertEqual(self.sql("PRAGMA foreign_keys").fetchone(), (1,))
        self.sql("INSERT INTO roots VALUES ('root', '/demo', '/demo')")
        for project in ("a", "b", "plain"):
            path = "/demo/" + project
            self.sql(
                "INSERT INTO projects (id, root_id, path_key, display_path, name) "
                "VALUES (?, 'root', ?, ?, ?)", (project, path, path, project)
            )
            tree = None
            if project != "plain":
                tree = "tree-" + project
                self.sql("INSERT INTO repositories VALUES (?, ?, ?)",
                         ("repo-" + project, project, path + "/.git"))
                self.sql("INSERT INTO worktrees VALUES (?, ?, ?, ?, 'main', ?, 1)",
                         (tree, project, path, path, OID))
            self.sql("INSERT INTO tasks VALUES (?, ?, ?, 'Demo', '{}', 1)",
                     ("task-" + project, project, tree))
        for name in ("first", "second", "pending"):
            path = "/demo/" + name
            self.sql("INSERT INTO materials VALUES (?, 'root', ?, ?)", (name, path, path))
            if name == "pending":
                self.sql("INSERT INTO material_links VALUES (?, 'a', 'bbbbbbb', NULL, 'candidate')",
                         (name,))
            else:
                self.sql("INSERT INTO material_links VALUES (?, 'a', ?, ?, 'confirmed')",
                         (name, OID[:7], OID))
        self.sql(
            "INSERT INTO bookmarks (id, project_id, worktree_id, cwd_display_path, "
            "material_id, material_display_path, material_oid, material_relpath, "
            "task_id, task_revision, head_oid, saved_ms) VALUES ('mark', 'a', 'tree-a', "
            "'/demo/a', 'first', '/demo/first', ?, 'docs/report.md', 'task-a', 1, ?, 2)",
            (OID, OID)
        )
        self.start_run("run-1")

    def tearDown(self):
        self.assertEqual(self.sql("PRAGMA foreign_key_check").fetchall(), [])
        self.assertEqual(self.sql("PRAGMA integrity_check").fetchone(), ("ok",))

    def start_run(self, run_id, started=3):
        self.sql(
            "INSERT INTO runs (id, project_id, task_id, task_revision, task_name, "
            "worktree_id, cwd_display_path, started_ms) "
            "VALUES (?, 'a', 'task-a', 1, 'Demo', 'tree-a', '/demo/a', ?)",
            (run_id, started)
        )

    def test_distinct_materials_can_share_a_commit(self):
        rows = self.sql("SELECT material_id FROM material_links WHERE full_oid=? "
                        "ORDER BY material_id", (OID,)).fetchall()
        self.assertEqual(rows, [("first",), ("second",)])

    def test_unresolved_link_allows_bookmark_but_not_confirmation(self):
        self.sql("UPDATE bookmarks SET material_id='pending', material_oid=NULL, "
                 "material_display_path='/demo/pending', material_relpath=NULL")
        with self.assertRaises(sqlite3.IntegrityError):
            self.sql("UPDATE material_links SET state='confirmed' WHERE material_id='pending'")
        self.sql("UPDATE material_links SET state='confirmed', full_oid=? "
                 "WHERE material_id='pending'", ("b" * 64,))

    def test_project_boundaries(self):
        self.sql("INSERT INTO bookmarks (id, project_id, cwd_display_path, task_id, "
                 "task_revision, saved_ms) VALUES ('plain', 'plain', '/demo/plain', "
                 "'task-plain', 1, 4)")
        for statement in (
            "UPDATE tasks SET worktree_id='tree-b' WHERE id='task-a'",
            "UPDATE runs SET task_id='task-b'",
            "UPDATE runs SET worktree_id='tree-b'",
            "UPDATE bookmarks SET task_id='task-b' WHERE id='mark'",
            "UPDATE bookmarks SET worktree_id='tree-b' WHERE id='mark'",
            "UPDATE bookmarks SET material_id='first', material_display_path='/demo/first' "
            "WHERE id='plain'",
            "INSERT INTO worktrees VALUES ('x','plain','/x','/x',NULL,NULL,1)",
        ):
            with self.subTest(statement=statement), self.assertRaises(sqlite3.IntegrityError):
                self.sql(statement)

    def test_single_active_run_and_recovery(self):
        with self.assertRaises(sqlite3.IntegrityError):
            self.start_run("run-2")
        with self.assertRaises(sqlite3.IntegrityError):
            self.sql("UPDATE runs SET ended_ms=4")
        with self.assertRaises(sqlite3.IntegrityError):
            self.sql("UPDATE runs SET ended_ms=2, outcome='stopped'")
        self.sql("UPDATE runs SET ended_ms=4, outcome='interrupted'")
        self.start_run("run-2", started=5)
        self.assertEqual(self.sql("SELECT id FROM runs WHERE ended_ms IS NULL").fetchall(),
                         [("run-2",)])

    def test_snapshot_survives_moves_revisions_and_relinking(self):
        self.sql("UPDATE runs SET ended_ms=4, outcome='succeeded', exit_code=0")
        self.sql("UPDATE tasks SET name='New', revision=2, worktree_id=NULL WHERE id='task-a'")
        self.sql("UPDATE worktrees SET display_path='/moved/a', path_key='/moved/a', "
                 "head_oid=? WHERE id='tree-a'", ("b" * 40,))
        self.sql("UPDATE materials SET display_path='/moved/first', path_key='/moved/first' "
                 "WHERE id='first'")
        self.sql("UPDATE material_links SET full_oid=? WHERE material_id='first'", ("c" * 40,))
        self.assertEqual(
            self.sql("SELECT task_name, task_revision, worktree_id, cwd_display_path "
                     "FROM runs").fetchone(), ("Demo", 1, "tree-a", "/demo/a")
        )
        self.assertEqual(
            self.sql("SELECT cwd_display_path, head_oid, material_display_path, material_oid, "
                     "material_relpath, task_revision FROM bookmarks").fetchone(),
            ("/demo/a", OID, "/demo/first", OID, "docs/report.md", 1)
        )

    def test_bookmark_paths_and_commit_ids(self):
        for path in ("", "/abs", "C:/abs", "dir\\file", "../x", "a/../x", "./x", "a//b", "a/"):
            with self.subTest(path=path), self.assertRaises(sqlite3.IntegrityError):
                self.sql("UPDATE bookmarks SET material_relpath=?", (path,))
        for oid in ("abcd123", "x" * 40, "f" * 41):
            with self.subTest(oid=oid), self.assertRaises(sqlite3.IntegrityError):
                self.sql("UPDATE bookmarks SET material_oid=?", (oid,))
        with self.assertRaises(sqlite3.IntegrityError):
            self.sql("UPDATE bookmarks SET material_display_path=NULL")
        with self.assertRaises(sqlite3.IntegrityError):
            self.sql("UPDATE bookmarks SET material_id=NULL, material_display_path=NULL")


if __name__ == "__main__":
    unittest.main()
