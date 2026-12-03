"""Permissions (python tools/perms_test.py): a normal player cannot use /time until an operator
puts them in a group that has occator.command.time; a "-" entry takes it away again."""
import sys, os, struct
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from bedrock_client import Client, uvarint, string

ok = True
def check(cond, what):
    global ok
    print(("  ok   " if cond else "  FAIL ") + what)
    ok &= bool(cond)

def command(c, line, wait=0.8):
    n = len(c.received)
    c.send(uvarint(0x4d) + string(line) + string("player") + bytes(16) + string("") + struct.pack("<q", 0) + bytes(1) + string(""))
    c.pump(wait)
    return b"".join(d for p, d in c.received[n:] if p in (0x09, 0x4f))

def denied(out):
    return "não tem permissão".encode() in out

op = Client("BotOp")
op.join()
user = Client("BotPerm")
user.join()
op.pump(0.5); user.pump(0.5)

check(not denied(command(user, "/list")), "a normal player can use /list (default group)")
check(denied(command(user, "/time set day")), "a normal player cannot use /time")
command(op, "/perm group helper create")
command(op, "/perm group helper add occator.command.time")
command(op, "/perm user botperm group add helper")
out = command(op, "/perm check botperm occator.command.time")
check(b"tem occator.command.time" in out and "não".encode() not in out, f"/perm check says the player has it ({out[-60:]!r})")
check(not denied(command(user, "/time set day")), "in the helper group the player can use /time")
command(op, "/perm user botperm add -occator.command.time")
check(denied(command(user, "/time set day")), "a '-' entry of the player wins over the group")
command(op, "/perm user botperm remove -occator.command.time")
command(op, "/perm group helper parent add default")
check(not denied(command(user, "/time set night")), "removing the entry gives it back")
info = command(op, "/perm group helper info")
check(b"default" in info and b"occator.command.time" in info, "/perm group info shows parents and permissions")
command(op, "/perm group helper delete")
check(denied(command(user, "/time set day")), "deleting the group takes its permissions away")
op.close(); user.close()
print("PASS" if ok else "FAILED")
sys.exit(0 if ok else 1)
