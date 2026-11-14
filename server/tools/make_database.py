#!/usr/bin/env python3
import sqlite3
import sys
from pathlib import Path

import msgpack

if len(sys.argv) != 3:
    raise SystemExit("usage: make_database.py SOURCE_MASTER_DB OUTPUT_DB")
source, output = map(Path, sys.argv[1:])
if not source.is_file() or output.exists():
    raise SystemExit("source must exist and output must be new")
with sqlite3.connect(f"file:{source.as_posix()}?mode=ro", uri=True) as old:
    versions = old.execute("SELECT master_data_type,version_code FROM master_versions").fetchall()
    cache = old.execute("SELECT name,format_version,version_code,records_messagepack,row_count FROM master_cache").fetchall()
    tables = {row[0] for row in old.execute("SELECT name FROM sqlite_master WHERE type='table'")}
    if "master_data" in tables:
        data = []
        for kind, blob, version in old.execute("SELECT master_data_type,records_messagepack,version_code FROM master_data"):
            if dict(versions).get(kind) != version:
                raise ValueError(f"master version mismatch: {kind}")
            data.append((kind, blob))
    elif "master_payloads" in tables:
        data = []
        for kind, payload in old.execute("SELECT master_data_type,messagepack FROM master_payloads"):
            decoded = msgpack.unpackb(payload, raw=False, strict_map_key=False)
            records = decoded.get("records")
            if not isinstance(records, list):
                raise ValueError(f"invalid master data type: {kind}")
            data.append((kind, msgpack.packb(records, use_bin_type=True)))
    else:
        raise SystemExit("source lacks master data")
if not versions or not cache or not data:
    raise SystemExit("incomplete master source")
with sqlite3.connect(output) as db:
    db.executescript('''
        CREATE TABLE master_versions (master_data_type INTEGER PRIMARY KEY, version_code INTEGER NOT NULL);
        CREATE TABLE master_data (master_data_type INTEGER PRIMARY KEY, records_messagepack BLOB NOT NULL, version_code INTEGER NOT NULL);
        CREATE TABLE master_cache (name TEXT PRIMARY KEY, format_version INTEGER NOT NULL, version_code INTEGER, records_messagepack BLOB, row_count INTEGER);
        CREATE TABLE players (id INTEGER PRIMARY KEY, name TEXT NOT NULL, tutorial_step INTEGER NOT NULL DEFAULT 10000, name_change_count INTEGER NOT NULL DEFAULT 0, owner_status INTEGER NOT NULL DEFAULT 0, selected_background_id INTEGER NOT NULL DEFAULT 1, last_played_episode INTEGER NOT NULL DEFAULT 0, ap INTEGER NOT NULL DEFAULT 20, max_ap INTEGER NOT NULL DEFAULT 20, ap_updated_at INTEGER NOT NULL DEFAULT 0, free_stones INTEGER NOT NULL DEFAULT 999999999, game_money INTEGER NOT NULL DEFAULT 999999999, signature_id TEXT NOT NULL UNIQUE, cipher_token BLOB NOT NULL, login_session TEXT NOT NULL);
        CREATE TABLE scenario_read_records (record_unique_id INTEGER PRIMARY KEY AUTOINCREMENT, owner_unique_id INTEGER NOT NULL REFERENCES players(id), adventure_id INTEGER NOT NULL CHECK(adventure_id BETWEEN 1 AND 2147483647), play_count INTEGER NOT NULL CHECK(play_count >= 1), skip_count INTEGER NOT NULL DEFAULT 0 CHECK(skip_count >= 0), last_read_time INTEGER NOT NULL, UNIQUE(owner_unique_id, adventure_id));
        CREATE TABLE player_backgrounds (id INTEGER PRIMARY KEY, player_id INTEGER NOT NULL REFERENCES players(id), background_id INTEGER NOT NULL);
        CREATE TABLE player_aliases (player_id INTEGER NOT NULL REFERENCES players(id), alias_id INTEGER NOT NULL, amount INTEGER NOT NULL, looked INTEGER NOT NULL DEFAULT 0, PRIMARY KEY(player_id, alias_id));
        CREATE TABLE player_features (player_id INTEGER NOT NULL REFERENCES players(id), feature TEXT NOT NULL, value BLOB, PRIMARY KEY(player_id, feature));
        CREATE TABLE quest_progress (player_id INTEGER NOT NULL REFERENCES players(id), episode_id INTEGER NOT NULL, status INTEGER NOT NULL DEFAULT 0, PRIMARY KEY(player_id, episode_id));
        CREATE TABLE battle_sessions (id INTEGER PRIMARY KEY, player_id INTEGER NOT NULL REFERENCES players(id), token TEXT NOT NULL UNIQUE, episode_id INTEGER NOT NULL, difficulty INTEGER NOT NULL, party_id INTEGER NOT NULL REFERENCES parties(id), wave_id INTEGER NOT NULL, ap_cost INTEGER NOT NULL, status TEXT NOT NULL, started_at INTEGER NOT NULL);
        CREATE TABLE mission_progress (player_id INTEGER NOT NULL REFERENCES players(id), mission_id INTEGER NOT NULL, progress_rate REAL NOT NULL, PRIMARY KEY(player_id, mission_id));
        CREATE TABLE units (id INTEGER PRIMARY KEY, player_id INTEGER NOT NULL REFERENCES players(id), unit_id INTEGER NOT NULL, level INTEGER NOT NULL DEFAULT 1);
        CREATE TABLE parties (id INTEGER PRIMARY KEY, player_id INTEGER NOT NULL REFERENCES players(id), name TEXT NOT NULL, category INTEGER NOT NULL DEFAULT 1, unit_id INTEGER REFERENCES units(id));
    ''')
    db.executemany("INSERT INTO master_versions VALUES (?, ?)", versions)
    version_map = dict(versions)
    if any(kind not in version_map for kind, _ in data):
        raise ValueError("downloaded master lacks a version")
    db.executemany("INSERT INTO master_data VALUES (?, ?, ?)", ((kind, blob, version_map[kind]) for kind, blob in data))
    db.executemany("INSERT INTO master_cache VALUES (?, ?, ?, ?, ?)", cache)
print(f"database created: {len(versions)} versions, {len(data)} mapped master types, {len(cache)} cache entries")
