"""Villager trading (python tools/trade_test.py): a villager opens its trade screen, takes what its
first offer wants, gives experience, and refuses a short payment or an unknown offer."""
import sys, os, struct
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from bedrock_client import Client, uvarint, svarint, string, read_uvarint

ok = True
def check(cond, what):
    global ok
    print(("  ok   " if cond else "  FAIL ") + what)
    ok &= bool(cond)

def command(c, line, wait=0.8):
    c.send(uvarint(0x4d) + string(line) + string("player") + bytes(16) + string("") + struct.pack("<q", 0) + bytes(1) + string(""))
    c.pump(wait)

def zz(v):
    return (v >> 1) ^ -(v & 1)

def slot(container, s):
    return bytes([container, 0, s]) + struct.pack("<i", 0)

counter = [-1100]
def request(c, actions):
    counter[0] -= 2
    body = svarint(counter[0]) + uvarint(len(actions))
    for ty, data in actions:
        body += uvarint(ty) + bytes(1) + data
    body += uvarint(0) + struct.pack("<i", 0)
    n = len(c.received)
    c.send(uvarint(0x93) + uvarint(1) + body)
    c.pump(3.0, lambda: any(p == 0x94 for p, _ in c.received[n:]))
    resp = [d for p, d in c.received[n:] if p == 0x94]
    return bool(resp) and resp[-1][1] == 0

def interact(c, eid):
    pk = uvarint(0x1e) + svarint(0) + bytes(1) + uvarint(3) + uvarint(0)
    pk += uvarint(eid) + uvarint(0) + svarint(0) + bytes(1) + bytes(8) + struct.pack("<fff", *c.pos) + struct.pack("<fff", 0, 0, 0)
    c.send(pk)

X, Z, G = 3100.5, 3100.5, 4
HOTBAR, CREATED = 28, 60
BASE = 2_000_000

c = Client("BotTrade")
c.join()
command(c, f"/tp @s {X} {G} {Z}")
c.move(X, G + 1.62, Z)
c.pump(1.0)
n = len(c.received)
command(c, f"/summon villager {X + 1.5} {G} {Z} minecraft:spawn_farmer", 2.0)
vill = []
for p, d in c.received[n:]:
    if p == 0x0d and b"villager" in d:
        v, _ = read_uvarint(d, 0)
        vill.append(zz(v))
check(vill, f"a villager is summoned ({vill})")
n = len(c.received)
if vill:
    interact(c, vill[0])
c.pump(3.0, lambda: any(p == 0x50 for p, _ in c.received[n:]))
trade = [d for p, d in c.received[n:] if p == 0x50]
check(trade, "right click opens the trade screen (UpdateTrade)")
if trade:
    data = trade[-1]
    # the first offer: what it wants (name, count)
    i = data.find(b"\x04Name") + 5
    name = data[i + 1:i + 1 + data[i]].decode()
    j = data.find(b"\x05Count", i) + 6
    qty = data[j]
    check(name.startswith("minecraft:") and 1 <= qty <= 64, f"the first offer wants {qty} {name}")
    command(c, "/gamemode survival")
    command(c, "/clear")
    command(c, f"/give @s {name.split(':')[1]} 64", 1.0)
    # the screen was closed by /clear's inventory change? open it again to be sure
    n = len(c.received)
    interact(c, vill[0])
    c.pump(2.0, lambda: any(p == 0x50 for p, _ in c.received[n:]))
    check(request(c, [(0, bytes([qty]) + slot(HOTBAR, 0) + slot(47, 4))]), f"{qty} {name} go into the trade slot")
    check(not request(c, [(10, svarint(BASE) + bytes([1])), (5, bytes([qty - 1]) + slot(47, 4)), (0, bytes([1]) + slot(CREATED, 50) + slot(HOTBAR, 8))]),
          "paying less than the offer wants is refused")
    check(not request(c, [(10, svarint(BASE + 999) + bytes([1])), (5, bytes([qty]) + slot(47, 4)), (0, bytes([1]) + slot(CREATED, 50) + slot(HOTBAR, 8))]),
          "an offer the villager does not have is refused")
    n = len(c.received)
    check(request(c, [(10, svarint(BASE) + bytes([1])), (5, bytes([qty]) + slot(47, 4)), (0, bytes([1]) + slot(CREATED, 50) + slot(HOTBAR, 8))]),
          f"the trade is accepted")
    c.pump(1.0)
    check(any(p == 0x0d and b"xp_orb" in d for p, d in c.received[n:]), "the trade gives experience")
    check(any(p == 0x50 for p, _ in c.received[n:]), "the trade screen is updated after the trade")
c.close()
print("PASS" if ok else "FAILED")
sys.exit(0 if ok else 1)
