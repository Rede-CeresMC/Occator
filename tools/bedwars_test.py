"""A whole BedWars match played by two bots (tools/run_bedwars.sh)."""
import math, sys, os, struct, json, time
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from bedrock_client import PROTOCOL, _auth_input, Client, block_id, uvarint, svarint, string, read_uvarint

REAL = len(sys.argv) > 1 and sys.argv[1] == "real"
HERE = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..")
arenas = json.load(open(os.path.join(HERE, "plugin_data/BedWars/arenas.json" if REAL else "tools/bedwars_arena.json")))["arenas"]
MAP = " ".join(sys.argv[2:]) or "Bowser" if REAL else "Mini"
A = next(a for a in arenas if a["world"] == MAP or a["name"] == MAP)
W = A["world"]
T0 = time.time()
OLD = PROTOCOL == 2193  # 1.26.50: two fields of the inventory transaction are different
ok = True
def check(cond, what):
    global ok
    print(("  ok   " if cond else "  FAIL ") + f"[{time.time() - T0:5.1f}s] " + what, flush=True)
    ok &= bool(cond)

a, b = Client("BotBw1"), Client("BotBw2")
bots = [a, b]
def pump(s):
    end = time.time() + s
    while time.time() < end:
        for c in bots:
            c.pump(0.01)

def command(c, line, wait=0.3):
    c.send(uvarint(0x4d) + string(line) + string("player") + bytes(16) + string("") + struct.pack("<q", 0) + bytes(1) + string(""))
    pump(wait)

def api(op, **f):
    n = len(a.received)
    command(a, "/api " + json.dumps({"op": op, **f}), 0.04)
    for _ in range(100):
        for p, d in a.received[n:]:
            i = d.find(b"api {")
            if p == 0x09 and i >= 0:
                return json.JSONDecoder().raw_decode(d[i + 4:].decode("utf-8", "replace"))[0]
        pump(0.02)
    return {"error": "no answer"}

def info(c):
    """The player as the plugins see it. Each open world has its own place on the map (c.off)."""
    i = api("player.get", player=c.name)
    c.off = tuple(api("world.get", world=i.get("world")).get("origin", (0, 0)))
    return i
def real(c, p): return (p[0] + c.off[0], p[1], p[2] + c.off[1])
def inv(c): return api("inv.get", player=c.name)
def count(c, item): return api("inv.count", player=c.name, id=item).get("count", -1)
def give(c, item, n=1):
    while n > 0:
        api("inv.add", player=c.name, item={"id": item, "count": min(n, 64)}); n -= 64
def block(p): return api("block.get", world=W, x=p[0], y=p[1], z=p[2]).get("block")
def got(c, n, pid): return [d for p, d in c.received[n:] if p == pid]
def said(c, n, text): return any(text.encode() in d for p, d in c.received[n:] if p in (0x09, 0x58))
def tp(c, x, y, z, yaw=0.0, pitch=0.0):
    api("player.teleport", player=c.name, x=x, y=y, z=z, yaw=yaw, pitch=pitch)
    c.move(x, y + 1.62, z, pitch=pitch, yaw=yaw)
    c.pos = [x, y + 1.62, z]
    pump(0.15)

def click_air(c):
    item = struct.pack("<hH", 0, 0) + uvarint(0) + bytes(1) + uvarint(0) + uvarint(0)
    data = (uvarint(1) if OLD else svarint(1)) + bytes([1]) + svarint(0) * 3 + bytes([255]) + svarint(0) + bytes(1) + item
    data += struct.pack("<fff", *real(c, c.pos)) + struct.pack("<fff", 0, 0, 0) + uvarint(0) + bytes([1, 0])
    c.send(uvarint(0x1e) + svarint(0) + bytes(1) + uvarint(2) + uvarint(0) + data)
    pump(0.25)

def touch(c, eid, attack=True):
    c.send(uvarint(0x1e) + svarint(0) + bytes(1) + uvarint(3) + uvarint(0) + uvarint(eid) + svarint(1 if attack else 0) + svarint(0)
           + bytes(0 if OLD else 1) + bytes(8) + struct.pack("<fff", *real(c, c.pos)) + struct.pack("<fff", 0, 0, 0))
    pump(0.3)

def place(c, clicked, face, name, slot=3):
    b = block_id("minecraft:" + name)
    item = struct.pack("<hH", 1, 1) + uvarint(0) + b"\x00" + uvarint(b & 0xffffffff) + uvarint(0)
    data = svarint(0) + b"\x01" + b"".join(svarint(v) for v in real(c, clicked)) + bytes([face]) + svarint(slot) + b"\x00" + item
    data += struct.pack("<fff", *real(c, c.pos)) + struct.pack("<fff", 0.5, 1.0, 0.5) + uvarint(0) + b"\x01\x00"
    c.send(uvarint(0x1e) + svarint(0) + b"\x00" + uvarint(2) + uvarint(0) + data)
    pump(0.3)

def mine(c, pos, seconds=1.2):
    """Breaks a block like a survival player: start, wait, done."""
    c.send(_auth_input(c, [(0, pos, 1)]))
    pump(seconds)
    c.send(_auth_input(c, [(26, pos, 1)]))
    pump(0.4)

def hold(c, slot): api("player.set", player=c.name, fields={"held_slot": slot})
def put_in_hand(c, item, tag=None, n=1):
    """An item in the first slot of the hotbar, held."""
    it = {"id": item, "count": n}
    if tag: it["tag"] = {"bw": tag}
    api("inv.set", player=c.name, slots=[{"part": "main", "slot": 3, "item": it}])
    hold(c, 3)

counter = [-900]
def click_menu(c, s):
    slot = lambda k, i: bytes([k, 0, i]) + struct.pack("<i", 0)
    counter[0] -= 2
    body = svarint(counter[0]) + uvarint(1) + uvarint(0) + bytes(1) + bytes([1]) + slot(7, s) + slot(59, 0) + uvarint(0) + struct.pack("<i", 0)
    c.send(uvarint(0x93) + uvarint(1) + body)
    pump(0.3)

spots = {}
def visit(c, eid):
    x, y, z = spots[eid]
    side = 1.5 if ta["spawn"][0] > x else -1.5
    free = [(dx, dz) for dx, dz in ((side, 0), (-side, 0), (0, 1.5), (0, -1.5))
            if all(block((math.floor(x + dx), math.floor(y) + h, math.floor(z + dz))) == "minecraft:air" for h in (0, 1))]
    dx, dz = (free or [(side, 0)])[0]
    tp(c, x + dx, y, z + dz)
    touch(c, eid, attack=False)

def npc(c, text, near):
    """Entity id of the closest shopkeeper with this name."""
    best = None
    for p, d in c.received:
        if p != 0x0d or text.encode() not in d: continue
        eid, i = read_uvarint(d, 0); rid, i = read_uvarint(d, i)
        ln, i = read_uvarint(d, i); i += ln
        x, y, z = struct.unpack("<fff", d[i:i + 12]); x -= c.off[0]; z -= c.off[1]
        dd = (x - near[0]) ** 2 + (y - near[1]) ** 2 + (z - near[2]) ** 2
        if best is None or dd < best[0]: best = (dd, rid, (x, y, z))
    if best: spots[best[1]] = best[2]
    return best and best[1]

def heard(*who):
    """Every sound of the game the bots heard: names of events, (name, data) and numbers of effects."""
    out = set()
    for c in who:
        for p, d in c.received:
            if p == 0x7b:
                ln, i = read_uvarint(d, 0); z, _ = read_uvarint(d, i + ln + 12); name = d[i:i + ln].decode()
                out |= {name, (name, (z >> 1) ^ -(z & 1))}
            elif p == 0x19: out.add(read_uvarint(d, 0)[0] >> 1)
    return out

def team_of(c):
    tag = info(c)["nametag"]
    codes = {"red": "§c", "blue": "§9", "green": "§2", "yellow": "§e", "cyan": "§3", "white": "§f", "pink": "§d", "gray": "§8", "orange": "§6",
             "light_blue": "§b", "lime": "§a", "purple": "§5", "brown": "§6", "black": "§0"}
    return next(t for t in A["teams"] if tag.startswith(codes[t["color"]]) and
                sum((p - q) ** 2 for p, q in zip(t["cages"][0][:3] if t["cages"] else t["spawn"][:3], [info(c)[k] for k in "xyz"])) < 400)

print("lobby")
a.join(); b.join(); pump(0.7)
if not REAL:
    api("world.create", world=W, generator="void")
    box = lambda p, q, blk: api("block.fill", world=W, **{"from": dict(zip("xyz", p)), "to": dict(zip("xyz", q))}, block=blk)
    for x in (0, 60):
        box([x - 8, 63, -8], [x + 8, 63, 8], "stone")
    for z in (10, -10):
        box([28, 63, z - 2], [32, 63, z + 2], "stone")
    for x, at in (("4", 4), ("55", 55)):
        api("block.set", world=W, x=at, y=64, z=0, block="bed")
        api("block.set", world=W, x=at + 1, y=64, z=0, block="bed")
    api("block.set", world=W, x=-2, y=64, z=4, block="chest")
    api("block.set", world=W, x=-2, y=64, z=-4, block="ender_chest")
    print("  bed:", block([5, 64, 0]), api("world.unload", world=W))
i = inv(a)["main"]
check(i[0] and i[0]["id"] == "minecraft:compass" and i[8]["id"] == "minecraft:book", "lobby items")
hold(a, 0)
n = len(a.received)
click_air(a)
check(got(a, n, 0x2e), "the compass opens the menu of modes")
n = len(a.received)
click_menu(a, 4)
check(got(a, n, 0x32) or got(a, n, 0x31), "another mode redraws it")
command(a, "/bw sair")

print("cages")
for c in bots:
    command(c, f"/bw jogar {A['mode']} {A['name']}", 0.8)
pa, pb = info(a), info(b)
check(pa.get("world") == W and pb.get("world") == W, f"both are in the map ({pa.get('world')}, {pb.get('world')})")
ta, tb = team_of(a), team_of(b)
check(ta["color"] != tb["color"], f"in different teams ({ta['color']}, {tb['color']})")
cage = [int(v // 1) for v in ta["cages"][0][:3]]
check("stained_glass" in (block([cage[0], cage[1] - 1, cage[2]]) or "") and pa["immobile"], "held in a glass cage")
for c, t in ((a, ta), (b, tb)):
    c.move(t["cages"][0][0], t["cages"][0][1] + 1.62, t["cages"][0][2])
n = len(b.received)
command(a, "/bwadmin iniciar", 4.6)
check(said(b, n, "PARTIDA INICIADA"), "the match starts after the countdown")
pa = info(a)
check(pa["gamemode"] == 0 and not pa["immobile"] and abs(pa["x"] - ta["spawn"][0]) < 1.5, f"in the base, in survival ({pa['x']}, {pa['y']}, {pa['z']})")
i = inv(a)
check(i["main"][0]["id"] == "minecraft:wooden_sword" and i["armor"][0]["id"] == "minecraft:leather_helmet" and i["armor"][0].get("color"), "sword and dyed armor")
check(block([cage[0], cage[1] - 1, cage[2]]) == "minecraft:air", "the cage is gone")

print("forge and shop")
gen = next(g for g in A["generators"] if g["type"] == "iron" and (g.get("team") == ta["color"] or abs(g["pos"][0] - ta["spawn"][0]) < 20 and abs(g["pos"][2] - ta["spawn"][2]) < 20))
tp(a, *gen["pos"])
pump(3)
iron = count(a, "iron_ingot")
check(iron >= 3, f"the forge gives iron ({iron})")
tp(a, *ta["spawn"][:3])
api("inv.remove", player=a.name, id="iron_ingot", count=iron)
shop = npc(a, "Loja de Itens", ta["spawn"]); ups = npc(a, "Loja de Upgrades", ta["spawn"])
check(shop and ups, f"shopkeepers ({shop}, {ups})")
give(a, "iron_ingot", 50); give(a, "gold_ingot", 20); give(a, "diamond", 20)
iron = count(a, "iron_ingot")
n = len(a.received)
visit(a, shop)
check(got(a, n, 0x2e), "clicking the shopkeeper opens the shop")
tiles = [d for d in got(a, n, 0x38) if b"pairx" in d and "Loja de Itens".encode() in d]
check(len(tiles) == 2 and got(a, n, 0x31) and read_uvarint(got(a, n, 0x31)[-1], 1)[0] == 54, f"as a double chest of 54 slots ({len(tiles)} halves)")
click_menu(a, 2)   # blocks
click_menu(a, 19)
wool = f"{ta['color']}_wool"
check(count(a, wool) == 16 and iron - count(a, "iron_ingot") in range(0, 5), f"16 wool of the team for 4 iron ({count(a, wool)}, {iron}->{count(a, 'iron_ingot')})")
click_menu(a, 3)   # weapons
click_menu(a, 20)  # iron sword
i = inv(a)["main"]
check(i[0]["id"] == "minecraft:iron_sword" and not any(x and x["id"] == "minecraft:wooden_sword" for x in i), f"the iron sword takes the place of the wooden one ({i[0]})")
for page in (2, 5, 6, 7): click_menu(a, page)
click_menu(a, 4)
click_menu(a, 19)
check(inv(a)["armor"][0]["id"] == "minecraft:chainmail_helmet", f"permanent armor ({inv(a)['armor'][0]['id']})")
# a favorite: the book, the product, a slot of the first page
n = len(a.received)
click_menu(a, 49); click_menu(a, 2); click_menu(a, 19)
check(said(a, n, "Item removido dos favoritos"), "a favorite of the first page taken out")
click_menu(a, 2); click_menu(a, 19)
check(said(a, n, "Escolha um slot vazio"), "a product chosen as a favorite")
click_menu(a, 19)
check(said(a, n, "Favorito salvo"), "and saved in a slot")
click_menu(a, 49)
before = count(a, wool)
click_menu(a, 19)
check(count(a, wool) == before + 16, f"which sells it ({before} -> {count(a, wool)})")
api("inv.remove", player=a.name, id=wool, count=16)
n = len(a.received)
api("player.close_window", player=a.name)
visit(a, ups)
check(got(a, n, 0x2e), "the upgrades shop opens")
click_menu(a, 20); click_menu(a, 21)
i = inv(a)
check(i["main"][0].get("enchants", {}).get("sharpness") == 1 and i["armor"][0]["enchants"].get("protection") == 1, "Sharpness and Protection for the team")
click_menu(a, 31)
check(count(a, "diamond") == 20 - 4 - 2 - 1, f"upgrades and a trap paid in diamonds ({count(a, 'diamond')})")
api("player.close_window", player=a.name)

locks = [d for c in bots for p, d in c.received if b"minecraft:item_lock" in d]
check(not locks, "no item has the red mark of a locked one")

def punch(c, pos):
    c.send(_auth_input(c, [(0, pos, 1)])); pump(0.15)
    c.send(_auth_input(c, [(1, pos, 1)])); pump(0.3)

if A.get("chests"):
    print("chests")
    cx, cy, cz = next(p for p in sorted(A["chests"], key=lambda p: sum((u - v) ** 2 for u, v in zip(p, ta["spawn"]))) if "ender" not in block(p)) if REAL else (-2, 64, 4)
    tp(a, cx + 0.5, cy + 1.0, cz + 0.5)
    put_in_hand(a, "gold_ingot", n=7)
    others = count(a, "gold_ingot") - 7
    punch(a, (cx, cy, cz))
    check(count(a, "gold_ingot") == others and inv(a)["main"][3] is None, f"a hit on the chest stores what is in the hand ({count(a, 'gold_ingot')}, {others})")
    hold(a, 0); punch(a, (cx, cy, cz))
    check(inv(a)["main"][0]["id"] == "minecraft:iron_sword", "but not the sword")
    if not REAL:
        tp(a, -1.5, 65, -3.5)
        put_in_hand(a, "diamond", n=5); had = count(a, "diamond")
        punch(a, (-2, 64, -4))
        check(count(a, "diamond") == had - 5 and any(x and x["id"] == "minecraft:diamond" for x in inv(a)["ender"]), "and in the ender chest")
    check(any("DEPOSITAR".encode() in d for p, d in a.received if p in (0x0d, 0x27)), "the text over the chests")
check(any(b"bedwars:diamond_generator" in d for p, d in a.received if p == 0x0d), "small turning blocks over the generators")

print("blocks")
if not REAL:
    n = len(a.received)
    api("inv.set", player=a.name, slots=[{"part": "main", "slot": 3, "item": {"id": wool, "count": 16}}]); hold(a, 3)
    tp(a, 3.5, 64, 3.5)
    place(a, (3, 63, 6), 1, wool)
    check(block([3, 64, 6]) == "minecraft:" + wool, f"wool placed ({block([3, 64, 6])})")
    mine(a, (3, 64, 6), 1.6)
    check(block([3, 64, 6]) == "minecraft:air", "and broken again")
    place(a, (3, 63, 6), 1, wool)
    mine(a, (3, 63, 7), 9)
    check(block([3, 63, 7]) == "minecraft:stone", "the map does not break")
    place(a, (-4, 63, 2), 1, wool)
    check(block([-4, 64, 2]) == "minecraft:air", "nor is the forge walled in")
    # TNT next to it
    put_in_hand(a, "tnt")
    place(a, (3, 63, 5), 1, "tnt")
    check(block([3, 64, 5]) == "minecraft:air" and any(b"minecraft:tnt" in d for d in got(a, n, 0x0d)), "TNT lights itself")
    pump(3.3)
    check(block([3, 64, 6]) == "minecraft:air" and block([3, 63, 6]) == "minecraft:stone", "and breaks the wool but not the map")
    tp(a, 7.5, 64, 0.5, yaw=-90.0, pitch=0.0)
    put_in_hand(a, "egg", "bridge_egg")
    click_air(a); pump(2.5)
    bridge = [x for x in range(9, 50, 3) if "minecraft:" + wool in (block([x, 64, 0]), block([x, 63, 0]), block([x, 62, 0]))]
    check(len(bridge) >= 6, f"the bridge egg makes a bridge ({len(bridge)} of 14 columns)")
    check(count(a, "egg") == 0, "and is used up")
    put_in_hand(a, "fire_charge", "fireball")
    tp(a, 7.5, 64, 0.5, yaw=-90.0, pitch=20.0)
    n = len(a.received)
    click_air(a); pump(1.0)
    left = [x for x in range(9, 50, 3) if "minecraft:" + wool in (block([x, 64, 0]), block([x, 63, 0]), block([x, 62, 0]))]
    check(len(left) < len(bridge), f"a fireball breaks part of it ({len(bridge)} -> {len(left)})")
    # at the feet: the explosion and the fireball push together
    pump(2.2)
    tp(a, 7.5, 64, 5.5, yaw=-90.0, pitch=70.0)
    put_in_hand(a, "fire_charge", "fireball")
    n = len(a.received)
    click_air(a); pump(0.8)
    pushes = [struct.unpack("<fff", d[read_uvarint(d, 0)[1]:][:12]) for d in got(a, n, 0x28) if read_uvarint(d, 0)[0] == info(a)["entity"]]
    check(pushes and abs(pushes[-1][1] - 0.95) < 0.03 and abs(pushes[-1][0] - 0.62) < 0.05, f"a fireball at the feet throws as in PocketMine ({pushes})")
    # and in the air, over it: far higher
    pump(2.3)
    tp(a, 6.5, 65.2, 5.5, yaw=-90.0, pitch=80.0)
    put_in_hand(a, "fire_charge", "fireball")
    n = len(a.received)
    click_air(a); pump(0.5)
    pushes = [struct.unpack("<fff", d[read_uvarint(d, 0)[1]:][:12]) for d in got(a, n, 0x28) if read_uvarint(d, 0)[0] == info(a)["entity"]]
    check(pushes and 1.5 < pushes[-1][1] < 1.85, f"more so in the middle of a jump ({pushes})")
    put_in_hand(a, "potion", "speed")
    click_air(a); pump(1.9); click_air(a)
    check(info(a)["effects"].get("speed", {}).get("level") == 2 and count(a, "potion") == 0, f"Speed II from the potion ({info(a)['effects']})")
    put_in_hand(a, "magma_cream", "slingshot")
    n = len(a.received); click_air(a)
    check(got(a, n, 0x28) and count(a, "magma_cream") == 0, "the slingshot throws the player")

print("trap, fight, bed")
bed = [int(v) for v in ta["bed"]]
pump(2.5)
n = len(a.received)
tp(b, bed[0] + 0.5, bed[1] + 1.0, bed[2] + 2.5)
pump(1.3)
check(said(a, n, "ARMADILHA ATIVADA") and "blindness" in info(b)["effects"], f"the trap blinds the intruder ({info(b)['effects']})")
mine(b, tuple(bed))
check(block(bed) == "minecraft:air" and said(a, n, "CAMA DESTRU"), f"the enemy bed is broken ({block(bed)})")
n = len(a.received)
tp(a, *ta["spawn"][:3]); sx, sy, sz = ta["spawn"][:3]
free = [(dx, dz) for dx, dz in ((1.5, 0), (-1.5, 0), (0, 1.5), (0, -1.5))
        if all(block((math.floor(sx + dx), math.floor(sy) + h, math.floor(sz + dz))) == "minecraft:air" for h in (0, 1))]
side = (free or [(1.5, 0)])[0]
print(f"  sides with room next to the spawn: {free}", [block((math.floor(sx + dx), math.floor(sy) + h, math.floor(sz + dz))) for dx, dz in ((1.5, 0), (-1.5, 0)) for h in (0, 1)])
tp(b, sx + side[0], sy, sz + side[1])
hold(a, 0)
hp = info(b)["health"]
touch(a, info(b)["entity"])
hp2 = info(b)["health"]
check(hp2 < hp, f"a hit hurts ({hp} -> {hp2})")
give(b, "emerald", 3)
tp(b, ta["spawn"][0], A.get("void_y", 0) - 10 if not REAL else -40, ta["spawn"][2] + 3)
b.pump(0.1); pump(1.2)
pb = info(b)
check(pb["gamemode"] == 0 and pb["ghost"] and pb["may_fly"] and pb["invisible"] and said(a, n, "jogado no vazio"), f"falling after a hit is a kill (mode {pb['gamemode']}, ghost {pb.get('ghost')})")
if not REAL:
    # nobody can hurt the dead, and a block put where they are pushes them aside
    x, z = 57.5, 6.5
    tp(b, x, 64, z)
    tp(a, x - 2, 64, z)
    hp = info(b)["health"]; touch(a, info(b)["entity"])
    check(info(b)["health"] == hp, "the dead are not hit")
    at = (math.floor(x), 63, math.floor(z))
    api("inv.set", player=a.name, slots=[{"part": "main", "slot": 7, "item": {"id": wool, "count": 4}}]); hold(a, 7)
    place(a, at, 1, wool, slot=7)
    p = info(b)
    check(block([at[0], 64, at[2]]) == "minecraft:" + wool and (abs(p["x"] - x) > 0.4 or abs(p["z"] - z) > 0.4), f"a block goes where they are and they step aside ({p['x']}, {p['y']}, {p['z']})")
check(count(a, "emerald") == 3, f"with what the victim had ({count(a, 'emerald')})")
pump(5.2)
pb = info(b)
check(not pb["ghost"] and pb["gamemode"] == 0 and abs(pb["x"] - tb["respawn"][0] if "respawn" in tb else pb["x"] - tb["spawn"][0]) < 1.5 and pb["health"] == 20, f"back after 5 seconds ({pb['x']}, {pb['y']}, {pb['z']})")

print("connection lost")
n = len(a.received)
b.close(); a.pump(1.0)
check(said(a, n, "para voltar") and not said(a, n, "FIM DE JOGO"), "the match waits for who fell")
b = Client("BotBw2"); b.join(); bots[1] = b
pump(1.0)
pb = info(b)
check(pb["world"] == W and pb["ghost"] and said(a, n, "voltou para a partida"), f"back in the match, waiting ({pb['world']}, mode {pb['gamemode']})")
pump(5.2)
pb = info(b)
near = tb["respawn"] if "respawn" in tb else tb["spawn"]
check(pb["gamemode"] == 0 and not pb["ghost"] and abs(pb["x"] - near[0]) < 1.5 and inv(b)["main"][0]["id"] == "minecraft:wooden_sword", f"then in the base with a sword ({pb['x']}, {pb['y']}, {pb['z']})")

print("the end")
command(a, "/bwadmin tempo 1151", 2.5)
check(said(a, n, "FIM DAS CAMAS") and block([int(v) for v in tb["bed"]]) == "minecraft:air", "late in the match every bed goes")
b.move(tb["spawn"][0], tb["spawn"][1] + 1.62, tb["spawn"][2]); pump(3.5)
n = len(b.received)
api("player.kill", player=b.name)
pump(0.5)
check(said(b, n, "DERROTA") and said(a, 0, "VIT"), "without a bed there is no coming back: the match ends")
pump(13.5)
pa, pb = info(a), info(b)
check(pa["world"] == "world" and pb["world"] == "world" and pa["gamemode"] == 2, f"back to the lobby ({pa['world']}, {pb['world']})")
check(api("world.get", world=W).get("error"), "and the map is closed")
n = len(a.received)
command(a, "/bw stats", 0.4)
check(got(a, n, 0x64), "statistics")
def numbers(c):
    n = len(c.received); command(c, "/bw stats", 0.4)
    return next(d for p, d in c.received[n:] if p == 0x64)[-400:].split(b"content")[-1]
n = len(a.received)
command(a, "/bwfav", 0.4)
check(got(a, n, 0x2e), "the favorites open in the lobby")
click_menu(a, 3); click_menu(a, 20)
check(said(a, n, "Item removido dos favoritos"), "one that is there already goes out")
click_menu(a, 3); click_menu(a, 20)
check(said(a, n, "Escolha um slot vazio"), "a product chosen there")
click_menu(a, 29)
check(said(a, n, "Favorito salvo"), "and saved")
n = len(a.received)
click_menu(a, 29)
check(said(a, n, "Favorito removido") and count(a, "minecraft:iron_sword") == 0, "a click takes it out and sells nothing")
counter[0] -= 2
a.send(uvarint(0x2f) + bytes([1]) + bytes([0]) + bytes([0])); pump(0.3)
command(a, f"/bw jogar {A['mode']} {A['name']}", 1.0)
check(block([int(v) for v in ta["bed"]]) == "minecraft:bed", "a new match finds the map as it was")
command(a, "/bw sair", 0.5)
check(info(a)["world"] == "world", "/bw sair")
if not REAL and not globals().get("TEAMS"):
    print("a match that does not count")
    before = numbers(a), numbers(b)
    for c in (a, b): command(c, f"/bw jogar {A['mode']} {A['name']}", 0.8)
    n = len(a.received)
    command(a, "/bwadmin iniciar", 0.5)
    command(a, "/bwadmin semstats", 0.3)
    check(said(a, n, "não vai contar"), "said so")
    pump(12)
    check(info(b)["gamemode"] == 0, "it started")
    command(a, "/bwadmin tempo 1151", 3)
    api("player.kill", player=b.name); pump(15)
    check(info(b)["world"] == "world", "it ended")
    check((numbers(a), numbers(b)) == before, "and the numbers are the same")
s = heard(a, b)
check({("note", 15 << 8 | n) for n in (12, 13, 14)} <= s, f"the countdown climbs, note by note {sorted(x[1] & 255 for x in s if isinstance(x, tuple) and x[0] == 'note')}")
check({"fall.big", 1000, 1009, 1018, 1051} <= s, f"a death, the shop, a launch, coming back and a purchase sound as in the game ({ {'fall.big', 1000, 1009, 1018, 1051} - s})")
print("PASS" if ok else "FAILED")
sys.exit(0 if ok else 1)
