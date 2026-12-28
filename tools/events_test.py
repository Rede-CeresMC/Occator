"""Events about what players do: moving, sneaking, jumping, flying, slots, clicks in the inventory,
crafting, signs, login (python tools/events_test.py). The plugin tools/plugin-teste says each one in
the chat with /modo olha, and refuses them with /modo tranca."""
import sys, os, struct, json
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from bedrock_client import Client, block_id, uvarint, svarint, string
from recipes_lib import recipe_ids

ok = True
def check(cond, what):
    global ok
    print(("  ok   " if cond else "  FAIL ") + what, flush=True)
    ok &= bool(cond)

ME = "BotApi"
c = Client(ME); c.join(); c.pump(0.5)
def command(line, wait=0.25):
    c.send(uvarint(0x4d) + string(line) + string("player") + bytes(16) + string("") + struct.pack("<q", 0) + bytes(1) + string(""))
    c.pump(wait)
def api(op, **f):
    n = len(c.received)
    command("/api " + json.dumps({"op": op, **f}), 0.05)
    for _ in range(60):
        for p, d in c.received[n:]:
            i = d.find(b"api {")
            if p == 0x09 and i >= 0: return json.JSONDecoder().raw_decode(d[i + 4:].decode("utf-8", "replace"))[0]
        c.pump(0.05)
    return {"error": "no answer"}
def me(): return api("player.get", player=ME)
def said(n): return [d.decode("utf-8", "replace") for p, d in c.received[n:] if p == 0x09]
def heard(do, text, wait=0.3):
    """Runs `do` and says whether the plugin reported it."""
    n = len(c.received); do(); c.pump(wait)
    return any(text in s for s in said(n))
def flags(*fl):
    x, y, z = c.pos
    body = struct.pack("<ff", 0, 0) + struct.pack("<fff", x, y, z) + struct.pack("<fff", 0, 0, 0)
    body += uvarint(len(fl)) + b"".join(svarint(f) for f in fl) + uvarint(1) + uvarint(0) + svarint(0) + struct.pack("<ff", 0, 0)
    body += uvarint(1) + struct.pack("<fff", 0, 0, 0) + bytes(5) + struct.pack("<ff", 0, 0) + struct.pack("<fff", 0, 0, 0) + struct.pack("<ff", 0, 0)
    c.send(uvarint(0x90) + body)
def hotbar(s): c.send(uvarint(0x1f) + uvarint(1) + struct.pack("<hH", 0, 0) + uvarint(0) + bytes(1) + uvarint(0) + uvarint(0) + bytes([s, s, 0]))
def slot(container, s): return bytes([container, 0, s]) + struct.pack("<i", 0)
counter = [-5000]
def request(*actions):
    counter[0] -= 2
    body = svarint(counter[0]) + uvarint(len(actions)) + b"".join(uvarint(t) + b"\x00" + d for t, d in actions) + uvarint(0) + struct.pack("<i", 0)
    n = len(c.received)
    c.send(uvarint(0x93) + uvarint(1) + body)
    c.pump(2.0, lambda: any(p == 0x94 for p, _ in c.received[n:]))
    r = [d for p, d in c.received[n:] if p == 0x94]
    return bool(r) and r[-1][1] == 0
def take(n, a, b): return (0, bytes([n]) + a + b)
def drop(n, a): return (3, bytes([n]) + a + b"\x00")
HOTBAR, GRID, CREATED = 28, 13, 60

X, Y, Z = 320.5, 71.0, 320.5
api("player.set", player=ME, fields={"gamemode": 0, "may_fly": False, "held_slot": 0})
api("clear_inventory", player=ME)
api("block.fill", world="world", **{"from": {"x": 310, "y": 70, "z": 310}, "to": {"x": 330, "y": 70, "z": 330}}, block="minecraft:stone")
api("player.teleport", player=ME, x=X, y=Y, z=Z); c.move(X, Y + 1.62, Z); c.pump(0.3)
planks = recipe_ids(c)["minecraft:oak_planks"]

print("told")
command("/modo olha")
check(heard(lambda: c.move(X + 1, Y + 1.62, Z), "move 320 321"), "walking into another block")
check(not heard(lambda: c.move(X + 1.2, Y + 1.62, Z), "move "), "and not inside the same one")
check(heard(lambda: flags(27), "toggle sneak true") and heard(lambda: flags(28), "toggle sneak false"), "sneaking")
heard(lambda: flags(27), "x"); old = list(c.pos); api("player.teleport", player=ME, x=X + 8, y=Y, z=Z); c.pos = [old[0], old[1], old[2] - 5]
check(heard(lambda: flags(28), "toggle sneak false") and abs(me()["x"] - X - 8) < .1, "a key let go in the middle of a teleport counts, the place does not")
api("player.teleport", player=ME, x=X + 1.2, y=Y, z=Z); c.pos = [X + 1.2, Y + 1.62, Z]; c.move(*c.pos); c.pump(.2)
check(heard(lambda: flags(31), "toggle jump true"), "jumping")
check(not heard(lambda: flags(42), "toggle fly"), "flying without permission is not even asked")
api("player.set", player=ME, fields={"may_fly": True})
check(heard(lambda: flags(42), "toggle fly true") and me()["flying"], "flying")
check(heard(lambda: flags(43), "toggle fly false"), "landing")
check(heard(lambda: c.send(uvarint(0x2c) + bytes([1]) + uvarint(1) + struct.pack("<f", 0) + bytes(1)), "swing"), "swinging the arm")
api("inv.set", player=ME, slots=[{"part": "main", "slot": 4, "item": {"id": "minecraft:oak_log", "count": 3}}])
check(heard(lambda: hotbar(4), "held 4 minecraft:oak_log"), "choosing a slot")
check(heard(lambda: request(take(1, slot(HOTBAR, 4), slot(GRID, 28))), "inventory minecraft:oak_log x1 (Main, 4) (CraftGrid, 0)"), "moving an item")
check(heard(lambda: request((10, svarint(planks) + bytes([1])), (5, bytes([1]) + slot(GRID, 28)), take(4, slot(CREATED, 50), slot(HOTBAR, 6))), "craft minecraft:oak_planks x4"), "crafting")
check(api("inv.count", player=ME, id="minecraft:oak_planks").get("count") == 4, "and it really was crafted")

print("refused")
command("/modo tranca")
at = me()
n = len(c.received)
c.move(X + 4, Y + 1.62, Z); c.pump(0.3)
now = me()
check(abs(now["x"] - at["x"]) < 0.01 and any(p == 0x13 for p, _ in c.received[n:]), f"a refused step sends the player back ({at['x']:.1f} {now['x']:.1f})")
c.move(at["x"], Y + 1.62, Z); c.pump(0.2)
n = len(c.received); flags(42); c.pump(0.3)
check(not me()["flying"] and any(p == 0xbb for p, _ in c.received[n:]), "a refused flight (double jump) puts the feet back")
hotbar(1); c.pump(0.2)
check(me()["held_slot"] == 4, "the slot stays")
check(not request(take(1, slot(HOTBAR, 4), slot(HOTBAR, 7))), "the item stays")
command("/modo nada")
check(request(take(1, slot(HOTBAR, 4), slot(HOTBAR, 7))), "and moves again afterwards")

print("locks")
api("player.set", player=ME, fields={"lock_inventory": True})
check(not request(take(1, slot(HOTBAR, 7), slot(HOTBAR, 8))) and not request(drop(1, slot(HOTBAR, 7))), "a locked inventory is not touched")
api("player.set", player=ME, fields={"lock_inventory": False})
api("inv.set", player=ME, slots=[{"part": "main", "slot": 0, "item": {"id": "minecraft:compass", "lock": "slot"}},
                                  {"part": "main", "slot": 1, "item": {"id": "minecraft:clock", "lock": "inventory"}}])
check(not request(take(1, slot(HOTBAR, 0), slot(HOTBAR, 8))), "an item locked in its slot stays there")
check(not request(drop(1, slot(HOTBAR, 0))) and not request(drop(1, slot(HOTBAR, 1))), "neither is thrown away")
check(request(take(1, slot(HOTBAR, 1), slot(HOTBAR, 8))), "one locked in the inventory still moves inside it")

print("signs")
api("clear_inventory", player=ME)
def compound(name, inner): return b"\x0a" + uvarint(len(name)) + name.encode() + inner + b"\x00"
def write(pos, text):
    side = compound("FrontText", b"\x08" + uvarint(4) + b"Text" + uvarint(len(text.encode())) + text.encode())
    c.send(uvarint(0x38) + b"".join(svarint(v) for v in pos) + b"\x0a\x00" + side + b"\x00"); c.pump(0.4)
def sign(x, text):
    api("player.set", player=ME, fields={"gamemode": 1})
    c.place_block((x, 70, 320), 1, block_id("minecraft:standing_sign")); c.pump(0.4)
    n = len(c.received); write((x, 71, 320), text)
    return b"".join(d for p, d in c.received[n:] if p == 0x38)
check(b"que ****" in sign(323, "que feio"), "a plugin changes what is written")
command("/modo tranca")
check(b"segredo" not in sign(319, "segredo"), "or refuses it")
command("/modo nada")

print("mobs")
api("block.fill", world="world", **{"from": {"x": 310, "y": 71, "z": 310}, "to": {"x": 330, "y": 74, "z": 330}}, block="minecraft:air")
api("player.set", player=ME, fields={"gamemode": 0}); api("player.teleport", player=ME, x=X, y=Y, z=Z); c.move(X, Y + 1.62, Z); c.pump(.3)
def summon(kind="minecraft:cow"): return api("world.summon", world="world", type=kind, x=X + 1.5, y=Y, z=Z)
def strike(eid): c.send(uvarint(0x1e) + svarint(0) + bytes(1) + uvarint(3) + uvarint(0) + uvarint(eid) + svarint(1) + svarint(0) + bytes(9) + struct.pack("<fff", *c.pos) + bytes(12)); c.pump(.6)
def anyone(n, text): return any(text in s for s in said(n))
def cows(): return [e["entity"] for e in api("world.entities", world="world")["entities"] if e["type"] == "minecraft:cow"]
def near(eid): e = api("entity.get", entity=eid); c.pos = [e["x"] + 1, e["y"] + 1.62, e["z"]]; api("player.teleport", player=ME, x=e["x"] + 1, y=e["y"], z=e["z"]); c.move(*c.pos); c.pump(.2)
# (a plugin does not hear about what it does itself: the command does it)
was = cows(); command("/modo tranca"); command(f"/summon cow {X + 1.5} {Y} {Z}", .4); check(cows() == was, "a plugin refuses a mob"); check(summon("minecraft:nope").get("error"), "one that does not exist")
command("/modo olha"); n = len(c.received); command(f"/summon cow {X + 1.5} {Y} {Z}", .4); check(anyone(n, "nasce minecraft:cow em world") and len(cows()) == len(was) + 1, "one appears")
command("/modo nada"); cow = summon()["entity"]; near(cow); command("/modo olha")
n = len(c.received); strike(cow); check(anyone(n, f"machuca {cow} entity_attack 1 por {ME}"), "who hits it and how hard")
command("/modo tranca"); [strike(cow) for _ in range(12)]; check(api("entity.get", entity=cow).get("world"), "hits that take nothing"); command("/modo mata")
near(cow); n = len(c.received); strike(cow); check(anyone(n, f"morre minecraft:cow por {ME}"), "it dies, and who did it")
# what falls jumps to a side: the player walks around it
for dx, dz in [(0, 0), (1, 0), (1, 1), (0, 1), (-1, 1), (-1, 0), (-1, -1), (0, -1), (1, -1)]:
    x, y, z = c.pos; api("player.teleport", player=ME, x=x + dx, y=y - 1.62, z=z + dz); c.move(x + dx, y, z + dz); c.pump(.5); c.pos = [x, y, z]
inv = json.dumps(api("inv.get", player=ME)); check('"minecraft:emerald"' in inv and "beef" not in inv and "leather" not in inv, "it leaves what the plugin said")
c.pump(1); m = me(); check((m["xp_level"], m["xp_points"]) == (5, 11), f"and its experience, doubled ({m['xp_level']}, {m['xp_points']})")
command("/modo nada"); pig = summon("pig")["entity"]; n = len(c.received); check(api("entity.remove", entity=pig).get("ok"), "a mob taken away"); c.pump(.3); check(any(p == 0x0e for p, _ in c.received[n:]) and api("entity.get", entity=pig).get("error"), "and gone")

print("login")
b = Client("BotBanido")
try: b.join(timeout=3)
except RuntimeError: pass
check(not b.spawned and any("Banido pelo plugin".encode() in d for p, d in b.received if p == 0x05), "a plugin refuses a login and says why")
api("clear_inventory", player=ME)
api("player.set", player=ME, fields={"gamemode": 1, "may_fly": False})
c.close(); c.pump(0.3)
print("PASS" if ok else "FAILED")
sys.exit(0 if ok else 1)
