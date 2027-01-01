"""Admin tools (python tools/admin_test.py [run folder]): /tps shows the metrics and /backup
makes a backup folder with the worlds and players (LevelDB tables as hard links)."""
import json, sys, os, struct
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from bedrock_client import Client, uvarint, string

RUN = sys.argv[1] if len(sys.argv) > 1 else "target/test-run"

ok = True
def check(cond, what):
    global ok
    print(("  ok   " if cond else "  FAIL ") + what)
    ok &= bool(cond)

def command(c, line, wait=1.0):
    n = len(c.received)
    c.send(uvarint(0x4d) + string(line) + string("player") + bytes(16) + string("") + struct.pack("<q", 0) + bytes(1) + string(""))
    c.pump(wait)
    return b"".join(d for p, d in c.received[n:] if p in (0x09, 0x4f))

c = Client("BotOp")
c.join()
c.pump(0.5)
out = command(c, "/tps")
check(b"TPS" in out and b"Mem" in out and b"Chunks" in out, "/tps shows TPS, memory and chunks")
# a world that was made and deleted: the backups after it must still work
for op in ({"op": "world.create", "world": "backup_gone"}, {"op": "world.unload", "world": "backup_gone"}, {"op": "world.delete", "world": "backup_gone"}):
    out = command(c, "/api " + json.dumps(op), 1.5)
check(b'"ok"' in out and not os.path.isdir(os.path.join(RUN, "worlds", "backup_gone")), f"a world made by a plugin is deleted ({out[-80:]!r})")
before = set(os.listdir(os.path.join(RUN, "backups"))) if os.path.isdir(os.path.join(RUN, "backups")) else set()
out = command(c, "/backup", 5.0)
check(b"backup" in out and b"feito" in out, f"/backup reports the backup ({out[-120:]!r})")
after = set(os.listdir(os.path.join(RUN, "backups"))) if os.path.isdir(os.path.join(RUN, "backups")) else set()
new = sorted(after - before)
check(len(new) == 1 and not new[0].endswith(".partial"), f"a backup folder was made ({new})")
if new:
    b = os.path.join(RUN, "backups", new[0])
    check(os.path.isfile(os.path.join(b, "worlds", "world", "level.dat")), "the backup has the world's level.dat")
    check(os.path.isdir(os.path.join(b, "worlds", "world", "db")), "the backup has the world's database")
    if os.path.isdir(os.path.join(RUN, "players")):
        check(os.path.isdir(os.path.join(b, "players")), "the backup has the players")
    check(not os.path.exists(os.path.join(b, "worlds", "world", "db", "LOCK")), "the database lock is left out")
out = command(c, "/backup list")
check(new and new[0].encode() in out, "/backup list shows it")
c.close()
print("PASS" if ok else "FAILED")
sys.exit(0 if ok else 1)
