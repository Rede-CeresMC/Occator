"""Events and requests about places and things (python tools/world_events_test.py): teleports, worlds,
commands, game mode, chests, shooting, healing, clicks in adventure mode; contents of chests, signs,
item cooldowns, people with skins from files. The plugin tools/plugin-teste tells each event in the
chat with /modo vigia and refuses them with /modo nega."""
import sys, os, struct, json, zlib
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from bedrock_client import MAGIC, Client, block_id, uvarint, svarint, string, place_block

ok = True
def check(cond, what):
    global ok
    print(("  ok   " if cond else "  FAIL ") + what, flush=True)
    ok &= bool(cond)

ME = "BotApi"
c = Client(ME); c.join(); c.pump(0.5)
def command(line, wait=0.25):
    n = len(c.received)
    c.send(uvarint(0x4d) + string(line) + string("player") + bytes(16) + string("") + struct.pack("<q", 0) + bytes(1) + string(""))
    c.pump(wait)
    return "\n".join(d.decode("utf-8", "replace") for p, d in c.received[n:] if p == 0x09)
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
def heard(do, wait=0.4):
    n = len(c.received); do(); c.pump(wait)
    return "\n".join(d.decode("utf-8", "replace") for p, d in c.received[n:] if p == 0x09)
def got(n, pid): return [d for p, d in c.received[n:] if p == pid]
X, Y, Z = 420, 71, 420
def home():
    api("player.teleport", player=ME, world="world", x=X + .5, y=Y, z=Z + .5); c.move(X + .5, Y + 1.62, Z + .5); c.pump(0.4)
def click(pos): place_block(c, pos, 1, 0)

command("/modo nada")
api("block.fill", world="world", **{"from": {"x": X - 8, "y": 70, "z": Z - 8}, "to": {"x": X + 8, "y": 70, "z": Z + 8}}, block="minecraft:stone")
api("block.fill", world="world", **{"from": {"x": X - 8, "y": 71, "z": Z - 8}, "to": {"x": X + 8, "y": 76, "z": Z + 8}}, block="minecraft:air")
api("player.set", player=ME, fields={"gamemode": 0}); api("clear_inventory", player=ME)
home()
CHEST = (X + 2, 71, Z)
api("block.set", world="world", x=CHEST[0], y=71, z=CHEST[2], block="minecraft:chest")
api("block.set", world="world", x=X, y=71, z=Z + 2, block="minecraft:standing_sign")
at = {"world": "world", "x": CHEST[0], "y": 71, "z": CHEST[2]}

print("chests and signs")
check(api("block.set_items", **at, items=[{"id": "minecraft:diamond", "count": 5}, None, {"id": "minecraft:stick", "name": "§aVara"}]).get("ok"), "filling a chest")
items = api("block.items", **at).get("items", [])
check(len(items) == 27 and items[0]["id"] == "minecraft:diamond" and items[0]["count"] == 5 and items[2]["name"] == "§aVara" and not items[1], "and reading it")
n = len(c.received); click(CHEST); c.pump(0.6)
check(got(n, 0x2e) and any("Vara".encode() in d for d in got(n, 0x31)), "the player who opens it sees the items")
n = len(c.received); api("block.set_items", **at, slots={"3": {"id": "minecraft:apple"}}); c.pump(0.3)
check(got(n, 0x31) or got(n, 0x32), "and sees it change")
check(api("block.items", **at)["items"][0]["count"] == 5, "changing one slot keeps the others")
check("error" in api("block.set_items", **at, slots={"40": {"id": "minecraft:apple"}}), "a slot that does not exist")
check("error" in api("block.items", world="world", x=X, y=70, z=Z), "stone holds nothing")
sign = {"world": "world", "x": X, "y": 71, "z": Z + 2}
n = len(c.received)
check(api("block.sign", **sign, text="Loja\n10 moedas", waxed=True).get("ok") and any(b"10 moedas" in d for d in got(n, 0x38)), "writing a sign")
check(api("block.sign", **sign).get("text") == "Loja\n10 moedas", "and reading it")

print("told")
command("/modo vigia")
check("abre minecraft:chest" in (t := heard(lambda: click(CHEST))) and "clica minecraft:chest" in t, "opening a chest")
check("comando list" in command("/list"), "any command")
check("teleport command world 423" in command(f"/tp {X + 3} 71 {Z}") , "a teleport, and why")
home()
check("fecha minecraft:chest" in heard(lambda: (click(CHEST), c.pump(0.4), home())), "a chest that closes")
check("modo Survival Adventure" in command("/gamemode adventure"), "the game mode")
check("clica minecraft:standing_sign" in heard(lambda: click((X, 71, Z + 2))), "a click on a block in adventure mode")
check("abre minecraft:chest" in heard(lambda: click(CHEST)), "where chests open too")
api("player.set", player=ME, fields={"gamemode": 2})
api("inv.set", player=ME, slots=[{"part": "main", "slot": 0, "item": {"id": "minecraft:stone", "count": 9}}])
place_block(c, (X, 70, Z + 1), 1, block_id("minecraft:stone")); c.pump(0.3)
check(api("block.get", world="world", x=X, y=71, z=Z + 1)["block"] == "minecraft:air", "but nothing is placed")
api("player.set", player=ME, fields={"gamemode": 0})
if "evento_mundo" not in api("world.list").get("worlds", []): api("world.create", world="evento_mundo", generator="void")
check("mundo world evento_mundo" in (t := command("/world evento_mundo", 0.8)) and "teleport command evento_mundo" in t, "going to another world")
home(); c.pump(0.5)
def throw(item):
    api("inv.set", player=ME, slots=[{"part": "main", "slot": 0, "item": {"id": item, "count": 9}}])
    return heard(click_air)
def click_air():
    item = struct.pack("<hH", 0, 0) + uvarint(0) + bytes(1) + uvarint(0) + uvarint(0)
    # 1.26.50 writes the action unsigned
    data = (uvarint if os.environ.get("CERES_PROTOCOL") == "2193" else svarint)(1) + bytes([1]) + svarint(0) * 3 + bytes([255]) + svarint(0) + bytes(1) + item
    data += struct.pack("<fff", *c.pos) + struct.pack("<fff", 0, 0, 0) + uvarint(0) + bytes([1, 0])
    c.send(uvarint(0x1e) + svarint(0) + bytes(1) + uvarint(2) + uvarint(0) + data)
def left(): return api("inv.count", player=ME, id="minecraft:snowball").get("count")
check("atira snowball" in throw("minecraft:snowball") and left() == 8, "throwing a snowball")
api("player.set", player=ME, fields={"health": 10, "hunger": 20, "saturation": 5})
check("cura food 1" in heard(lambda: None, 5), "healing, and why")

print("refused")
command("/modo nega")
n = len(c.received); click(CHEST); c.pump(0.5)
check(not got(n, 0x2e), "a chest that does not open")
before = me()
command(f"/tp {X + 3} 71 {Z}"); command("/gamemode creative"); command("/world evento_mundo", 0.5)
now = me()
check(now["x"] == before["x"] and now["gamemode"] == 0 and now["world"] == "world", "commands, teleports and worlds")
n = len(c.received); throw("minecraft:snowball")
check(left() == 9 and not any(b"snowball" in d for d in got(n, 0x0d)) and got(n, 0x31), "a snowball stays in the hand")
api("player.set", player=ME, fields={"health": 10, "hunger": 20, "saturation": 5}); c.pump(4.5)
check(me()["health"] == 10, "no healing")
command("/modo cura")
c.pump(5, lambda: me()["health"] > 10)
check(me()["health"] in (13, 16, 19), f"or more of it ({me()['health']})")
command("/modo nada")

print("cooldown")
api("player.cooldown", player=ME, item="snowball", ticks=30)
throw("minecraft:snowball")
check(left() == 9, "an item that has to wait")
c.pump(1.6); throw("minecraft:snowball")
check(left() == 8, "and works again later")

print("people")
part = os.environ.get("CERES_TEST_PART", "1/1").split("/")
folder = os.path.join(os.path.dirname(os.path.abspath(__file__)), "../target/test-run" + ("-" + part[0] if part[1] != "1" else ""), "plugin_data/Teste")
os.makedirs(folder, exist_ok=True)
def chunk(kind, d): return struct.pack(">I", len(d)) + kind + d + struct.pack(">I", zlib.crc32(kind + d))
pixel = bytes([201, 77, 13, 255])
with open(os.path.join(folder, "npc.png"), "wb") as f:
    f.write(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", 64, 64, 8, 6, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress((b"\0" + pixel * 64) * 64)) + chunk(b"IEND", b""))
def person(name, **skin):
    n = len(c.received)
    r = api("entity.spawn", world="world", x=X + 3, y=71, z=Z + 3, look="person", name=name, skin=skin)
    return r, any(name.encode() in d for d in got(n, 0x0c)), b"".join(got(n, 0x3f))
r, seen, skin = person("Guarda", png="npc.png")
check(seen and pixel * 4096 in skin, f"a skin from a PNG {r}")
eid = r.get("entity")
n = len(c.received); api("entity.gesture", entity=eid, gesture="swing"); api("entity.animate", entity=eid, animation="animation.player.sleeping"); c.pump(0.3)
check(got(n, 0x2c) and any(b"animation.player.sleeping" in d for d in got(n, 0x9e)), "swings the arm and plays an animation")
check(api("player.save_skin", player=ME, file="top1.skin").get("ok"), "keeping a player's skin")
r2, seen, skin = person("Campeao", saved="top1.skin")
check(seen and len(skin) > 1000, "and using it later")
check("error" in person("X", png="../server.properties")[0] and "error" in person("X", png="nada.png")[0] and "error" in person("X", saved="npc.png")[0], "files that cannot be")
for e in (eid, r2.get("entity")): api("entity.remove", entity=e)
# raw packets: the plugin asked for Animate, answers with a Text it wrote itself, and refuses the packet
api("listen_packets", ids=[0x2c])
text = heard(lambda: c.send(uvarint(0x2c) + b"\x01" + uvarint(1) + struct.pack("<f", 0) + b"\x00"))
check("texto cru" in text, f"a packet asked for reaches the plugin, and one it wrote reaches the player ({text!r})")
api("listen_packets", ids=[])
check("hexadecimal" in str(api("player.packet", player=ME, id=9, data="zz")), "data that is not hexadecimal")
api("motd", text="Outro;Nome")
import socket, time
time.sleep(1.2); c.pump(0.2)
s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM); s.settimeout(2)
s.sendto(b"\x01" + struct.pack(">Q", 1) + MAGIC + struct.pack(">Q", 1), c.addr)
answer = s.recv(2000)
check(b"MCPE;OutroNome;" in answer, "the name in the server list")
api("clear_inventory", player=ME); api("player.set", player=ME, fields={"gamemode": 1, "health": 20})
c.close(); c.pump(0.3)
print("PASS" if ok else "FAILED")
sys.exit(0 if ok else 1)
