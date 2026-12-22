"""Many matches at once, round after round (tools/run_bedwars.sh many|full [rounds]): every solo map full of
bots that walk, build, hit, fall and leave. Nobody may be left behind, the maps must close and the
memory must settle."""
import sys, os, struct, time, random, json, threading
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from bedrock_client import Client, read_uvarint, uvarint, svarint, string, place_block

ROUNDS = int(sys.argv[2]) if len(sys.argv) > 2 else 4
PID = int(os.environ["SERVER_PID"])
FULL = os.environ.get("BW_FULL") == "1"  # every map, in its biggest mode, instead of the solo ones
SIZE = {"solo": 1, "dupla": 2, "squad": 4}
seats = lambda a: len(a["teams"]) * SIZE[a["mode"]]
arenas = {}
for a in json.load(open("plugin_data/BedWars/arenas.json"))["arenas"]:
    known = next((k for k, v in arenas.items() if v["world"] == a["world"]), None)
    if a["mode"] == "solo" and not FULL or FULL and (known is None or seats(a) > seats(arenas[known])):
        if known: del arenas[known]
        arenas[a["name"]] = a
maps = sorted(arenas)
SEATS = [m for m in maps for _ in range(seats(arenas[m]))]
FIRST = [SEATS.index(m) for m in maps]
ok = True
def check(cond, what):
    global ok
    print(("  ok   " if cond else "  FAIL ") + what, flush=True); ok &= bool(cond)
def memory():
    return next(int(l.split()[1]) / 1024 for l in open(f"/proc/{PID}/status") if l.startswith("VmRSS"))
def cpu():
    f = open(f"/proc/{PID}/stat").read().rsplit(")", 1)[1].split(); return (int(f[11]) + int(f[12])) / os.sysconf("SC_CLK_TCK")
def command(c, line):
    c.send(uvarint(0x4d) + string(line) + string("player") + bytes(16) + string("") + struct.pack("<q", 0) + bytes(1) + string(""))
api_bot = Client("BotBw1"); api_bot.join()
def api(op, **f):
    api_bot.received.clear(); command(api_bot, "/api " + json.dumps({"op": op, **f}))
    for _ in range(80):
        for p, d in api_bot.received:
            i = d.find(b"api {")
            if p == 0x09 and i >= 0: return json.JSONDecoder().raw_decode(d[i + 4:].decode("utf-8", "replace"))[0]
        api_bot.pump(0.05)
    return {"error": "no answer"}

go, stop, playing = threading.Event(), threading.Event(), threading.Event()
over, errors = threading.Event(), []
def bot(n):
    name, arena = f"Jog{n:03}", arenas[SEATS[n]]
    r = random.Random(n)
    c = Client(name); c.join()
    def runtime(): return next(read_uvarint(d, read_uvarint(d, 0)[1])[0] for p, d in c.received if p == 0x0b)
    me = runtime(); done = -1
    while not over.is_set():
        c.pump(0.1); c.received.clear()
        if not go.is_set() or done == round_now[0]: continue
        done = round_now[0]
        command(c, f"/bw jogar {arena['mode']} {arena['name']}")
        while not playing.is_set() and not over.is_set(): c.pump(0.1); c.received.clear()
        while playing.is_set():
            here = None
            for p, d in c.received:
                if p == 0x13:
                    eid, at = read_uvarint(d, 0)
                    if eid == me: here = struct.unpack("<fff", d[at:at + 12])
            c.received.clear()
            if here: c.pos = list(here)
            x, y, z = c.pos
            try:
                c.move(x + r.uniform(-.25, .25), y, z + r.uniform(-.25, .25), 0, r.uniform(0, 360))
                if r.random() < 0.05: place_block(c, (int(x // 1), int(y - 1.62) - 1, int(z // 1) + 1), 1, 0)
                if r.random() < 0.0005:  # the game crashed: back in the match, or to the lobby
                    c.s.close(); time.sleep(3.6); c = Client(name); c.join(); me = runtime()
            except Exception as e: errors.append(f"{name}: {type(e).__name__} {e}"); c = Client(name); c.join(); me = runtime()
            c.pump(0.08)
    c.close()
round_now = [0]
threads = [threading.Thread(target=bot, args=(n,), daemon=True) for n in range(len(SEATS))]
for t in threads: t.start(); time.sleep(0.03)
api_bot.pump(5)
base = memory(); print(f"  {len(threads)} bots, {base:.0f} MB")
mem = []
for k in range(ROUNDS):
    round_now[0] = k; go.set(); api_bot.pump(5); go.clear()
    worlds = {w["name"] if isinstance(w, dict) else w for w in api("world.list")["worlds"]}
    open_maps = sum(arenas[m]["world"] in worlds for m in maps)
    waiting = [len(api("world.get", world=arenas[m]["world"]).get("players", [])) for m in maps]
    check(open_maps == len(maps) and sum(waiting) == len(threads), f"round {k + 1}: everyone in {open_maps} maps {waiting}")
    playing.set(); api_bot.pump(24)
    modes = [api("player.get", player=f"Jog{FIRST[i]:03}").get("gamemode") for i in range(len(maps))]
    t0, c0 = time.time(), cpu(); api_bot.pump(8); load = (cpu() - c0) / (time.time() - t0)
    peak = memory()
    check(modes.count(0) >= len(maps) - 2, f"they are playing (modes {modes}), {load * 100:.0f}% of a core, {peak:.0f} MB")
    # the last event of the match, in all of them
    for i in range(len(maps)):
        api("player.command", player=f"Jog{FIRST[i]:03}", line="bwadmin tempo 100000")
    api_bot.pump(3); playing.clear(); api_bot.pump(16)
    left = [arenas[m]["world"] for m in maps if not api("world.get", world=arenas[m]["world"]).get("error")]
    lobby = len(api("world.get", world="world").get("players", []))
    mem.append(memory())
    check(not left and lobby >= len(threads), f"all back in the lobby ({lobby}), maps closed {left}, {mem[-1]:.0f} MB")
over.set()
for t in threads: t.join(5)
for e in errors[:5]: print("  ", e)
check(not errors, "no bot was lost")
check(mem[-1] - mem[min(1, len(mem) - 1)] < 15, f"memory settles ({', '.join(f'{m:.0f}' for m in mem)} MB)")
api_bot.close()
print("PASS" if ok else "FAILED")
sys.exit(0 if ok else 1)
