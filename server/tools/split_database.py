#!/usr/bin/env python3
"""Move master tables into a new database without copying the player database."""
import os
import sqlite3
import sys
import tempfile
from contextlib import closing
from itertools import zip_longest
from pathlib import Path

TABLES = ("master_versions", "master_data", "master_cache")
KEYS = ("master_data_type", "master_data_type", "name")


def check(db):
    if db.execute("PRAGMA integrity_check").fetchall() != [("ok",)]:
        raise ValueError("database integrity check failed")


def remove_masters(db):
    for table in TABLES:
        db.execute(f'DROP TABLE "{table}"')


def split(player, master):
    player, master = (Path(p).resolve() for p in (player, master))
    if player == master or not player.is_file():
        raise ValueError("player must exist and differ from master")
    temporary = None
    try:
        if os.path.lexists(master):
            raise FileExistsError(master)
        fd, name = tempfile.mkstemp(prefix=".ayakashi-master-", suffix=".sqlite", dir=master.parent)
        temporary = Path(name)
        os.close(fd)
        with closing(sqlite3.connect(player.as_uri() + "?mode=rw", uri=True)) as local:
            local.execute("PRAGMA foreign_keys=ON")
            local.execute("BEGIN IMMEDIATE")
            try:
                check(local)
                if local.execute("PRAGMA foreign_key_check").fetchone():
                    raise ValueError("player foreign key check failed")
                for (name,) in local.execute("SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%'"):
                    quoted = name.replace('"', '""')
                    if name not in TABLES and any(row[2] in TABLES for row in local.execute(f'PRAGMA foreign_key_list("{quoted}")')):
                        raise ValueError(f"player table depends on master: {name}")
                with closing(sqlite3.connect(temporary)) as catalog:
                    for table in TABLES:
                        schema = local.execute("SELECT sql FROM sqlite_master WHERE type='table' AND name=?", (table,)).fetchone()
                        if not schema or not schema[0]:
                            raise ValueError(f"missing master table: {table}")
                        catalog.execute(schema[0])
                        columns = len(local.execute(f'SELECT * FROM "{table}" LIMIT 0').description)
                        catalog.executemany(f'INSERT INTO "{table}" VALUES ({",".join("?" * columns)})', local.execute(f'SELECT * FROM "{table}"'))
                    catalog.commit()
                with closing(sqlite3.connect(temporary.as_uri() + "?mode=ro", uri=True)) as catalog:
                    check(catalog)
                    mismatch = catalog.execute("SELECT 1 FROM master_data d LEFT JOIN master_versions v ON v.master_data_type=d.master_data_type AND v.version_code=d.version_code WHERE v.master_data_type IS NULL LIMIT 1").fetchone()
                    if mismatch:
                        raise ValueError("master version mismatch")
                    for table, key in zip(TABLES, KEYS):
                        left = local.execute(f'SELECT * FROM "{table}" ORDER BY "{key}"')
                        right = catalog.execute(f'SELECT * FROM "{table}" ORDER BY "{key}"')
                        sentinel = object()
                        if any(a != b for a, b in zip_longest(left, right, fillvalue=sentinel)):
                            raise ValueError(f"master comparison failed: {table}")
                # Hard-link publication is atomic and never replaces an existing destination.
                os.link(temporary, master)
                temporary.unlink()
                temporary = None
                remove_masters(local)
                check(local)
                if local.execute("PRAGMA foreign_key_check").fetchone():
                    raise ValueError("player foreign key check failed")
                local.commit()
            except BaseException:
                local.rollback()
                raise
            # Full VACUUM copies player data; incremental mode can reclaim pages in place.
            if local.execute("PRAGMA auto_vacuum").fetchone()[0] == 2:
                local.execute("PRAGMA incremental_vacuum")
            check(local)
    except BaseException:
        if temporary is not None:
            temporary.unlink(missing_ok=True)
        raise


if __name__ == "__main__":
    if len(sys.argv) != 3:
        raise SystemExit("usage: split_database.py PLAYER.sqlite MASTER_NEW.sqlite")
    split(*sys.argv[1:])
    print("master split complete; full VACUUM was not run")
