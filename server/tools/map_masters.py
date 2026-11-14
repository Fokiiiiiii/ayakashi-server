#!/usr/bin/env python3
import json
import re
import sqlite3
import sys
from collections import Counter, defaultdict
from pathlib import Path

import msgpack

if len(sys.argv) != 4:
    raise SystemExit("usage: map_masters.py IL2CPP_DUMP.cs DATABASE.sqlite OUTPUT.json")
dump, database, output = map(Path, sys.argv[1:])
if not dump.is_file() or not database.is_file() or output.exists():
    raise SystemExit("inputs must exist and output must be new")
text = dump.read_text(encoding="utf-8")
classes = re.findall(r"public (?:sealed )?class (\w+MasterData)\s*:\s*MasterDataBase[^\n]*\n\{(.*?)\n\s*// Methods", text, re.S)
definitions = {name: re.findall(r"public readonly [^;\n]+? (\w+);", body) for name, body in classes}
match = re.search(r"public enum MasterDataType[^\n]*\n\{(.*?)\n\}", text, re.S)
if match is None:
    raise SystemExit("MasterDataType not found")
types = {int(value): name for name, value in re.findall(r"public const MasterDataType (\w+) = (\d+);", match.group(1))}
headers = defaultdict(list)
with sqlite3.connect(f"file:{database.as_posix()}?mode=ro", uri=True) as db:
    versions = dict(db.execute("SELECT master_data_type,version_code FROM master_versions"))
    cache_versions = {}
    for name, blob, version in db.execute("SELECT name,records_messagepack,version_code FROM master_cache WHERE records_messagepack IS NOT NULL"):
        rows = msgpack.unpackb(blob, raw=False, strict_map_key=False)
        if rows and isinstance(rows[0], list) and all(isinstance(x, str) for x in rows[0]):
            headers[tuple(rows[0])].append(name)
            cache_versions[name] = version

result = {}
for kind, name in types.items():
    class_name = name if name.endswith("MasterData") else name + "MasterData"
    fields = definitions.get(class_name)
    if fields is None:
        continue
    candidates = headers.get(tuple(fields), [])
    if len(candidates) == 1:
        chosen, method = candidates[0], "unique-fields"
    else:
        matching = [x for x in candidates if cache_versions.get(x) == versions.get(kind)]
        if len(matching) != 1:
            continue
        chosen, method = matching[0], "fields-and-version"
    result[str(kind)] = {"name": name, "cache": chosen, "method": method, "version_match": versions.get(kind) == cache_versions.get(chosen)}
duplicates = [name for name, count in Counter(x["cache"] for x in result.values()).items() if count > 1]
if duplicates:
    raise SystemExit("ambiguous cache assignments")
with output.open("x", encoding="utf-8") as stream:
    json.dump(result, stream, indent=2, sort_keys=True)
    stream.write("\n")
print(f"mapped {len(result)} master types")
