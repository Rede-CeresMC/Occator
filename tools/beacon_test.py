"""Beacon (python tools/beacon_test.py): on a one-layer iron pyramid, paying an iron ingot for
Speed is accepted and gives the effect; Strength needs three layers and is refused."""
import sys, os, struct
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from bedrock_client import Client, block_id, uvarint, svarint, string, read_uvarint

STONE = block_id("minecraft:stone")
IRON = block_id("minecraft:iron_block")
BEACON = block_id("minecraft:beacon")
POS = (366, 71, 274)
HOTBAR = 28
SPEED, STRENGTH = 1, 5

ok = True
def check(cond, what):
    global ok
    print(("  ok   " if cond else "  FAIL ") + what)
    ok &= bool(cond)

def command(c, line):
    c.send(uvarint(0x4d) + string(line) + string("player") + bytes(16) + string("") + struct.pack("<q", 0) + bytes(1) + string(""))
    c.pump(0.6)

def slot(container, s):
    return bytes([container, 0, s]) + struct.pack("<i", 0)

counter = [-900]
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

def pay(primary, secondary):
    return [(8, svarint(primary) + svarint(secondary)), (5, bytes([1]) + slot(8, 27))]

c = Client("BotBeacon")
c.join()
c.move(POS[0] + 0.5, 71.62, POS[2] - 3.5)
c.pump(0.5)
command(c, "/gamemode creative")
# a 3x3 iron layer at y-1 (clicking air places into it)
for dx in (-1, 0, 1):
    for dz in (-1, 0, 1):
        layer = (POS[0] + dx, POS[1] - 1, POS[2] + dz)
        c.break_block(layer)
        c.pump(0.1)
        c.place_block(layer, 1, IRON)
        c.pump(0.2)
c.pump(1.0)
c.break_block(POS)
c.place_block(POS, 1, BEACON)
c.pump(1.0)
command(c, "/gamemode survival")
command(c, "/clear")
n = len(c.received)
command(c, "/give @s iron_ingot 2")
c.pump(2.0, lambda: any(p == 0x32 for p, _ in c.received[n:]))

n = len(c.received)
c.place_block(POS, 1, 0)
c.pump(3.0, lambda: any(p == 0x2e for p, _ in c.received[n:]))
opens = [d for p, d in c.received[n:] if p == 0x2e]
check(opens and opens[-1][1] == 13, f"clicking a beacon opens it ({opens and opens[-1][1]})")
check(request(c, [(0, bytes([1]) + slot(HOTBAR, 0) + slot(8, 27))]), "an iron ingot goes into the payment slot")
check(not request(c, pay(STRENGTH, 0)), "strength is refused on a one-layer pyramid")
n = len(c.received)
check(request(c, pay(SPEED, 0)), "paying for speed is accepted")
c.pump(1.5)
effects = []
for p, d in c.received[n:]:
    if p == 0x1c:
        _, q = read_uvarint(d, 0)
        effects.append(d[q:q + 3])
check(any(e[0] == 1 and e[1] == SPEED * 2 for e in effects), f"the player gets speed ({effects})")
check(any(p == 0x38 for p, _ in c.received[n:]), "the beacon's new powers are sent to the client")
check(not request(c, pay(SPEED, 0)), "paying again with an empty slot is refused")

c.close()
print("PASS" if ok else "FAILED")
sys.exit(0 if ok else 1)
