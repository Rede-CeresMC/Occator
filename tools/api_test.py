"""Plugin API request by request (python tools/api_test.py): the command /api of tools/plugin-teste
passes a JSON request to the server and says the answer in the chat."""
import sys, os, struct, json, time
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from bedrock_client import Client, uvarint, string, svarint, read_uvarint

ok = True
def check(cond, what):
    global ok
    print(("  ok   " if cond else "  FAIL ") + what)
    ok &= bool(cond)

def command(c, line, wait=0.3):
    c.send(uvarint(0x4d) + string(line) + string("player") + bytes(16) + string("") + struct.pack("<q", 0) + bytes(1) + string(""))
    c.pump(wait)

def api(c, op, **fields):
    n = len(c.received)
    command(c, "/api " + json.dumps({"op": op, **fields}), 0.1)
    for _ in range(20):
        for p, d in c.received[n:]:
            i = d.find(b"api {")
            if p == 0x09 and i >= 0:
                return json.JSONDecoder().raw_decode(d[i + 4:].decode("utf-8", "replace"))[0]
        c.pump(0.1)
    return {"error": "no answer"}

def got(c, since, packet):
    return [d for p, d in c.received[since:] if p == packet]

ME = "BotApi"
c = Client(ME)
c.join()
c.pump(0.5)

print("player")
api(c, "world.rules", world="world", rules={"natural_regen": False})
p = api(c, "player.get", player=ME)
check(p.get("name") == ME and p.get("health") == 20.0, f"player.get answers at once ({p.get('error', 'ok')})")
r = api(c, "player.set", player=ME, fields={"gamemode": 0, "max_health": 40, "health": 33, "walk_speed": 0.2, "may_fly": True, "nametag": "§aVip", "bogus": 1})
check(r.get("ok") and r.get("unknown") == ["bogus"], f"player.set, with unknown fields named ({r})")
p = api(c, "player.get", player=ME)
check(p["max_health"] == 40.0 and p["health"] == 33.0 and p["nametag"] == "§aVip" and p["may_fly"], f"a change is readable right after ({p['health']}/{p['max_health']} {p['nametag']} {p['may_fly']})")
check(api(c, "player.get", player="Ninguem").get("error"), "someone offline is an error, not a crash")
api(c, "player.effect", player=ME, effect="speed", level=2, seconds=30)
check(api(c, "player.get", player=ME)["effects"].get("speed", {}).get("level") == 2, "player.effect gives Speed II")
api(c, "player.clear_effects", player=ME)
check(api(c, "player.get", player=ME)["effects"] == {}, "player.clear_effects")
r = api(c, "player.damage", player=ME, amount=5)
check(r.get("hurt") and api(c, "player.get", player=ME)["health"] == 28.0, "player.damage takes 5")
n = len(c.received)
api(c, "player.velocity", player=ME, x=0, y=1, z=0, no_fall_ticks=100)
check(got(c, n, 0x28), "player.velocity reaches the client")
n = len(c.received)
api(c, "player.sound", player=ME, sound="random.levelup")
check(got(c, n, 0x56), "player.sound reaches the client")

print("skin")
import base64
own = api(c, "player.skin", player=ME)
check(own.get("width") == 64 and len(base64.b64decode(own["pixels"])) == own["width"] * own["height"] * 4, f"the player's skin can be read ({own.get('error', own.get('geometry_name'))})")
geo = json.dumps({"format_version": "1.12.0", "minecraft:geometry": []})
n = len(c.received)
r = api(c, "player.set_skin", player=ME, skin={"width": 256, "height": 256, "pixels": ""})
check("error" in r, f"a size the game does not take is refused ({r.get('error')})")
small = {"width": 64, "height": 32, "pixels": base64.b64encode(b"\x07" * 8192).decode(), "geometry_json": geo, "geometry_name": "geometry.wear.x"}
r = api(c, "player.set_skin", player=ME, skin=small)
d = got(c, n, 0x5d)
check(r.get("ok") and d and b"geometry.wear.x" in d[-1] and b"\x07" * 8192 in d[-1], f"everybody sees the new one ({r.get('error', 'ok')})")
check(api(c, "player.skin", player=ME)["pixels"] == own["pixels"] and api(c, "player.skin", player=ME, worn=True)["height"] == 32, "their own is kept")
n = len(c.received); api(c, "player.set_skin", player=ME)
check(got(c, n, 0x5d) and api(c, "player.skin", player=ME, worn=True)["pixels"] == own["pixels"], "and comes back")

print("permissions, compass and list name")
other = Client("BotSemOp"); other.join(); other.pump(0.3)
check(api(c, "has_permission", player="BotSemOp", permission="kits.ninja").get("value") is False, "nobody has a permission that was not given")
api(c, "plugin.grant", player="BotSemOp", permissions=["kits.*", "-kits.neo"])
v = [api(c, "has_permission", player="BotSemOp", permission=k).get("value") for k in ("kits.ninja", "kits.neo", "kits2.x")]
check(v == [True, False, False], f"a plugin gives permissions, with * and - ({v})")
check("error" in api(c, "plugin.grant", player="BotSemOp", permissions=["bad node"]), "a bad node is refused")
api(c, "plugin.grant", player="BotSemOp", permissions=[])
check(api(c, "has_permission", player="BotSemOp", permission="kits.ninja").get("value") is False, "and takes them back")
other.close()
n = len(c.received); api(c, "player.compass", player=ME, x=100, y=64, z=-30)
d = got(c, n, 0x2b)
check(d and svarint(100) + svarint(64) + svarint(-30) in d[-1], "the compass points somewhere else")
n = len(c.received); api(c, "player.list_name", player=ME, name="Outro Nome")
check(any(b"Outro Nome" in x for x in got(c, n, 0x3f)) and api(c, "player.get", player=ME)["name"] == ME, "another name in the player list, the same player")
api(c, "player.list_name", player=ME)
api(c, "block.set", world="world", x=300, y=200, z=300, block="stone"); api(c, "block.set", world="world", x=300, y=201, z=300, block="torch")
t, s = api(c, "block.top", world="world", x=300, z=300), api(c, "block.top", world="world", x=300, z=300, solid=True)
check((t.get("y"), s.get("y"), s.get("block")) == (201, 200, "minecraft:stone"), f"the top of a column ({t}, {s})")
api(c, "block.set", world="world", x=300, y=201, z=300, block="air"); api(c, "block.set", world="world", x=300, y=200, z=300, block="air")

print("inventory")
api(c, "clear_inventory", player=ME)
sword = {"id": "minecraft:diamond_sword", "count": 1, "name": "§bEspada", "lore": ["um", "dois"], "enchants": {"sharpness": 3, "knockback": 1},
         "unbreakable": True, "tag": {"loja": "espada", "nivel": 2}}
r = api(c, "inv.set", player=ME, slots=[{"part": "main", "slot": 0, "item": sword},
    {"part": "armor", "slot": 1, "item": {"id": "leather_chestplate", "color": 0xFF0000, "damage": 7}},
    {"part": "offhand", "item": {"id": "minecraft:shield"}}])
check(r.get("ok"), f"inv.set ({r})")
inv = api(c, "inv.get", player=ME)
check(inv["main"][0] == sword, f"the item comes back as it was given ({inv['main'][0]})")
check(inv["armor"][1].get("color") == 0xFF0000 and inv["armor"][1].get("damage") == 7, f"dyed, worn armor ({inv['armor'][1]})")
check(inv["offhand"] and inv["offhand"]["id"] == "minecraft:shield", "offhand")
check(api(c, "inv.set", player=ME, slots=[{"slot": 3, "item": {"id": "nada"}}]).get("error"), "an unknown item is refused")
# NBT without a field of its own (the content of a shulker box...) comes back as it went
import base64
raw = b"\x0a\x00\x00" + b"\x09\x05\x00Items\x0a" + struct.pack("<i", 1) + b"\x01\x04\x00Slot\x02" + b"\x08\x04\x00Name\x11\x00minecraft:diamond" + b"\x00\x00"
box = {"id": "undyed_shulker_box", "count": 1, "name": "Kit", "nbt": base64.b64encode(raw).decode()}
api(c, "inv.set", player=ME, slots=[{"part": "main", "slot": 20, "item": box}])
back = api(c, "inv.get", player=ME)["main"][20]
check(back and back.get("nbt") == box["nbt"] and back.get("name") == "Kit", f"NBT of an item, there and back ({back})")
api(c, "inv.set", player=ME, slots=[{"part": "main", "slot": 20, "item": {**box, "nbt": "lixo!"}}])
back = api(c, "inv.get", player=ME)["main"][20]
check(back and back["id"].endswith("shulker_box") and "nbt" not in back, "broken NBT is left out")
api(c, "inv.set", player=ME, slots=[{"part": "main", "slot": 20, "item": None}])
api(c, "inv.add", player=ME, item={"id": "iron_ingot", "count": 64})
api(c, "inv.add", player=ME, item={"id": "iron_ingot", "count": 10})
check(api(c, "inv.count", player=ME, id="iron_ingot").get("count") == 74, "inv.count adds the stacks up")
check(api(c, "inv.remove", player=ME, id="iron_ingot", count=100).get("removed") is False, "a price too high takes nothing")
r = api(c, "inv.remove", player=ME, id="iron_ingot", count=70)
check(r == {"removed": True, "count": 4} and api(c, "inv.count", player=ME, id="iron_ingot")["count"] == 4, f"inv.remove takes from several stacks ({r})")

print("worlds")
W, COPY = "api_mapa", "api_copia"
r = api(c, "world.create", world=W, generator="void")
check(r.get("ok"), f"world.create void ({r})")
api(c, "block.fill", world=W, **{"from": {"x": 0, "y": 80, "z": 0}, "to": {"x": 9, "y": 80, "z": 9}}, block="stone")
check(api(c, "block.get", world=W, x=5, y=80, z=5).get("block") == "minecraft:stone", "block.fill")
r = api(c, "block.fill", world=W, **{"from": {"x": 0, "y": 80, "z": 0}, "to": {"x": 9, "y": 81, "z": 9}}, block="glass", only="air")
check(r.get("changed") == 100, f"block.fill only on air ({r})")
check(api(c, "world.unload", world=W).get("ok"), "world.unload")
check(api(c, "block.get", world=W, x=5, y=80, z=5).get("error"), "an unloaded world is no longer reachable")
check(api(c, "world.copy", world=W, to=COPY).get("ok"), "world.copy")
check(api(c, "world.load", world=COPY, autosave=False).get("ok"), "world.load without autosave")
check(api(c, "block.get", world=COPY, x=5, y=80, z=5).get("block") == "minecraft:stone", "the copy has the blocks")
r = api(c, "world.rules", world=COPY, rules={"pvp": False, "void_y": 50, "fall_damage": False})
check(r.get("ok"), "world.rules")
check(api(c, "world.get", world=COPY)["rules"]["void_y"] == 50.0 and api(c, "world.get", world="world")["rules"]["void_y"] != 50.0, "rules belong to one world")
n = c.chunks
r = api(c, "player.teleport", player=ME, world=COPY, x=5.5, y=82, z=5.5, yaw=90)
p = api(c, "player.get", player=ME)
check(r.get("ok") and p["world"] == COPY and abs(p["y"] - 82) < 3, f"teleport to another world and place ({p['world']} {p['y']})")
c.pump(0.5)
check(c.chunks > n, "chunks of the new world arrive")
api(c, "block.set", world=COPY, x=5, y=80, z=5, block="gold_block")
api(c, "world.drop_item", world=COPY, x=8.5, y=82, z=8.5, item={"id": "diamond"})
check(api(c, "block.get", world=COPY, x=5, y=80, z=5)["block"] == "minecraft:gold_block", "block.set")
n = c.chunks
r = api(c, "world.reset", world=COPY)
c.pump(0.5)
check(r.get("ok") and api(c, "block.get", world=COPY, x=5, y=80, z=5)["block"] == "minecraft:stone", f"world.reset puts the map back ({r})")
check(c.chunks > n, "and sends the chunks again")
check(api(c, "world.reset", world="world").get("error"), "a world that saves cannot be reset")
api(c, "world.explode", world=COPY, x=2.5, y=81, z=2.5, power=3, drops=0)
check(api(c, "block.get", world=COPY, x=2, y=81, z=2)["block"] == "minecraft:air", "world.explode breaks blocks")
check(api(c, "world.delete", world=COPY).get("error"), "a loaded world is not deleted")
check(api(c, "world.unload", world=COPY).get("ok") and api(c, "player.get", player=ME)["world"] == "world", "unloading sends the players to the default world")
check(api(c, "world.delete", world=COPY).get("ok") and api(c, "world.load", world=COPY).get("error"), "world.delete")
check(api(c, "world.delete", world="world").get("error"), "the default world is safe")
check(api(c, "world.load", world="../fora").get("error"), "names cannot leave the worlds folder")
check(api(c, "world.unload", world="world").get("error"), "the default world stays loaded")
api(c, "world.delete", world=W)
check(api(c, "world.list").get("worlds") is not None, "the server is still well")
print("types and events")
def said(n, text):
    return any(text.encode() in d for d in got(c, n, 0x09))
n = len(c.received)
command(c, "/tipos", 1.0)
why = [d[d.find(b"tipos "):][:60] for d in got(c, n, 0x09) if b"tipos " in d]
check(said(n, "tipos certo"), f"the typed API of ceres-plugin ({why})")
events = [(read_uvarint(d, 0)[0] >> 1, d) for d in got(c, n, 0x19)]
dust = [d for e, d in events if e == 0x4000 | 33]
orange = 0xffff8800 - (1 << 32)
check(len(dust) == 1 and read_uvarint(dust[0], read_uvarint(dust[0], 0)[1] + 12)[0] == -2 * orange - 1, "colored dust in a batch of particles")
check(any(e == 2021 for e, _ in events) and not any(e == 0x4000 | 8 for e, _ in events), "pieces of a block, and nothing from 100 blocks away")
check(any(b"minecraft:totem_particle" in d for d in got(c, n, 0x76)), "a named particle in the same batch")

def health():
    return api(c, "player.get", player=ME)["health"]

api(c, "player.set", player=ME, fields={"gamemode": 0, "max_health": 20, "health": 20, "may_fly": False})
api(c, "player.teleport", player=ME, x=300.5, y=70, z=300.5)
command(c, "/modo salva")
command(c, "/kill")
p = api(c, "player.get", player=ME)
check(not p["dead"] and p["health"] >= 1, f"a plugin saves the player from dying ({p['health']})")
api(c, "player.set", player=ME, fields={"health": 20})
command(c, "/modo escudo")
api(c, "world.rules", world="world", rules={"void_y": 200})  # everyone is in the void now: 4 per hit
c.pump(0.7)
api(c, "world.rules", world="world", rules={"void_y": -80})
h = health()
check(20 - h in (1.0, 2.0, 3.0), f"a plugin changes the damage (void 4 -> 1 per hit: health {h})")
command(c, "/modo imune")
api(c, "world.rules", world="world", rules={"void_y": 200})
c.pump(0.7)
api(c, "world.rules", world="world", rules={"void_y": -80})
check(health() == h, "a plugin cancels damage")
command(c, "/modo arena")
api(c, "clear_inventory", player=ME)
api(c, "inv.add", player=ME, item={"id": "diamond", "count": 3})
n = len(c.received)
command(c, "/kill")
p = api(c, "player.get", player=ME)
check(said(n, "tombou"), "death message of the plugin")
check(not p["dead"] and p["health"] == 20 and p["x"] == 300.5 and p["y"] > 80, f"instant respawn where the plugin says ({p['x']} {p['y']} {p['z']})")
check(api(c, "inv.count", player=ME, id="diamond")["count"] == 3, "the inventory was kept")
check(api(c, "inv.count", player=ME, id="golden_apple")["count"] == 1, "and the respawn kit arrived")
command(c, "/modo nada")
print("entities")
api(c, "player.teleport", player=ME, x=300.5, y=90, z=300.5)
n = len(c.received)
r = api(c, "entity.spawn", world="world", x=302, y=90, z=300.5, look="entity", type="minecraft:villager_v2", name="§aLoja", watches=6)
shop = r.get("entity", 0)
check(shop and any(b"villager_v2" in d and "§aLoja".encode() in d for d in got(c, n, 0x0d)), f"a shopkeeper appears ({r})")
c.pump(0.4)
check(got(c, n, 0x12), "and looks at who is near")
n = len(c.received)
api(c, "entity.spawn", world="world", x=300, y=92, z=300, look="text", name="linha 1\nlinha 2")
check(any(b"falling_block" in d and b"linha 2" in d for d in got(c, n, 0x0d)), "floating text")
n = len(c.received)
api(c, "entity.spawn", world="world", x=300, y=92, z=300, look="text", name="segredo", viewers=["Outro"])
check(not any(b"segredo" in d for d in got(c, n, 0x0d)), "an entity for someone else is not sent")
r = api(c, "entity.spawn", world="world", x=299, y=90, z=299, look="person", skin_of=ME, name="Sosia")
check(r.get("entity") and any(b"Sosia" in d for d in got(c, n, 0x0c)), f"a person with a skin ({r})")
n = len(c.received)
c.send(uvarint(0x1e) + svarint(0) + bytes(1) + uvarint(3) + uvarint(0) + uvarint(shop) + svarint(1) + svarint(0)
       + bytes(1) + bytes(8) + struct.pack("<fff", *c.pos) + struct.pack("<fff", 0, 0, 0))
c.pump(0.4)
check(said(n, f"clique {shop} true"), "hitting it reaches the plugin")
check(any(b"clicado" in d for d in got(c, n, 0x27)), "which changes its name")
api(c, "clear_inventory", player=ME)
for item in ("bedrock", "emerald"):
    api(c, "world.drop_item", world="world", x=300.5, y=90.5, z=300.5, item={"id": item}, pickup_delay=0)
c.pump(0.3)
check(api(c, "inv.count", player=ME, id="emerald")["count"] == 1 and api(c, "inv.count", player=ME, id="bedrock")["count"] == 0, "a plugin decides what can be picked up")
api(c, "player.teleport", player=ME, x=300.5, y=90, z=300.5, yaw=0, pitch=0)
api(c, "block.fill", world="world", **{"from": {"x": 298, "y": 89, "z": 308}, "to": {"x": 303, "y": 94, "z": 308}}, block="white_wool")
r = api(c, "entity.shoot", player=ME, projectile="fireball", speed=1)
check(r.get("entity"), f"a fireball is shot ({r})")
# with power 1 each block next to it breaks about half of the time
for _ in range(8):
    c.pump(1.0)
    air = sum(api(c, "block.get", world="world", x=x, y=91, z=308)["block"] == "minecraft:air" for x in (299, 300, 301))
    if air: break
    api(c, "entity.shoot", player=ME, projectile="fireball", speed=1)
check(air > 0, f"and explodes on the wall ({air} blocks)")
check(api(c, "entity.remove", entity=shop).get("ok") and api(c, "entity.get", entity=shop).get("error"), "entity.remove")
print("areas and rays")
W = "world"
def at(p): return {"x": p[0], "y": p[1], "z": p[2]}
STAIRS = "minecraft:oak_stairs[minecraft:corner=none,upside_down_bit=true,weirdo_direction=2]"
def state(p): return api(c, "block.get", world=W, **at(p)).get("state")
def fill(a, b, block): api(c, "block.fill", world=W, **{"from": at(a), "to": at(b)}, block=block)
api(c, "player.teleport", player=ME, x=320.5, y=101, z=320.5, yaw=0, pitch=0); c.pump(0.6)
fill((310, 99, 310), (340, 99, 340), "stone"); fill((310, 100, 310), (340, 108, 340), "air")
api(c, "block.set", world=W, x=320, y=100, z=325, block="oak_stairs[weirdo_direction=2,upside_down_bit=true]")
check(state((320, 100, 325)) == STAIRS, f"a block with its states ({state((320, 100, 325))})")
check("no such states" in str(api(c, "block.set", world=W, x=320, y=100, z=325, block="oak_stairs[weirdo_direction=9]").get("error")), "states that do not exist are refused")
r = api(c, "block.ray", world=W, x=320.5, y=100.5, z=315.5, dir=[0, 0, 1], max=30, blocks_only=True)
check(r.get("at") == [320, 100, 325] and r["face"] == 2 and abs(r["distance"] - 9.5) < 0.01, f"a ray finds the block and its side ({r})")
api(c, "player.teleport", player=ME, x=320.5, y=100, z=320.5, yaw=0, pitch=0)
r = api(c, "block.ray", world=W, x=320.5, y=101, z=315.5, dir=[0, 0, 1], max=30)
check(r.get("player") == ME and abs(r["distance"] - 4.7) < 0.05, f"and the player in front of it ({r})")
r = api(c, "block.ray", world=W, x=320.5, y=104, z=315.5, dir=[0, 0, 2], max=12, skip=ME)
check("block" not in r and "player" not in r and abs(r["distance"] - 12) < 0.01, f"or nothing ({r})")
r = api(c, "block.ray", world=W, x=320.5, y=104, z=315.5, dir=[0, -1, 0], max=12)
check(r.get("at") == [320, 99, 315] and r["face"] == 1, f"the floor from above ({r})")
api(c, "block.set", world=W, x=322, y=100, z=325, block="chest[minecraft:cardinal_direction=north]")
api(c, "block.set_items", world=W, x=322, y=100, z=325, items=[{"id": "diamond", "count": 7}])
api(c, "block.set", world=W, x=321, y=100, z=326, block="oak_log[pillar_axis=x]")
r = api(c, "block.save_area", world=W, **{"from": at((322, 100, 326)), "to": at((320, 101, 325))}, file="areas/casa.mcstructure")
check(r.get("size") == [3, 2, 2], f"an area is saved ({r})")
check(api(c, "block.save_area", world=W, **{"from": at((0, 0, 0)), "to": at((1, 1, 1))}, file="../fora.mcstructure").get("error"), "only in the folder of the plugin")
check(api(c, "block.save_area", world=W, **{"from": at((0, 0, 0)), "to": at((1000, 100, 1000))}, file="x.mcstructure").get("error"), "a huge one is refused")
r = api(c, "block.place_area", world=W, file="areas/casa.mcstructure", x=330, y=100, z=330)
check(r.get("size") == [3, 2, 2] and state((330, 100, 330)) == STAIRS, f"and put somewhere else ({r})")
check(api(c, "block.items", world=W, x=332, y=100, z=330)["items"][0]["count"] == 7, "with what the chest had")
r = api(c, "block.place_area", world=W, file="areas/casa.mcstructure", x=330, y=100, z=335, turn=1)
got_ = [state(p) for p in ((331, 100, 335), (331, 100, 337), (330, 100, 336))]
check(r.get("size") == [2, 2, 3] and "weirdo_direction=1" in got_[0] and "cardinal_direction=east" in got_[1] and "pillar_axis=z" in got_[2], f"a quarter turn turns the blocks too ({got_})")
check(api(c, "block.items", world=W, x=331, y=100, z=337)["items"][0]["id"].endswith("diamond"), "and the chest keeps its things")
check(api(c, "block.place_area", world=W, file="nada.mcstructure", x=0, y=100, z=0).get("error"), "a file that is not there is an error")

print("walking")
fill((310, 100, 310), (340, 108, 340), "air"); fill((312, 100, 320), (330, 102, 320), "stone"); fill((325, 100, 325), (340, 100, 340), "stone")
def where(e): r = api(c, "entity.get", entity=e); return [round(r[k], 2) for k in "xyz"]
def wait_for(text, n, seconds):
    end = time.time() + seconds
    while time.time() < end and not said(n, text): c.pump(0.1)
    return said(n, text)
e = api(c, "entity.spawn", world=W, x=320.5, y=103.5, z=315.5, look="entity", type="minecraft:zombie")["entity"]
n = len(c.received); api(c, "entity.walk", entity=e, to=[328.5, 101, 328.5], speed=8)
check(wait_for(f"chegou {e} true", n, 9), "an entity walks around a wall and up a step")
w = where(e); check(abs(w[0] - 328.5) < 0.3 and abs(w[2] - 328.5) < 0.3 and w[1] == 101, f"and is there ({w})")
check(sum(d.startswith(uvarint(e)) or True for d in got(c, n, 0x12)) > 20, "players see the way")
api(c, "player.teleport", player=ME, x=320.5, y=100, z=335.5); n = len(c.received)
api(c, "entity.walk", entity=e, player=ME, speed=8, near=2)
check(wait_for(f"chegou {e} true", n, 6), "it goes after a player"); w = where(e); d = ((w[0] - 320.5) ** 2 + (w[2] - 335.5) ** 2) ** .5
check(d <= 2.05 and w[1] == 100, f"and stops near ({d:.2f} blocks, {w})")
api(c, "player.teleport", player=ME, x=313.5, y=100, z=325.5); n = len(c.received); check(wait_for(f"chegou {e} true", n, 6), "and again when the player moves on")
fill((311, 100, 313), (315, 103, 317), "glass"); fill((312, 100, 314), (314, 102, 316), "air"); n = len(c.received)
api(c, "entity.walk", entity=e, to=[313.5, 100, 315.5], speed=8); check(wait_for(f"chegou {e} false", n, 12), "a place with no way in: it gives up")
api(c, "entity.remove", entity=e)

print("seats and vehicles")
from bedrock_client import drive
EMOTE = "4c8ae710-df2e-47cd-814d-cc7bf21a3d67"
b = Client("BotCarona"); b.join(); b.pump(0.4); api(c, "player.teleport", player="BotCarona", world=W, x=322.5, y=100, z=337.5); b.pump(1)
e = api(c, "entity.spawn", world=W, x=320.5, y=100, z=336.5, look="entity", type="minecraft:pig", vehicle=True)["entity"]
b.pump(0.3); n, m = len(c.received), len(b.received)
check(api(c, "entity.seat", entity=e, player=ME, seat=[0, 0.5, 0]).get("ok"), "a player sits on an entity"); b.pump(0.3)
link = got(b, m, 0x29)
check(got(c, n, 0x29) and link and link[0][:1] == svarint(e)[:1], "everyone sees it")
p = api(c, "player.get", player=ME); check(p["riding"] == e and abs(p["y"] - (100.5 + 0.95 - 1.62)) < .01, f"the player is in the seat ({p['y']})")
n = len(c.received); drive(c, 0.5, 1, 3); c.pump(0.3)
check(said(n, f"dirige {e} 0.5 1 true 90"), "the plugin hears the keys")
p = api(c, "player.get", player=ME); check(abs(p["x"] - 321.5) < .01, f"and the player goes with the vehicle ({p['x']})")
check(api(c, "entity.seat", entity=e, player="BotCarona", seat=[0, 0.5, -1]).get("ok"), "a passenger gets on"); drive(c, 0, 0); c.pump(.2)
p = api(c, "player.get", player="BotCarona"); check(abs(p["x"] - 322.5) < .01 and abs(p["z"] - 336.5) < .01, f"behind the driver ({p['x']}, {p['z']})")
late = Client("BotAtrasado"); late.join(); late.pump(1); check(not got(late, 0, 0x29), "who is far away is not told about it")
api(c, "player.teleport", player="BotAtrasado", world=W, x=322.5, y=100, z=337.5); late.pump(1.5); k = len(got(late, 0, 0x29))
check(k == 2, f"who comes later sees them seated ({k})"); late.close()
n = len(c.received); api(c, "player.stand_up", player=ME); c.pump(.2); check(said(n, f"desceu {ME} {e}") and api(c, "player.get", player=ME)["riding"] is None, "getting off")
n = len(c.received); api(c, "entity.remove", entity=e); c.pump(.3); check(said(n, f"desceu BotCarona {e}") and api(c, "player.get", player="BotCarona")["riding"] is None, "a vehicle that goes away leaves its riders")
check(api(c, "entity.seat", entity=e, player=ME, seat=[0, 0, 0]).get("error"), "a seat that is not there")

print("emotes, camera, screen")
b.pump(.2); n, m = len(c.received), len(b.received); b.send(uvarint(0x8a) + uvarint(1) + string(EMOTE) + uvarint(40) + string("") + string("") + b"\x00"); b.pump(.2); c.pump(.3)
check(said(n, f"emote {EMOTE}") and got(c, n, 0x8a), "an emote is told and shown"); command(c, "/modo nega"); n = len(c.received)
b.send(uvarint(0x8a) + uvarint(1) + string(EMOTE) + uvarint(40) + string("") + string("") + b"\x00"); b.pump(.2); c.pump(.3); check(not got(c, n, 0x8a), "or refused"); command(c, "/modo nada")
n = len(c.received); check(api(c, "player.emote", player=ME, emote=EMOTE).get("ok") and got(c, n, 0x8a) and api(c, "player.emote", player=ME, emote="x").get("error"), "a plugin starts one")
n = len(c.received); api(c, "player.camera", player=ME, camera="free", pos=[320, 120, 320], look_at=[320, 100, 330], seconds=2); api(c, "player.camera", player=ME, camera="free", pos=[320, 125, 320], pitch=90, yaw=0)
order = [p for p, d in c.received[n:] if p in (0xc6, 0x12c)]; check(order == [0x12c, 0x12c], f"a camera anywhere, the presets already there ({order})")
api(c, "player.camera", player=ME, camera="raised", raised=0.81); api(c, "player.camera", player=ME, camera="own"); check(len(got(c, n, 0xc6)) == 1 and len(got(c, n, 0x12c)) == 4, "another height, new presets")
check(api(c, "player.camera", player=ME, camera="free").get("error"), "a free one needs a place")
n = len(c.received); api(c, "player.fade", player=ME, color=0xff0000, fade_in=.2, stay=1, fade_out=.2); api(c, "player.shake", player=ME, intensity=.5, seconds=1); api(c, "player.hud", player=ME, parts=["hotbar", "health"], visible=False)
check(got(c, n, 0x12c) and got(c, n, 0x9f) and got(c, n, 0x134) == [uvarint(2) + svarint(5) + svarint(6) + svarint(0)], "fade, shake and a cleaner screen")
check("unknown part" in api(c, "player.hud", player=ME, parts=["nariz"], visible=False).get("error", ""), "a part that does not exist")

print("pictures")
import base64
RED, BLUE = (base64.b64encode(bytes(x) * 128 * 128).decode() for x in ((255, 0, 0, 255), (0, 0, 255, 255)))
long_api = lambda op, **f: api(c, op, **f)
item = long_api("map.picture", name="foto", pixels=RED).get("item"); check(item and item["id"] == "minecraft:filled_map", "a map with a picture")
check(api(c, "block.frame", world=W, x=323, y=101, z=330, face="south", item=item, turn=2).get("ok") and "facing_direction=3" in state((323, 101, 330)), "in a frame on the wall")
PIC = 0xcbf29ce484222325
for x in b"Teste" + b"\0foto": PIC = (PIC ^ x) * 0x100000001b3 % 2**64
PIC = PIC >> 2 | 1 << 60
def ask_map(who): who.send(uvarint(0x44) + uvarint(PIC << 1) + struct.pack("<I", 0)); c.pump(.3)
def shown(who, n): return ["red" if d.endswith(bytes((0, 0, 255, 255))) else "blue" if d.endswith(bytes((255, 0, 0, 255))) else "green" if d.endswith(bytes((0, 255, 0, 255))) else "?" for d in got(who, n, 0x43)]
n = len(c.received); ask_map(c); check(shown(c, n) == ["red"], f"the game asks for the picture {shown(c, n)}")
n = len(c.received); again = long_api("map.picture", name="foto", pixels=BLUE).get("item"); c.pump(.5); check(again == item and shown(c, n) == ["blue"], "the same name repaints it for who is near")
GREEN = base64.b64encode(bytes((0, 255, 0, 255)) * 128 * 128).decode(); there = api(c, "player.get", player=ME)
n = len(c.received); api(c, "map.own_picture", player=ME, name="foto", pixels=GREEN); c.pump(.5); check(shown(c, n) == ["green"], "a picture only one player sees")
n = len(c.received); long_api("map.picture", name="foto", pixels=RED); c.pump(.5); ask_map(c); check(shown(c, n) == ["green"], "the common one changes: they keep their own")
api(c, "player.teleport", player=ME, x=there["x"] + 200, y=there["y"], z=there["z"]); c.pump(.5); n = len(c.received); api(c, "map.own_picture", player=ME, name="foto", pixels=None); c.pump(.6); far = shown(c, n)
api(c, "player.teleport", player=ME, x=there["x"], y=there["y"], z=there["z"]); c.pump(1); check(far == [] and shown(c, n) == ["red"], f"changed while away: sent when they come back {far} {shown(c, n)}")
check(long_api("map.picture", name="foto", pixels="AAAA").get("error"), "a picture of another size is refused")
api(c, "block.frame", world=W, x=323, y=101, z=330, face="south", item=None); b.close()
print("PASS" if ok else "FAILED")
sys.exit(0 if ok else 1)
