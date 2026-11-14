import importlib.util
import os
import sqlite3
import tempfile
import unittest
from contextlib import closing
from pathlib import Path
from unittest.mock import patch

spec = importlib.util.spec_from_file_location("split_database", Path(__file__).parents[1] / "tools" / "split_database.py")
split_database = importlib.util.module_from_spec(spec)
spec.loader.exec_module(split_database)


def fixture(path):
    blob = os.urandom(512 * 1024)
    with closing(sqlite3.connect(path)) as db, db:
        db.executescript("CREATE TABLE players(id INTEGER PRIMARY KEY,name TEXT,free_stones INTEGER DEFAULT 0,game_money INTEGER DEFAULT 0); INSERT INTO players VALUES(1,'saved',9000000000,8000000000); CREATE TABLE master_versions(master_data_type INTEGER PRIMARY KEY,version_code INTEGER); CREATE TABLE master_data(master_data_type INTEGER PRIMARY KEY,records_messagepack BLOB,version_code INTEGER); CREATE TABLE master_cache(name TEXT PRIMARY KEY,records_messagepack BLOB); INSERT INTO master_versions VALUES(1,7);")
        db.execute("INSERT INTO master_data VALUES(1,?,7)", (blob,))
        db.execute("INSERT INTO master_cache VALUES('unm',?)", (blob,))
    return blob


class SplitDatabaseTest(unittest.TestCase):
    def test_publish_failure_keeps_player_and_does_not_create_master(self):
        with tempfile.TemporaryDirectory() as directory:
            player, master = (Path(directory) / name for name in ("player.sqlite", "master.sqlite"))
            fixture(player)
            with patch.object(split_database.os, "link", side_effect=OSError("publication failed")):
                with self.assertRaisesRegex(OSError, "publication failed"):
                    split_database.split(player, master)
            self.assertFalse(master.exists())
            self.assertEqual(sorted(p.name for p in Path(directory).iterdir()), ["player.sqlite"])
            with closing(sqlite3.connect(player)) as db:
                self.assertEqual(db.execute("SELECT name FROM players").fetchone(), ("saved",))
                self.assertEqual(db.execute("SELECT version_code FROM master_versions").fetchone(), (7,))

    def test_inplace_transfer_and_read_only_views(self):
        with tempfile.TemporaryDirectory() as directory:
            player, master = (Path(directory) / name for name in ("player.sqlite", "master.sqlite"))
            blob = fixture(player)
            split_database.split(player, master)
            with closing(sqlite3.connect(player, uri=True)) as db:
                self.assertEqual(db.execute("SELECT * FROM players").fetchall(), [(1, "saved", 9000000000, 8000000000)])
                self.assertEqual(db.execute("SELECT name FROM sqlite_master WHERE name LIKE 'master_%'").fetchall(), [])
                db.execute("ATTACH DATABASE ? AS master_store", (master.as_uri() + "?mode=ro",))
                for table in split_database.TABLES:
                    db.execute(f'CREATE TEMP VIEW "{table}" AS SELECT * FROM master_store."{table}"')
                self.assertEqual(db.execute("SELECT version_code FROM master_versions").fetchone(), (7,))
                self.assertEqual(db.execute("SELECT records_messagepack FROM master_data").fetchone(), (blob,))
                self.assertEqual(db.execute("SELECT records_messagepack FROM master_cache").fetchone(), (blob,))
                with self.assertRaises(sqlite3.OperationalError):
                    db.execute("DELETE FROM master_store.master_data")

    def test_existing_master_and_version_failure_preserve_player(self):
        with tempfile.TemporaryDirectory() as directory:
            player, master = (Path(directory) / name for name in ("player.sqlite", "master.sqlite"))
            fixture(player)
            before = player.read_bytes()
            master.write_bytes(b"keep")
            with self.assertRaises(FileExistsError):
                split_database.split(player, master)
            self.assertEqual(master.read_bytes(), b"keep")
            self.assertEqual(player.read_bytes(), before)
            master.unlink()
            with closing(sqlite3.connect(player)) as db, db:
                db.execute("UPDATE master_data SET version_code=8")
            before = player.read_bytes()
            with self.assertRaisesRegex(ValueError, "version mismatch"):
                split_database.split(player, master)
            self.assertEqual(player.read_bytes(), before)
            self.assertFalse(master.exists())

    def test_failure_during_drop_rolls_back_all_tables_and_retains_verified_master(self):
        with tempfile.TemporaryDirectory() as directory:
            player, master = (Path(directory) / name for name in ("player.sqlite", "master.sqlite"))
            fixture(player)
            def fail_after_first_drop(db):
                db.execute("DROP TABLE master_versions")
                raise RuntimeError("simulated interruption")
            with patch.object(split_database, "remove_masters", fail_after_first_drop):
                with self.assertRaisesRegex(RuntimeError, "simulated interruption"):
                    split_database.split(player, master)
            with closing(sqlite3.connect(player)) as db:
                self.assertEqual(db.execute("SELECT name FROM players").fetchone(), ("saved",))
                for table in split_database.TABLES:
                    self.assertIsNotNone(db.execute("SELECT name FROM sqlite_master WHERE type='table' AND name=?", (table,)).fetchone())
            with closing(sqlite3.connect(master)) as db:
                self.assertEqual(db.execute("PRAGMA integrity_check").fetchone(), ("ok",))
                self.assertEqual(db.execute("SELECT version_code FROM master_versions").fetchone(), (7,))

    def test_player_foreign_key_to_master_is_rejected(self):
        with tempfile.TemporaryDirectory() as directory:
            player, master = (Path(directory) / name for name in ("player.sqlite", "master.sqlite"))
            fixture(player)
            with closing(sqlite3.connect(player)) as db, db:
                db.executescript("CREATE TABLE depend(id INTEGER REFERENCES master_versions(master_data_type) ON DELETE CASCADE); INSERT INTO depend VALUES(1);")
            with self.assertRaisesRegex(ValueError, "depends on master"):
                split_database.split(player, master)
            with closing(sqlite3.connect(player)) as db:
                self.assertEqual(db.execute("SELECT * FROM depend").fetchall(), [(1,)])
                self.assertEqual(db.execute("SELECT version_code FROM master_versions").fetchone(), (7,))
            self.assertFalse(master.exists())


if __name__ == "__main__":
    unittest.main()
