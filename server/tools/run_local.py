#!/usr/bin/env python3
import os
import re
import socket
import subprocess
import sys
import time
from pathlib import Path

root = Path(__file__).resolve().parents[2]
data_dir = root / "data"
scratch = Path(os.environ.get("AYAKASHI_WORK_DIR", str(Path.home() / "Documents/Codex/2026-11-14/l2ccp-cdn/work/ayakashi-server")))
scratch.mkdir(parents=True, exist_ok=True)
serial = sys.argv[1] if len(sys.argv) == 2 else "emulator-5554"
database = Path(os.environ.get("AYAKASHI_PLAYER_DB", str(data_dir / "ayakashi-private.sqlite")))
default_master = data_dir / "ayakashi-master.sqlite"
master_database = os.environ.get("AYAKASHI_MASTER_DB", str(default_master) if default_master.is_file() else None)
token = data_dir / "common-token.bin"
profile = data_dir / "mitm-profile"
certificate = profile / "mitmproxy-ca-cert.pem"
openssl = Path("C:/Program Files/Git/usr/bin/openssl.exe")
adb = ["adb", "-s", serial]

def command(args, **kwargs):
    return subprocess.run(args, check=True, **kwargs)

for required in (database, token, certificate, openssl, *([Path(master_database)] if master_database else [])):
    if not required.is_file():
        raise SystemExit(f"missing required file: {required}")
proxy = subprocess.check_output(adb + ["shell", "settings", "get", "global", "http_proxy"], text=True).strip()
if proxy != "null":
    raise SystemExit("existing Android proxy must be cleared first")
reverse = subprocess.check_output(adb + ["reverse", "--list"], text=True)
if "tcp:18080" in reverse:
    raise SystemExit("ADB reverse port 18080 is already in use")
for port in (18080, 18081, 18082, 18083):
    with socket.socket() as sock:
        if sock.connect_ex(("127.0.0.1", port)) == 0:
            raise SystemExit(f"port {port} is already in use")
command(adb + ["shell", "su -c 'test ! -e /data/local/tmp/ayakashi-ca && test ! -e /data/local/tmp/ayakashi-mitm-ca.pem'"])
ca_hash = subprocess.check_output([str(openssl), "x509", "-inform", "PEM", "-subject_hash_old", "-in", str(certificate), "-noout"], text=True).strip()
if not re.fullmatch("[0-9a-f]{8}", ca_hash):
    raise SystemExit("invalid CA hash")
env = os.environ.copy()
env["CARGO_TARGET_DIR"] = str(scratch / "rust-target")
command(["cargo", "build", "--manifest-path", str(root / "server/Cargo.toml"), "--bins"], env=env)
server = gateway = sdk = proxy_process = None
remote_created = mounted = reverse_added = proxy_set = False
logs = []
try:
    log = (scratch / "game-server.log").open("w", encoding="utf-8")
    logs.append(log)
    server = subprocess.Popen([str(scratch / "rust-target/debug/game-server.exe"), str(database), str(token), *([master_database] if master_database else [])], stdout=log, stderr=log, creationflags=subprocess.CREATE_NO_WINDOW)
    log = (scratch / "gateway.log").open("w", encoding="utf-8")
    logs.append(log)
    gateway = subprocess.Popen([str(scratch / "rust-target/debug/gateway.exe")], stdout=log, stderr=log, creationflags=subprocess.CREATE_NO_WINDOW)
    log = (scratch / "sdk-server.log").open("w", encoding="utf-8")
    logs.append(log)
    sdk = subprocess.Popen([str(scratch / "rust-target/debug/sdk-server.exe"), str(database)], stdout=log, stderr=log, creationflags=subprocess.CREATE_NO_WINDOW)
    log = (scratch / "local-proxy.log").open("w", encoding="utf-8")
    logs.append(log)
    proxy_process = subprocess.Popen(["mitmdump", "--listen-host", "127.0.0.1", "--listen-port", "18080", "--set", f"confdir={profile}", "--set", "connection_strategy=lazy", "--set", "upstream_cert=false", "--set", "flow_detail=0", "--set", "termlog_verbosity=error", "--set", "block_global=false", "-s", str(root / "server/tools/local_proxy.py")], stdout=log, stderr=log, creationflags=subprocess.CREATE_NO_WINDOW)
    for port in (18080, 18081, 18082, 18083):
        for _ in range(80):
            with socket.socket() as sock:
                if sock.connect_ex(("127.0.0.1", port)) == 0:
                    break
            if server.poll() is not None or gateway.poll() is not None or sdk.poll() is not None or proxy_process.poll() is not None:
                raise RuntimeError("helper process exited; inspect local logs")
            time.sleep(0.25)
        else:
            raise RuntimeError(f"port {port} did not start")
    remote_created = True
    command(adb + ["push", str(certificate), "/data/local/tmp/ayakashi-mitm-ca.pem"])
    setup = f"mkdir -p /data/local/tmp/ayakashi-ca && cp -a /apex/com.android.conscrypt/cacerts/. /data/local/tmp/ayakashi-ca/ && cp /data/local/tmp/ayakashi-mitm-ca.pem /data/local/tmp/ayakashi-ca/{ca_hash}.0 && chmod 644 /data/local/tmp/ayakashi-ca/{ca_hash}.0"
    command(adb + ["shell", f"su -c '{setup}'"])
    command(adb + ["shell", "su -c 'mount --bind /data/local/tmp/ayakashi-ca /apex/com.android.conscrypt/cacerts'"])
    mounted = True
    command(adb + ["reverse", "tcp:18080", "tcp:18080"])
    reverse_added = True
    command(adb + ["shell", "settings", "put", "global", "http_proxy", "127.0.0.1:18080"])
    proxy_set = True
    command(adb + ["shell", "am", "force-stop", "jp.co.dmm.dmmgames.ayarabux"])
    command(adb + ["shell", "am", "start", "-n", "jp.co.dmm.dmmgames.ayarabux/com.unity3d.player.UnityPlayerActivity"])
    input("Local services are running. Press Enter to stop and restore settings. ")
finally:
    if proxy_set:
        subprocess.run(adb + ["shell", "am", "force-stop", "jp.co.dmm.dmmgames.ayarabux"])
        subprocess.run(adb + ["shell", "settings", "delete", "global", "http_proxy"])
    if reverse_added:
        subprocess.run(adb + ["reverse", "--remove", "tcp:18080"])
    if mounted:
        subprocess.run(adb + ["shell", "su -c 'umount /apex/com.android.conscrypt/cacerts'"])
    if remote_created:
        subprocess.run(adb + ["shell", "su -c 'rm -r /data/local/tmp/ayakashi-ca 2>/dev/null; rm /data/local/tmp/ayakashi-mitm-ca.pem 2>/dev/null'"])
    for process in (proxy_process, gateway, sdk, server):
        if process and process.poll() is None:
            process.terminate()
            process.wait(timeout=10)
    for log in logs:
        log.close()
