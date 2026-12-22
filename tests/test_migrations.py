"""Upgrade contracts. Every v1 rule must still hold after the later migrations run."""

import sqlite3
import unittest
from pathlib import Path

import test_schema


MIGRATIONS = sorted(
    (Path(__file__).resolve().parents[1] / "src-tauri" / "migrations").glob("*.sql"))


class UpgradedSchemaTests(test_schema.SchemaTests):
    """Repeats the v1 contracts on a populated database that has been upgraded."""

    def setUp(self):
        super().setUp()
        self.assertEqual(self.sql("PRAGMA user_version").fetchone(), (1,))
        before = self.user_data()
        for version, path in enumerate(MIGRATIONS, start=2):
            self.assertTrue(path.name.startswith("%04d_" % version), path.name)
            self.db.executescript(path.read_text("utf-8"))
            self.assertEqual(self.sql("PRAGMA user_version").fetchone(), (version,))
        self.assertEqual(self.user_data(), before)

    def user_data(self):
        return {
            table: self.sql("SELECT * FROM " + table).fetchall()
            for table in ("repositories", "worktrees", "materials", "material_links",
                          "tasks", "runs", "bookmarks")
        }

    def test_only_registered_repositories_keep_git_access(self):
        rows = self.sql("SELECT id, git_access, hidden, markers_json FROM projects "
                        "ORDER BY id").fetchall()
        self.assertEqual(rows, [("a", "allowed", 0, "[]"), ("b", "allowed", 0, "[]"),
                                ("plain", "ask", 0, "[]")])

    def test_new_columns_reject_unknown_values(self):
        self.sql("INSERT INTO settings VALUES ('editor', '{\"path\":\"C:/demo/edit.exe\"}')")
        for statement in (
            "UPDATE projects SET git_access='yes'",
            "UPDATE projects SET hidden=2",
            "UPDATE projects SET markers_json='{}'",
            "UPDATE projects SET markers_json='not json'",
            "INSERT INTO settings VALUES ('theme', 'not json')",
        ):
            with self.subTest(statement=statement), self.assertRaises(sqlite3.IntegrityError):
                self.sql(statement)


if __name__ == "__main__":
    unittest.main()
