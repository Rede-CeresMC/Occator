"""New items, blocks and mobs of the example mod (tools/run_mods.sh)."""
import sys, os, struct, json, time, zipfile, io
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from bedrock_client import PROTOCOL, _auth_input, uvarint, svarint, string, read_uvarint
from pack_client import PackClient
from recipes_lib import recipe_ids

OLD = PROTOCOL == 2193
W, G = "world", 4
ok = True
def check(cond, what):
    global ok
    print(("  ok   " if cond else "  FAIL ") + what, flush=True)
    ok &= bool(cond)

c = PackClient("BotMods")
def command(line, wait=0.3):
    c.send(uvarint(0x4d) + string(line) + string("player") + bytes(16) + string("") + struct.pack("<q", 0) + bytes(1) + string(""))
    c.pump(wait)

def api(op, **f):
    n = len(c.received)
    command("/api " + json.dumps({"op": op, **f}), 0.04)
    for _ in range(100):
        for p, d in c.received[n:]:
            i = d.find(b"api {")
            if p == 0x09 and i >= 0:
                return json.JSONDecoder().raw_decode(d[i + 4:].decode("utf-8", "replace"))[0]
        c.pump(0.02)
    return {"error": "no answer"}

def block(p): return api("block.get", world=W, x=p[0], y=p[1], z=p[2]).get("block")
def put(p, name): return api("block.set", world=W, x=p[0], y=p[1], z=p[2], block=name)
def count(item): return api("inv.count", player=c.name, id=item).get("count", -1)
def hold(item, n=1):
    r = api("inv.set", player=c.name, slots=[{"part": "main", "slot": 3, "item": {"id": item, "count": n}}])
    api("player.set", player=c.name, fields={"held_slot": 3})
    return r
def held(): return api("inv.held", player=c.name)
def info(): return api("player.get", player=c.name)
def tp(x, y, z, yaw=0.0):
    api("player.teleport", player=c.name, x=x, y=y, z=z, yaw=yaw)
    c.move(x, y + 1.62, z, yaw=yaw)
    c.pos = [x, y + 1.62, z]
    c.pump(0.2)

def fnv(name, states=b""):
    """Network id of a block state, the way the client works it out."""
    d = b"\x0a\x00\x00\x08\x04\x00name" + struct.pack("<H", len(name)) + name.encode() + b"\x0a\x06\x00states" + states + b"\x00\x00"
    h = 0x811c9dc5
    for b in d: h = ((h ^ b) * 0x01000193) & 0xffffffff
    return h

def facing(v): return b"\x03" + struct.pack("<H", 14) + b"occator:facing" + struct.pack("<i", v)

def use_on(clicked, face, block_rid=0, slot=3):
    item = struct.pack("<hH", 1, 1) + uvarint(0) + b"\x00" + uvarint(block_rid) + uvarint(0)
    data = svarint(0) + b"\x01" + b"".join(svarint(v) for v in clicked) + bytes([face]) + svarint(slot) + b"\x00" + item
    data += struct.pack("<fff", *c.pos) + struct.pack("<fff", 0.5, 1.0, 0.5) + uvarint(0) + b"\x01\x00"
    c.send(uvarint(0x1e) + svarint(0) + b"\x00" + uvarint(2) + uvarint(0) + data)
    c.pump(0.4)

def click_air():
    item = struct.pack("<hH", 0, 0) + uvarint(0) + bytes(1) + uvarint(0) + uvarint(0)
    data = (uvarint(1) if OLD else svarint(1)) + bytes([1]) + svarint(0) * 3 + bytes([255]) + svarint(0) + bytes(1) + item
    data += struct.pack("<fff", *c.pos) + struct.pack("<fff", 0, 0, 0) + uvarint(0) + bytes([1, 0])
    c.send(uvarint(0x1e) + svarint(0) + bytes(1) + uvarint(2) + uvarint(0) + data)

def attack(eid):
    c.send(uvarint(0x1e) + svarint(0) + bytes(1) + uvarint(3) + uvarint(0) + uvarint(eid) + uvarint(1) + svarint(3)
           + bytes(0 if OLD else 1) + bytes(8) + struct.pack("<fff", *c.pos) + struct.pack("<fff", 0, 0, 0))

def mine(pos, seconds):
    c.send(_auth_input(c, [(0, pos, 1)]))
    c.pump(seconds)
    c.send(_auth_input(c, [(26, pos, 1)]))
    c.pump(0.4)

def slot(k, i): return bytes([k, 0, i]) + struct.pack("<i", 0)
counter = [-900]
def request(actions):
    counter[0] -= 2
    body = svarint(counter[0]) + uvarint(len(actions))
    for ty, data in actions: body += uvarint(ty) + b"\x00" + data
    n = len(c.received)
    c.send(uvarint(0x93) + uvarint(1) + body + uvarint(0) + struct.pack("<i", 0))
    c.pump(3.0, lambda: any(p == 0x94 for p, _ in c.received[n:]))
    r = [d for p, d in c.received[n:] if p == 0x94]
    return bool(r) and r[-1][1] == 0

c.join(); c.pump(0.6)
X, Z = 8, 8
ORE, FLOWER, BLOCK = (X, G, Z), (X + 2, G, Z), (X + 4, G, Z)
MACHINES = [(X + i, G, Z + 6) for i in range(4)]

if len(sys.argv) > 1:
    check(block(BLOCK) == "rubi:ruby_block", "after a restart the block of the mod is still in the world")
    m = api("block.get", world=W, x=MACHINES[1][0], y=G, z=MACHINES[1][2])
    check(m.get("block") == "rubi:ruby_machine", f"and the turned one ({m})")
    check(count("rubi:ruby") > 0, "and the items in the inventory")
    print("PASS" if ok else "FAILED")
    sys.exit(0 if ok else 1)

# ---- what the client receives
packs = {}
for u, chunks in c.data.items():
    z = zipfile.ZipFile(io.BytesIO(b"".join(chunks[i] for i in sorted(chunks))))
    packs = {n: z.read(n) for n in z.namelist()}
check(packs, "the pack of the mod is downloaded on join")
need = ["textures/items/rubi/ruby.png", "textures/blocks/rubi/ruby_ore.png", "textures/entity/rubi/goblin.png", "blocks.json",
        "textures/item_texture.json", "textures/terrain_texture.json", "entity/goblin.entity.json", "texts/pt_BR.lang",
        "attachables/rubi_ruby_helmet.json", "models/entity/occator_humanoid.geo.json"]
check(all(n in packs for n in need), f"with every texture and definition (missing {[n for n in need if n not in packs]})")
bad = []
for n, d in packs.items():
    if n.endswith(".json"):
        try: json.loads(d)
        except ValueError as e: bad.append((n, str(e)))
check(not bad, f"its JSON files are valid {bad}")
terrain = json.loads(packs["textures/terrain_texture.json"])["texture_data"]
check(all(t["textures"] + ".png" in packs for t in terrain.values()), "every texture of the atlas exists")
last = lambda pid: next((d for p, d in reversed(c.received) if p == pid), b"")
start = last(0x0b)
check(b"rubi:ruby_ore" in start and b"data_driven_items" in start, "StartGame describes the blocks and turns the experiment on")
check(b"rubi:ruby_sword" in last(0xa2) and b"rubi:ruby_ore" in last(0xa2), "the item list has the items and the blocks")
check(b"rubi:goblin" in last(0x77), "the list of entities has the mob")
ids = recipe_ids(c)
check(len([n for n in ids if n.startswith("rubi:")]) >= 6, "the recipes are sent")

# ---- items
command("/gamemode survival"); command("/clear")
tp(X + 1.5, G, Z + 2.5)
command("/give @s rubi:ruby 5")
check(count("rubi:ruby") == 5, "/give knows the item")
hold("rubi:ruby_apple", 2)
command("/effect @s instant_health 1 1")
n = len(c.received)
click_air(); c.pump(0.4); click_air(); c.pump(0.1)
early = count("rubi:ruby_apple")
c.pump(1.2); click_air(); c.pump(0.3)
check(early == 2 and count("rubi:ruby_apple") == 1, f"the apple takes its 0.8 s to eat ({early}, {count('rubi:ruby_apple')})")

hold("rubi:ruby_helmet")
click_air(); c.pump(0.4)
armor = api("inv.get", player=c.name).get("armor", [])
check("rubi:ruby_helmet" in json.dumps(armor), f"the helmet is worn with a click ({json.dumps(armor)[:120]})")

# ---- blocks
put(ORE, "rubi:ruby_ore")
c.pump(0.2)
check(block(ORE) == "rubi:ruby_ore", "a plugin places the block by its name")
ups = [d for p, d in c.received if p == 0x15]
check(any(uvarint(fnv("rubi:ruby_ore")) in d for d in ups), "with the id the client works out")
tp(X + 1.5, G, Z + 1.5)
hold("minecraft:wooden_pickaxe")
rubies = count("rubi:ruby")
mine(ORE, 1.0)
check(block(ORE) == "rubi:ruby_ore", "it is too hard for a wooden pickaxe to break in 1 s")
hold("rubi:ruby_pickaxe")
c.pump(0.3)
mine(ORE, 0.65)   # 3 x 1.5 / 10 = 0.45 s
check(block(ORE) == "minecraft:air", "the ruby pickaxe breaks it in half a second")
c.pump(1.5)
tp(X + 0.5, G, Z + 0.5); c.pump(1.0)
got = count("rubi:ruby") - rubies
check(1 <= got <= 3, f"and it drops 1 to 3 rubies ({got})")
h = held()
check("damage" in json.dumps(h).lower(), f"the pickaxe wears ({json.dumps(h)[:140]})")

command("/gamemode creative")
tp(X + 2.5, G, Z + 3.5)
for i, (yaw, want) in enumerate([(0.0, 2), (90.0, 5), (180.0, 3), (270.0, 4)]):
    x, y, z = MACHINES[i]
    tp(x + 0.5, G, z - 2.5, yaw)
    hold("rubi:ruby_machine")
    n = len(c.received)
    use_on((x, G - 1, z), 1, fnv("rubi:ruby_machine", facing(2)))
    seen = [d for p, d in c.received[n:] if p == 0x15]
    check(any(uvarint(fnv("rubi:ruby_machine", facing(want))) in d for d in seen), f"the machine faces the player who looks at {int(yaw)} degrees")
put(BLOCK, "rubi:ruby_block"); put(FLOWER, "rubi:ruby_flower")
tp(FLOWER[0] + 0.5, G, Z + 0.5)
check(block(FLOWER) == "rubi:ruby_flower", "the flower can be walked through")
put((X + 5, G, Z), "minecraft:dirt")
api("world.explode", world=W, x=X + 5.5, y=G + 1.5, z=Z + 0.5, power=3, blocks=True)
c.pump(0.4)
check(block(BLOCK) == "rubi:ruby_block" and block((X + 5, G, Z)) == "minecraft:air", "an explosion spares only the explosion-proof block")

# ---- crafting
command("/gamemode survival"); command("/clear")
TABLE = (X - 3, G, Z)
put(TABLE, "minecraft:crafting_table")
tp(X - 2.5, G, Z + 1.5)
api("inv.set", player=c.name, slots=[{"part": "main", "slot": 0, "item": {"id": "rubi:ruby", "count": 12}},
                                     {"part": "main", "slot": 1, "item": {"id": "minecraft:stick", "count": 4}}])
use_on(TABLE, 1)
# recipes[0]: two rubies and a stick in a column
grid = [(0, 32), (0, 35), (1, 38)]
moved = all(request([(0, bytes([1]) + slot(28, s) + slot(13, g))]) for s, g in grid)
made = request([(10, svarint(ids["rubi:recipe_0"]) + b"\x01")] + [(5, bytes([1]) + slot(13, g)) for _, g in grid]
               + [(0, bytes([1]) + slot(60, 50) + slot(28, 5))])
check(moved and made and count("rubi:ruby_sword") == 1, f"the sword is crafted at the table ({moved}, {made})")
c.send(uvarint(0x2f) + b"\x01\x00\x00"); c.pump(0.3)

# ---- the mob
tp(X + 1.5, G, Z + 11.5)
command("/gamemode creative")
hold("rubi:goblin_spawn_egg")
n = len(c.received)
use_on((X + 1, G - 1, Z + 13), 1)
c.pump(0.5)
mobs = []
for p, d in c.received[n:]:
    if p == 0x0d and b"rubi:goblin" in d:
        _, i = read_uvarint(d, 0); rid, i = read_uvarint(d, i); mobs.append(rid)
check(len(mobs) == 1, f"the egg makes a goblin ({len(mobs)})")
if mobs:
    hold("rubi:ruby_sword")
    n = len(c.received)
    def of_mob(pid):
        for p, d in c.received[n:]:
            if p == pid:
                v, q = read_uvarint(d, 0)
                if v == mobs[0]: yield d[q:]
    dead = lambda: any(d[0] == 3 for d in of_mob(0x1b))
    hits, at = 0, None
    while hits < 12 and not dead():
        for d in of_mob(0x12): at = struct.unpack_from("<fff", d, 1)
        if at: c.move(at[0] + 1.2, G + 1.62, at[2])   # each hit pushes it away
        attack(mobs[0]); hits += 1; c.pump(0.6)
    # 30 health, 9 of damage a hit (and a little natural armor): 4 to 5 hits
    check(dead() and 4 <= hits <= 6, f"with 30 of health it takes the sword (9) {hits} hits to die")
    c.pump(1.6)
    fell = [d for p, d in c.received[n:] if p == 0x0f]
    check(len(fell) >= 1, f"and it drops rubies ({len(fell)})")
api("inv.add", player=c.name, item={"id": "rubi:ruby", "count": 3})
c.pump(0.3)
command("/save-all", 0.6)
print("PASS" if ok else "FAILED")
sys.exit(0 if ok else 1)
