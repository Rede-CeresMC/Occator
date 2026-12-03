"""Pistons (python tools/piston_test.py): a redstone block powers a piston, which pushes a stone
and puts its head out; without power the head goes back; a sticky piston pulls the stone back;
obsidian cannot be pushed."""
import sys, os, struct
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from bedrock_client import Client, block_id, uvarint, string, update_blocks

STONE = block_id("minecraft:stone")
OBSIDIAN = block_id("minecraft:obsidian")
RS = block_id("minecraft:redstone_block")
PISTON = block_id("minecraft:piston")
STICKY = block_id("minecraft:sticky_piston")
AIR = block_id("minecraft:air")
X, G, Z = 3200, 4, 3200

ok = True
def check(cond, what):
    global ok
    print(("  ok   " if cond else "  FAIL ") + what)
    ok &= bool(cond)

def command(c, line, wait=0.8):
    c.send(uvarint(0x4d) + string(line) + string("player") + bytes(16) + string("") + struct.pack("<q", 0) + bytes(1) + string(""))
    c.pump(wait)

since_updates = [0]
def mark(c):
    since_updates[0] = len(update_blocks(c))

def at(c, pos):
    found = None
    for p2, b in update_blocks(c)[since_updates[0]:]:
        if p2 == pos:
            found = b
    return found

def is_head(b):
    return b is not None and b not in (AIR, STONE, OBSIDIAN, RS, PISTON, STICKY)

c = Client("BotPiston")
c.join()
command(c, f"/tp @s {X + 0.5} {G} {Z - 4 + 0.5}")
c.move(X + 0.5, G + 1.62, Z - 4 + 0.5)  # yaw 0: looking south, at the piston
c.pump(1.0)
command(c, "/gamemode creative")

def setup(piston):
    for dz in range(-3, 2):
        c.break_block((X, G, Z + dz))
        c.pump(0.1)
    c.place_block((X, G, Z), 1, piston)      # faces the player: pushes north
    c.pump(0.3)
    c.place_block((X, G, Z - 1), 1, STONE)
    c.pump(0.5)

# plain piston
setup(PISTON)
mark(c)
c.place_block((X, G, Z + 1), 1, RS)
c.pump(1.5)
check(at(c, (X, G, Z - 2)) == STONE, f"the powered piston pushes the stone ({at(c, (X, G, Z - 2))})")
check(is_head(at(c, (X, G, Z - 1))), f"the piston head comes out ({at(c, (X, G, Z - 1))})")
mark(c)
c.break_block((X, G, Z + 1))
c.pump(1.5)
check(at(c, (X, G, Z - 1)) == AIR, "without power the head goes back")
check(at(c, (X, G, Z - 2)) is None, "a normal piston leaves the stone where it is")

# sticky piston pulls the stone back
c.break_block((X, G, Z - 2))
c.pump(0.2)
setup(STICKY)
c.place_block((X, G, Z + 1), 1, RS)
c.pump(1.5)
mark(c)
c.break_block((X, G, Z + 1))
c.pump(1.5)
check(at(c, (X, G, Z - 1)) == STONE and at(c, (X, G, Z - 2)) == AIR, "a sticky piston pulls the stone back")

# obsidian stops it
c.break_block((X, G, Z - 1))
c.pump(0.2)
c.place_block((X, G, Z - 1), 1, OBSIDIAN)
c.pump(0.3)
mark(c)
c.place_block((X, G, Z + 1), 1, RS)
c.pump(1.5)
check(at(c, (X, G, Z - 2)) is None and at(c, (X, G, Z - 1)) is None, "obsidian cannot be pushed")
c.close()
print("PASS" if ok else "FAILED")
sys.exit(0 if ok else 1)
