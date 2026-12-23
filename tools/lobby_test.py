"""The main lobby: characters, jump pad, rankings and coming back from a match (tools/run_lobby.sh)."""
import json, math, os, struct, sys, time
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from bedrock_client import Client, uvarint, svarint, string
C = json.load(open(sys.argv[1] + "/plugin_data/Lobby/config.json"))
ok = True
def check(c, what):
    global ok
    print(("  ok   " if c else "  FAIL ") + what, flush=True); ok &= bool(c)
a, b = Client("BotLb1"), Client("BotLb2"); bots = [a, b]
def pump(s):
    end = time.time() + s
    while time.time() < end:
        for c in bots: c.pump(0.01)
def command(c, line, wait=0.3):
    c.send(uvarint(0x4d) + string(line) + string("player") + bytes(16) + string("") + struct.pack("<q", 0) + bytes(1) + string("")); pump(wait)
def api(op, **f):
    n = len(a.received); command(a, "/api " + json.dumps({"op": op, **f}), 0.04)
    for _ in range(100):
        for p, d in a.received[n:]:
            i = d.find(b"api {")
            if p == 0x09 and i >= 0: return json.JSONDecoder().raw_decode(d[i + 4:].decode("utf-8", "replace"))[0]
        pump(0.02)
    return {"error": "no answer"}
info = lambda c: api("player.get", player=c.name)
def seen(c, n, text): return any(text.encode() in d for p, d in c.received[n:])
t = time.time()
a.join(); b.join(); pump(4)
print(f"  joined and loaded in {time.time() - t - 4:.1f}s")
i = info(a); s = C["spawn"]
check(i["world"] == C["world"] and abs(i["x"] - s[0]) < 1 and abs(i["z"] - s[2]) < 1 and abs(i["y"] - s[1]) < 1, f"born in the right place ({i['x']}, {i['y']}, {i['z']})")
check(abs(abs(i["yaw"]) - 180) < 1, f"looking at the characters (yaw {i['yaw']})")
for t_ in C["npcs"] + C["tops"]:
    what = t_["type"] if t_.get("plate") else t_["title"]           # a plate has the name in the model
    check(seen(a, 0, what), "seen: " + what)
for n_ in C["npcs"]:                                                # its size and how many are playing
    if n_.get("plate"):
        d = next((d for p, d in a.received if p == 0x0d and n_["type"].encode() in d), b"")
        count = 0 if n_["mode"] == "BedWars" else -1
        check(uvarint(43) + b"\x02\x02" + svarint(count) in d and struct.pack("<f", n_["scale"]) in d, f"plate of {n_['type']}: {count}")
check(seen(a, 0, "seja o primeiro"), "empty ranking"); check(seen(a, 0, "Em breve"), "mode still to come")
for l in C["board"]["lines"]:
    l = l.split("{")[0]
    if len(l) > 3: check(seen(a, 0, l), "side board: " + l)
inv = api("inv.get", player=a.name); check(inv["main"][4] and inv["main"][4]["id"] == "minecraft:compass", "compass in the hand bar")
# jump pad
p = C["pads"][0]; n = len(a.received); x, y, z = .5, p["from"][1], p["to"][2] + .5
for zz in (s[2] - 1, s[2] - 2, z):
    a.move(x, y + 1.62, zz, yaw=180.0); pump(0.12)
mo = [d for q, d in a.received[n:] if q == 0x28]
v = struct.unpack("<fff", mo[-1][-13:-1]) if mo and len(mo[-1]) > 13 else None
check(mo, f"the pad throws ({len(mo)}, {mo[-1].hex() if mo else ''})")
check(any(struct.pack("<f", p["up"]) in d and struct.pack("<f", -p["forward"]) in d for d in mo), "forward and up as asked")
# characters
def eid(title):
    for l in api("entity.list", world=C["world"]).get("entities", []):
        if title in str(l): return l
api("player.teleport", player=a.name, x=-5.5, y=67, z=-3, yaw=180.0, pitch=0.0); a.move(-5.5, 68.62, -3, yaw=180.0); pump(0.3)
n = len(a.received); command(a, "/bw jogar", 0.5); check(any(q == 0x2e for q, _ in a.received[n:]), "the BedWars menu opens")
# a match: a death counts in both rankings
command(a, "/bw jogar solo Cubes", 1.5); command(b, "/bw jogar solo Cubes", 1.0)
check(info(a)["world"] == "Cubes", "in the match"); check(seen(a, 0, "§fFila: §eSOLO"), "side board of the queue"); command(a, "/bwadmin iniciar", 1.0); pump(4)
check(seen(a, 0, "§6VOCÊ") and seen(a, 0, "em: §f"), "side board of the match")
n = len(a.received)
for _ in range(12):                                        # the newborn are safe for some seconds
    api("player.damage", player=b.name, amount=100, attacker=a.name); pump(1)
    if seen(a, n, "foi morto por"): break
check(seen(a, n, "foi morto por"), "a kill")
command(b, "/bw sair", 0.6); command(a, "/bw sair", 0.6)
i = info(a); check(i["world"] == C["world"] and i["gamemode"] == 2, "back to the lobby")
inv = api("inv.get", player=a.name); check(inv["main"][4] and inv["main"][4]["id"] == "minecraft:compass", "with the compass")
n = len(a.received); pump(31)
check(seen(a, n, "BotLb2 §8- §e1"), "the death is in the ranking"); check(seen(a, n, "BotLb1 §8- §e1"), "and the kill too")
api("player.teleport", player=a.name, x=80, y=1, z=170); a.move(80, 2.6, 170); pump(.2)
for k in range(1, 6): a.move(80, 2.6 - k, 170); pump(.1)
pump(.5)
i = info(a); check(abs(i["x"] - s[0]) < 2 and i["y"] > 60, f"falling off the island brings back ({i['x']}, {i['y']})")
with open(f"/proc/{os.environ['SERVER_PID']}/status") as f: print("  memory:", next(l for l in f if l.startswith("VmRSS")).split()[1], "KB")
print("PASS" if ok else "FAILED"); sys.exit(0 if ok else 1)
