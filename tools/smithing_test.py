"""Smithing table (python tools/smithing_test.py): a diamond sword, a netherite ingot and the
upgrade template make a netherite sword; an armor piece gets a trim; wrong slots are refused."""
import sys, os, struct
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from bedrock_client import Client, block_id, uvarint, svarint, string
from recipes_lib import recipe_ids

STONE = block_id("minecraft:stone")
TABLE = block_id("minecraft:smithing_table")
POS = (360, 70, 266)
HOTBAR, CREATED = 28, 60
INPUT, MATERIAL, TEMPLATE = (3, 51), (4, 52), (61, 53)

ok = True
def check(cond, what):
    global ok
    print(("  ok   " if cond else "  FAIL ") + what)
    ok &= bool(cond)

def command(c, line):
    c.send(uvarint(0x4d) + string(line) + string("player") + bytes(16) + string("") + struct.pack("<q", 0) + bytes(1) + string(""))
    c.pump(0.6)

def give(c, what):
    n = len(c.received)
    command(c, "/give @s " + what)
    c.pump(2.0, lambda: any(p == 0x32 for p, _ in c.received[n:]))

def slot(container, s):
    return bytes([container, 0, s]) + struct.pack("<i", 0)

counter = [-700]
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

def take(count, src, dst):
    return (0, bytes([count]) + src + dst)

def smith(net, out_slot):
    return [(10, svarint(net) + bytes([1])), (5, bytes([1]) + slot(*TEMPLATE)), (5, bytes([1]) + slot(*INPUT)),
            (5, bytes([1]) + slot(*MATERIAL)), take(1, slot(CREATED, 50), slot(HOTBAR, out_slot))]

c = Client("BotSmith")
c.join()
c.move(360.5, 71.62, 262.5)
c.pump(0.5)
ids = recipe_ids(c)
sword = ids.get("minecraft:smithing_netherite_sword")
trim = ids.get("minecraft:smithing_armor_trim")
check(sword and trim, f"CraftingData lists the smithing recipes ({sword}, {trim})")

command(c, "/gamemode creative")
c.break_block(POS)
c.place_block((POS[0], 69, POS[2]), 1, STONE)
c.pump(0.3)
c.place_block((POS[0], 69, POS[2]), 1, TABLE)
c.pump(0.6)
command(c, "/gamemode survival")
command(c, "/clear")
give(c, "diamond_sword 1")                        # hotbar 0
give(c, "netherite_ingot 2")                      # hotbar 1
give(c, "netherite_upgrade_smithing_template 1")  # hotbar 2
give(c, "iron_chestplate 1")                      # hotbar 3
give(c, "coast_armor_trim_smithing_template 1")   # hotbar 4

n = len(c.received)
c.place_block(POS, 1, 0)
c.pump(3.0, lambda: any(p == 0x2e for p, _ in c.received[n:]))
opens = [d for p, d in c.received[n:] if p == 0x2e]
check(opens and opens[-1][1] == 33, f"clicking a smithing table opens it ({opens and opens[-1][1]})")

check(request(c, [take(1, slot(HOTBAR, 2), slot(*TEMPLATE)), take(1, slot(HOTBAR, 0), slot(*INPUT)),
                  take(1, slot(HOTBAR, 1), slot(*MATERIAL))]), "template, sword and ingot go into the table")
check(not request(c, smith(trim, 5)), "the trim recipe does not fit a sword")
check(request(c, smith(sword, 5)), "the netherite sword is made")
check(not request(c, smith(sword, 6)), "it cannot be made again from empty slots")

# trim: iron chestplate + coast template + the second netherite ingot
check(request(c, [take(1, slot(HOTBAR, 4), slot(*TEMPLATE)), take(1, slot(HOTBAR, 3), slot(*INPUT)),
                  take(1, slot(HOTBAR, 1), slot(*MATERIAL))]), "trim template, chestplate and ingot go into the table")
check(not request(c, smith(sword, 6)), "the netherite recipe does not fit a chestplate")
check(request(c, smith(trim, 6)), "the chestplate gets its trim")

c.close()
print("PASS" if ok else "FAILED")
sys.exit(0 if ok else 1)
