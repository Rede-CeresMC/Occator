"""BedWars in teams: choosing the team, friendly fire, forge, chat, spectators (tools/run_bedwars.sh teams)."""
import sys, os, struct, json, time
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from bedrock_client import Client, block_id, uvarint, svarint, string, read_uvarint
A = json.load(open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "bedwars_arena.json")))["arenas"][1]
W = A["world"]
T0, ok = time.time(), True
def check(cond, what):
    global ok
    print(("  ok   " if cond else "  FAIL ") + f"[{time.time() - T0:5.1f}s] " + what, flush=True)
    ok &= bool(cond)
bots = [Client(f"BotBw{i}") for i in range(1, 5)]
a, b, c, d = bots
def pump(s):
    end = time.time() + s
    while time.time() < end:
        for x in bots: x.pump(0.005)
def command(x, line, wait=0.3):
    x.send(uvarint(0x4d) + string(line) + string("player") + bytes(16) + string("") + struct.pack("<q", 0) + bytes(1) + string(""))
    pump(wait)
def api(op, **f):
    n = len(a.received)
    command(a, "/api " + json.dumps({"op": op, **f}), 0.04)
    for _ in range(100):
        for p, q in a.received[n:]:
            i = q.find(b"api {")
            if p == 0x09 and i >= 0: return json.JSONDecoder().raw_decode(q[i + 4:].decode("utf-8", "replace"))[0]
        pump(0.02)
    return {"error": "no answer"}
def info(x):
    i = api("player.get", player=x.name)
    x.off = tuple(api("world.get", world=i.get("world")).get("origin", (0, 0)))
    return i
def real(x): return (x.pos[0] + x.off[0], x.pos[1], x.pos[2] + x.off[1])
def said(x, n, text): return any(text.encode() in q for p, q in x.received[n:] if p in (0x09, 0x58))
def tp(x, *at):
    api("player.teleport", player=x.name, x=at[0], y=at[1], z=at[2])
    x.move(at[0], at[1] + 1.62, at[2]); pump(0.1)
def hit(x, y):
    eid = info(y)["entity"]
    x.send(uvarint(0x1e) + svarint(0) + bytes(1) + uvarint(3) + uvarint(0) + uvarint(eid) + svarint(1) + svarint(0)
           + bytes(1) + bytes(8) + struct.pack("<fff", *real(x)) + bytes(12))
    pump(0.3)
def answer(x, n, data):
    """Answers the last form received."""
    form = [q for p, q in x.received[n:] if p == 0x64][-1]
    i, _ = read_uvarint(form, 0)
    x.send(uvarint(0x65) + uvarint(i) + b"\x01" + string(json.dumps(data)) + b"\x00"); pump(0.4)

for x in bots: x.join()
pump(0.6)
api("world.create", world=W, generator="void")
for at in (0, 60):
    api("block.fill", world=W, **{"from": {"x": at - 8, "y": 63, "z": -8}, "to": {"x": at + 8, "y": 63, "z": 8}}, block="stone")
for at in (4, 5, 55, 56): api("block.set", world=W, x=at, y=64, z=0, block="bed")
api("world.unload", world=W)
for x in bots: command(x, "/bw jogar dupla", 0.4)
check(all(info(x)["world"] == W for x in bots), "four players in one match")
tags = [info(x)["nametag"][:2] for x in bots]
check(sorted(tags) == ["§9", "§9", "§c", "§c"], f"two teams of two ({tags})")
red = [x for x, t in zip(bots, tags) if t == "§c"]; blue = [x for x, t in zip(bots, tags) if t == "§9"]
n = len(red[1].received)
api("player.set", player=red[1].name, fields={"held_slot": 0})
item = struct.pack("<hH", 0, 0) + uvarint(0) + bytes(1) + uvarint(0) + uvarint(0)
def click_air(x):
    q = svarint(1) + bytes([1]) + svarint(0) * 3 + bytes([255]) + svarint(0) + bytes(1) + item
    q += struct.pack("<fff", *real(x)) + bytes(12) + uvarint(0) + bytes([1, 0])
    x.send(uvarint(0x1e) + svarint(0) + bytes(1) + uvarint(2) + uvarint(0) + q); pump(0.3)
click_air(red[1])
check(any(p == 0x64 for p, _ in red[1].received[n:]), "the wool opens the list of teams")
answer(red[1], n, 1)
check(said(red[1], n, "cheio"), "a full team takes nobody else")
command(blue[1], "/bw sair")
n = len(red[1].received)
click_air(red[1]); answer(red[1], n, 1)
check(info(red[1])["nametag"].startswith("§9"), f"changed team ({info(red[1])['nametag']})")
command(blue[1], "/bw jogar dupla", 0.5)
red, blue = [red[0], blue[1]], [blue[0], red[1]]
check(info(red[1])["nametag"].startswith("§c"), "who comes back fills the hole")
command(a, "/bwadmin iniciar", 4.6)
check(all(info(x)["gamemode"] == 0 for x in bots), "started")
for x in red: tp(x, -4.5, 64, 0.5)
before = [api("inv.count", player=x.name, id="iron_ingot")["count"] for x in red]
pump(3)
after = [api("inv.count", player=x.name, id="iron_ingot")["count"] for x in red]
check(all(q - p >= 2 for p, q in zip(before, after)), f"each one on the forge gets iron ({before} -> {after})")
pump(1.5)
hp = info(red[1])["health"]; hit(red[0], red[1])
check(info(red[1])["health"] == hp, "teammates do not hurt each other")
n = [len(x.received) for x in bots]
red[0].send_text("so o time"); pump(0.3)
at = {id(x): m for x, m in zip(bots, n)}
check(said(red[1], at[id(red[1])], "so o time") and not said(blue[0], at[id(blue[0])], "so o time"), "chat of the team")
red[0].send_text("!para todos"); pump(0.3)
check(said(blue[0], at[id(blue[0])], "para todos"), "and of everyone with !")
command(a, "/bwadmin tempo 1151", 2.2)
victim = next(x for x in blue if x is not a)
api("player.kill", player=victim.name); pump(0.4)
p = info(victim)
check(p["gamemode"] == 0 and p["ghost"] and p["may_fly"] and p["invisible"], "the eliminated watches, flying and unseen")
inv = api("inv.get", player=victim.name)["main"]
print("  ", [(i, x["id"], x.get("tag")) for i, x in enumerate(inv) if x])
check([inv[i] and inv[i]["tag"]["bw"] for i in (0, 4, 8)] == ["watch", "again", "quit"], "with the items of who watches")
mate = next(x for x in red if x is not a)
n = len(mate.received)
hit(victim, mate)
check(info(mate)["health"] >= 20 - 0.1, "and cannot hurt")
n = len(victim.received)
api("player.set", player=victim.name, fields={"held_slot": 0}); click_air(victim); answer(victim, n, 0)
check(abs(info(victim)["x"]) < 70, "watching someone")
n = len(a.received)
other = next(x for x in blue if x is not victim)
command(other, "/bw sair", 0.6)
check(said(a, n, "FIM DE JOGO") or other is a, "with nobody left the other team wins")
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
check({("levelup", 4 << 28), "launch", "blast"} <= heard(a, other), "and the winners hear fireworks")
print("PASS" if ok else "FAILED")
sys.exit(0 if ok else 1)
