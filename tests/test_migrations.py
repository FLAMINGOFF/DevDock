"""Upgrade contracts. Every v1 rule must still hold after the later migrations run."""

import sqlite3
import unittest
from pathlib import Path

import test_schema


MIGRATIONS = sorted(
    (Path(__file__).resolve().parents[1] / "src-tauri" / "migrations").glob("*.sql"))
TABLES = ("roots", "projects", "repositories", "worktrees", "materials", "material_links",
          "tasks", "runs", "bookmarks")


class UpgradedSchemaTests(test_schema.SchemaTests):
    """Repeats the v1 contracts on a populated database that has been upgraded."""

    def setUp(self):
        super().setUp()
        self.assertEqual(self.sql("PRAGMA user_version").fetchone(), (1,))
        columns = {table: self.columns(table) for table in TABLES}
        before = self.user_data(columns)
        for version, path in enumerate(MIGRATIONS, start=2):
            self.assertTrue(path.name.startswith("%04d_" % version), path.name)
            self.db.executescript(path.read_text("utf-8"))
            self.assertEqual(self.sql("PRAGMA user_version").fetchone(), (version,))
        self.assertEqual(self.user_data(columns), before)

    def columns(self, table):
        return [row[1] for row in self.sql("PRAGMA table_info(%s)" % table)]

    def user_data(self, columns):
        """Only the v1 columns. Later steps may add columns, never change what is there."""
        return {
            table: self.sql("SELECT %s FROM %s ORDER BY rowid" % (", ".join(names), table))
            .fetchall() for table, names in columns.items()
        }

    def test_only_registered_repositories_keep_git_access(self):
        rows = self.sql("SELECT id, git_access, hidden, markers_json FROM projects "
                        "ORDER BY id").fetchall()
        self.assertEqual(rows, [("a", "allowed", 0, "[]"), ("b", "allowed", 0, "[]"),
                                ("plain", "ask", 0, "[]")])

    def test_links_a_scan_could_not_have_written_are_marked_manual(self):
        rows = self.sql("SELECT material_id, manual FROM material_links "
                        "ORDER BY material_id").fetchall()
        # 'bbbbbbb' has no digits and no commit, so only a person could have added it.
        self.assertEqual(rows, [("first", 0), ("pending", 1), ("second", 0)])

    def test_records_are_numbered_in_the_order_they_were_made(self):
        self.assertEqual(self.sql("SELECT id, started_seq FROM runs").fetchall(), [("run-1", 1)])
        self.assertEqual(self.sql("SELECT id, saved_seq FROM bookmarks").fetchall(),
                         [("mark", 1)])
        # Zero means that nobody has opened the project yet.
        self.assertEqual(self.sql("SELECT DISTINCT last_opened_seq FROM projects").fetchall(),
                         [(0,)])

    def test_one_place_in_the_order_belongs_to_one_record(self):
        self.sql("UPDATE runs SET ended_ms=4, outcome='succeeded'")
        for table, order in (("runs", "started_seq"), ("bookmarks", "saved_seq")):
            columns = self.columns(table)
            again = ", ".join("'again'" if name == "id" else name for name in columns)
            with self.subTest(table=table), self.assertRaises(sqlite3.IntegrityError):
                self.sql("INSERT INTO %s SELECT %s FROM %s" % (table, again, table))
            again = again.replace(order, order + " + 1")
            self.sql("INSERT INTO %s SELECT %s FROM %s" % (table, again, table))
            newest = self.sql("SELECT id FROM %s ORDER BY %s DESC" % (table, order)).fetchone()
            self.assertEqual(newest, ("again",))

    def test_new_columns_reject_unknown_values(self):
        self.sql("INSERT INTO settings VALUES ('editor', '{\"path\":\"C:/demo/edit.exe\"}')")
        for statement in (
            "UPDATE projects SET git_access='yes'",
            "UPDATE projects SET hidden=2",
            "UPDATE projects SET markers_json='{}'",
            "UPDATE projects SET markers_json='not json'",
            "UPDATE material_links SET manual=2",
            "UPDATE material_links SET manual=NULL",
            "UPDATE runs SET started_seq=-1",
            "UPDATE runs SET started_seq=NULL",
            "UPDATE bookmarks SET saved_seq=-1",
            "UPDATE bookmarks SET saved_seq=NULL",
            "UPDATE projects SET last_opened_seq=-1",
            "UPDATE projects SET last_opened_seq=NULL",
            "INSERT INTO settings VALUES ('theme', 'not json')",
        ):
            with self.subTest(statement=statement), self.assertRaises(sqlite3.IntegrityError):
                self.sql(statement)


if __name__ == "__main__":
    unittest.main()
