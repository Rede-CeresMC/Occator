"""Ender chest test (python tools/enderchest_test.py).

Two players use the same ender chest block: each sees only their own items, and the items stay
with the player (reopening shows them, breaking the block drops none of them).
"""
import sys, os
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from bedrock_client import Client, block_id, update_blocks
from containers_test_lib import command, slot, request, contents, open_chest, close_chest

STONE = block_id("minecraft:stone")
ENDER = block_id("minecraft:ender_chest")
POS = (288, 70, 266)

ok = True
def check(cond, what):
    global ok
    print(("  ok   " if cond else "  FAIL ") + what)
    ok &= bool(cond)

a = Client("BotEnder")
a.join()
a.move(288.5, 71.62, 262.5)
a.pump(0.5)
command(a, "/gamemode creative")
a.pump(0.5)
below = (POS[0], POS[1] - 1, POS[2])
a.break_block(POS)
a.place_block(below, 1, STONE)
a.pump(0.5)
a.place_block(POS, 1, ENDER)  # clicking the air there places into it
a.pump(1.0)

win = open_chest(a, POS)
check(win is not None, f"clicking an ender chest opens it (window {win})")
items = contents(a, win) if win else None
check(items is not None and len(items) == 27, "the ender chest has 27 slots")
a.received.clear()
a.send(request(-2, [(12, b"\x01\x01"), (0, b"\x20" + slot(60, 50) + slot(7, 4))]))
a.pump(3.0, lambda: any(p == 0x94 for p, _ in a.received))
resp = [d for p, d in a.received if p == 0x94]
check(resp and resp[-1][1] == 0, "putting items into the ender chest is accepted")
close_chest(a, win)

b = Client("BotEnder2")
b.join()
b.move(288.5, 71.62, 262.5)
b.pump(1.0)
wb = open_chest(b, POS)
other = contents(b, wb) if wb else None
check(other is not None and all(it[1] == 0 for it in other), "another player sees their own (empty) ender chest")
if wb:
    close_chest(b, wb)

win2 = open_chest(a, POS)
mine = contents(a, win2) if win2 else None
check(mine is not None and mine[4][1] == 32, f"the owner still sees their items ({mine[4] if mine else None})")
if win2:
    close_chest(a, win2)

a.received.clear()
a.break_block(POS)
a.pump(2.0)
check(not any(p == 0x0f for p, _ in a.received), "breaking the ender chest drops none of the stored items")
win3 = None
a.place_block(POS, 1, ENDER)
a.pump(2.0)
win3 = open_chest(a, POS)
again = contents(a, win3) if win3 else None
check(again is not None and again[4][1] == 32, "a new ender chest shows the same items")

a.close(); b.close()
print("PASS" if ok else "FAILED")
sys.exit(0 if ok else 1)
