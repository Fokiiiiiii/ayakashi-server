#!/usr/bin/env python3
import hashlib
import re
import sys
from pathlib import Path

if len(sys.argv) != 5:
    raise SystemExit("usage: extract_tokens.py GLOBAL_METADATA DECOMPILED_C COMMON_TOKEN.bin CACHE_TOKEN.hex")
metadata, decompiled, common_out, cache_out = map(Path, sys.argv[1:])
if common_out.exists() or cache_out.exists():
    raise SystemExit("output already exists")
with metadata.open("rb") as stream:
    stream.seek(0x8CD378)
    common = stream.read(48)
if hashlib.sha256(common).hexdigest() != "8fde7239984c49718b8bbbda3af97287d1ce675c0501de9e5254119d5330f9b1":
    raise SystemExit("unsupported global metadata")
text = decompiled.read_text(encoding="utf-8")
start = text.find("App.WorkDataMap<object>$$getToken RVA 0x2e58e7c")
end = text.find("App.WorkDataMap<object>$$unpackToken RVA", start)
if start < 0 or end < 0:
    raise SystemExit("unsupported decompilation")
pairs = re.findall(r"param_2 \+ 0x([0-9a-f]+)\) = (0x[0-9a-f]+|\d+)", text[start:end])
values = {int(offset, 16): int(value, 0) for offset, value in pairs}
try:
    cache = bytes(values[i] for i in range(0x20, 0x50))
except (KeyError, ValueError) as exc:
    raise SystemExit("incomplete cache token") from exc
if hashlib.sha256(cache).hexdigest() != "f309f6726cff1396feae15e41ab5b003379cee4dd2b9d3f8f8ad60efcffdeb48":
    raise SystemExit("unexpected cache token")
common_out.parent.mkdir(parents=True, exist_ok=True)
cache_out.parent.mkdir(parents=True, exist_ok=True)
with common_out.open("xb") as stream:
    stream.write(common)
with cache_out.open("x", encoding="ascii") as stream:
    stream.write(cache.hex())
print("extracted tokens into local files")
