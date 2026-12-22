"""The Practice example plugin played by three bots (tools/run_practice.sh)."""
import sys, os, struct, json, time
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from bedrock_client import PROTOCOL, Client, uvarint, svarint, string

OLD = PROTOCOL == 2193
T0 = time.time()
ok = True
def check(cond, what):
    global ok
    print(("  ok   " if cond else "  FAIL ") + f"[{time.time() - T0:5.1f}s] " + what, flush=True)
    ok &= bool(cond)

a, b, c = Client("BotPr1"), Client("BotPr2"), Client("BotPr3")
bots = [a, b, c]
def pump(s):
    end = time.time() + s
    while time.time() < end:
        for x in bots:
            x.pump(0.01)

def command(x, line, wait=0.3):
    x.send(uvarint(0x4d) + string(line) + string("player") + bytes(16) + string("") + struct.pack("<q", 0) + bytes(1) + string(""))
    pump(wait)

def api(op, **f):
    # through /api of the test plugin: a player in combat cannot use commands, so the third bot asks
    n = len(c.received)
    command(c, "/api " + json.dumps({"op": op, **f}), 0.04)
    for _ in range(100):
        for p, d in c.received[n:]:
            i = d.find(b"api {")
            if p == 0x09 and i >= 0:
                return json.JSONDecoder().raw_decode(d[i + 4:].decode("utf-8", "replace"))[0]
        pump(0.02)
    return {"error": "no answer"}

def info(x): return api("player.get", player=x.name)
def main(x): return api("inv.get", player=x.name)["main"]
def said(x, n, text): return any(text.encode() in d for p, d in x.received[n:] if p in (0x09, 0x58))
def got(x, n, pid): return [d for p, d in x.received[n:] if p == pid]
def tp(x, X, Y, Z):
    api("player.teleport", player=x.name, x=X, y=Y, z=Z, yaw=0.0, pitch=0.0)
    x.move(X, Y + 1.62, Z); x.pos = [X, Y + 1.62, Z]
    pump(0.15)
def hold(x, slot): api("player.set", player=x.name, fields={"held_slot": slot})
def click_air(x):
    item = struct.pack("<hH", 0, 0) + uvarint(0) + bytes(1) + uvarint(0) + uvarint(0)
    data = (uvarint(1) if OLD else svarint(1)) + bytes([1]) + svarint(0) * 3 + bytes([255]) + svarint(0) + bytes(1) + item
    data += struct.pack("<fff", *x.pos) + struct.pack("<fff", 0, 0, 0) + uvarint(0) + bytes([1, 0])
    x.send(uvarint(0x1e) + svarint(0) + bytes(1) + uvarint(2) + uvarint(0) + data)
    pump(0.25)
def hit(x, eid):
    x.send(uvarint(0x1e) + svarint(0) + bytes(1) + uvarint(3) + uvarint(0) + uvarint(eid) + uvarint(1) + svarint(0)
           + bytes(0 if OLD else 1) + bytes(8) + struct.pack("<fff", *x.pos) + struct.pack("<fff", 0, 0, 0))
    pump(0.3)
def settle(x):
    """The bot stands where the server put it."""
    i = info(x)
    x.pos = [i["x"], i["y"] + 1.62, i["z"]]
    x.move(*x.pos)
    return i

print("lobby")
for x in bots: x.join()
pump(1.2)
m = main(a)
check(m[0]["id"] == "minecraft:diamond_sword" and m[8]["id"] == "minecraft:nether_star", "lobby items")
check(info(a)["gamemode"] == 2, "adventure mode in the lobby")
ea, eb = info(a)["entity"], info(b)["entity"]
hold(a, 0); n = len(a.received); click_air(a)
check(got(a, n, 0x64) and b"NoDebuff" in got(a, n, 0x64)[0], "the sword opens the FFA screen")
hp = info(b)["health"]; hit(a, eb)
check(info(b)["health"] == hp, "no fighting in the lobby")

print("ffa")
command(a, "/ffa nodebuff", 0.6); command(b, "/ffa nodebuff", 0.6)
ia, ib = settle(a), settle(b)
check(ia["world"] == ib["world"] == "practice_ffa_nodebuff", f"both in the FFA ({ia['world']}, {ib['world']})")
check(api("block.get", world=ia["world"], x=5, y=64, z=5).get("block") == "minecraft:smooth_stone", "the plugin made the floor")
inv = api("inv.get", player=a.name)
check(sum(1 for i in inv["main"] if i and i["id"] == "minecraft:splash_potion") == 34 and inv["armor"][0]["enchants"]["protection"] == 2, "the whole kit")
tp(a, 0.5, 65, 0.5); tp(b, 0.5, 65, 2.5); hold(a, 0)
hit(a, eb)
check(info(b)["health"] == 20, "protected just after coming in")
pump(3.2)
tp(b, 0.5, 65, 2.5); hit(a, eb)
check(info(b)["health"] < 20, f"then a hit hurts ({info(b)['health']})")
n = len(b.received); command(b, "/lobby")
check(said(b, n, "em combate") and info(b)["world"] == "practice_ffa_nodebuff", "no running to the lobby in combat")
n = len(b.received)
api("player.kill", player=b.name); pump(0.6)
i = settle(b)
check(said(b, n, "foi morto por") and i["health"] == 20 and i["world"] == "practice_ffa_nodebuff", "the kill goes to the last one who hit, and the dead is back at once")
pump(3.2)
tp(a, 0.5, 65, 0.5); tp(b, 0.5, 65, 2.5); hold(b, 0); hit(b, ea)
command(a, "/lobby")
check(info(a)["world"] == "practice_ffa_nodebuff", "still in combat")
pump(10.2)
command(a, "/lobby", 0.5); command(b, "/lobby", 0.5)
check(info(a)["world"] == "world" and info(b)["world"] == "world", "after ten seconds they may leave")
command(b, "/ffa boxe")
check(info(b)["world"] == "world", "a mode without FFA stays shut")

print("soup")
command(a, "/ffa sopa", 0.6); settle(a)
api("player.set", player=a.name, fields={"health": 8}); hold(a, 1); click_air(a)
check(info(a)["health"] == 15 and main(a)[1]["id"] == "minecraft:bowl", f"a stew heals at once ({info(a)['health']}, {main(a)[1]})")
command(a, "/lobby", 0.5)

print("duel by queue: sumo")
command(a, "/duelo sumo")
check(main(a)[1]["id"] == "minecraft:red_dye", "waiting in the queue")
command(b, "/duelo sumo", 0.6)
ia, ib = settle(a), settle(b)
check(ia["world"] == ib["world"] == "practice_duel_sumo" and ia["immobile"], "face to face, held still")
hit(a, eb)
pump(5.0)
check(not info(a)["immobile"], "released after the countdown")
tp(a, 0.5, 65, 0.5); tp(b, 0.5, 65, 2.5)
n = len(b.received); hit(a, eb)
check(info(b)["health"] == 20 and got(b, n, 0x28), "a hit pushes and takes no health")
n = len(a.received)
tp(b, 0.5, 40, 20.5); pump(1.0)
check(said(a, n, "VIT") and said(b, 0, "DERROTA"), "who falls loses")
pump(3.6)
check(info(a)["world"] == "world" and info(b)["world"] == "world" and info(b)["gamemode"] == 2, "both back in the lobby")

print("duel by challenge: boxe, two at once")
command(a, f"/desafiar {b.name} boxe")
command(c, f"/desafiar {c.name} boxe")
command(b, "/aceitar", 0.6)
ia, ib = settle(a), settle(b)
check(ia["world"] == ib["world"] == "practice_duel_boxe", "accepted")
pump(5.2)
tp(a, 0.5, 65, 0.5); tp(b, 0.5, 65, 2.5); hold(a, 0)
for _ in range(3):
    hit(a, eb); pump(0.3); tp(b, 0.5, 65, 2.5)
check(info(b)["health"] == 20, "boxing takes no health")
pump(1.1)
check(any(b"Golpes: \xc2\xa7a3" in d for p, d in a.received if p == 0x6c), "three hits on the sidebar")
n = len(a.received)
b.close() if hasattr(b, "close") else None
bots.remove(b)
api("player.kick", player=b.name, reason="saiu"); pump(0.8)
check(said(a, n, "VIT"), "leaving a duel loses it")
pump(3.6)
check(info(a)["world"] == "world", "back in the lobby")

print("numbers")
n = len(a.received); command(a, "/perfil", 0.4)
f = b"".join(got(a, n, 0x64))
check(b"Duelos vencidos: \xc2\xa7a2" in f and b"ELO de Sumo: \xc2\xa7b1016" in f, "profile with wins and ELO")
n = len(a.received); command(a, "/ranking", 0.4)
check(b"BotPr1" in b"".join(got(a, n, 0x64)), "ranking")
print("PASS" if ok else "FAILED")
sys.exit(0 if ok else 1)
