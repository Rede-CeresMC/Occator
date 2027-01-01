"""What other players see someone doing (tools/run_tests.sh animations_test.py): the arm swing, using
an item, critical and magic hits, effect bubbles, invisibility, poses and emotes."""
import sys, os, struct, json
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from bedrock_client import Client, uvarint, svarint, read_uvarint, string
import bedrock_client

ok = True
def check(cond, what):
    global ok
    print(("  ok   " if cond else "  FAIL ") + what)
    ok &= bool(cond)

a, b = Client("BotApi"), Client("BotFoe")
def pump(s, step=0.02):
    for _ in range(max(1, int(s / step / 2))):
        a.pump(step); b.pump(step)

def api(op, **f):
    n = len(a.received)
    a.send(uvarint(0x4d) + string("/api " + json.dumps({"op": op, **f})) + string("player") + bytes(16) + string("") + struct.pack("<q", 0) + bytes(1) + string(""))
    for _ in range(100):
        pump(0.04)
        for p, d in a.received[n:]:
            i = d.find(b"api {")
            if p == 0x09 and i >= 0:
                return json.JSONDecoder().raw_decode(d[i + 4:].decode("utf-8", "replace"))[0]
    return {"error": "no answer"}

def info(c): return api("player.get", player=c.name)
def got(c, n, pid): return [d for p, d in c.received[n:] if p == pid]

def metadata(d, i):
    out = {}
    count, i = read_uvarint(d, i)
    for _ in range(count):
        key, i = read_uvarint(d, i); kind, i = read_uvarint(d, i)
        assert d[i] == kind, "metadata type"
        i += 1
        if kind == 0: v = d[i]; i += 1
        elif kind == 1: v = struct.unpack("<h", d[i:i + 2])[0]; i += 2
        elif kind in (2, 7): v, i = read_uvarint(d, i); v = (v >> 1) ^ -(v & 1)
        elif kind == 3: v = struct.unpack("<f", d[i:i + 4])[0]; i += 4
        elif kind == 4: n, i = read_uvarint(d, i); v = d[i:i + n].decode(); i += n
        elif kind == 6:
            v = []
            for _ in range(3): x, i = read_uvarint(d, i); v.append((x >> 1) ^ -(x & 1))
        else: raise ValueError(kind)
        out[key] = v
    assert d[i:] == bytes(3), f"what follows the metadata: {d[i:]}"
    return out

def states(c, n, eid):
    """Every state of the entity after what was sent to `c` since n: a packet carries only what changed."""
    out = []; known = {81: 1, 92: 0, 131: 0}
    for at, (p, d) in enumerate(c.received):
        if p != 0x27: continue
        e, i = read_uvarint(d, 0)
        if e == eid:
            known = {**known, **metadata(d, i)}
            if at >= n: out.append(known)
    return out

def flag(m, bit): return bool((m[0] if bit < 64 else m[92]) >> (bit % 64) & 1)
def went(c, n, eid, bit):
    """The flag's values in order, without repeats."""
    out = []
    for m in states(c, n, eid):
        if not out or out[-1] != flag(m, bit): out.append(flag(m, bit))
    return out

def swings(c, n, eid): return sum(1 for d in got(c, n, 0x1b) if d == uvarint(eid) + bytes([4, 0, 0]))
def hits(c, n, eid):
    """(critical, magic) particles on the entity."""
    seen = [struct.unpack("<f", d[len(uvarint(eid)) + 1:][:4])[0] and d[0] for d in got(c, n, 0x2c) if d[1:].startswith(uvarint(eid))]
    return seen.count(4), seen.count(5)

ITEM = struct.pack("<hH", 0, 0) + uvarint(0) + bytes(1) + uvarint(0) + uvarint(0)
CLICK_AIR = svarint(1)
def use(c):
    c.send(uvarint(0x1e) + svarint(0) + bytes(1) + uvarint(2) + uvarint(0) + CLICK_AIR + bytes([1]) + svarint(0) * 3 + bytes([255])
           + svarint(0) + bytes(1) + ITEM + struct.pack("<fff", *c.pos) + bytes(12) + uvarint(0) + bytes([1, 0]))
def release(c): c.send(uvarint(0x1e) + svarint(0) + bytes(1) + uvarint(4) + uvarint(0))
def touch(c, eid):
    c.send(uvarint(0x1e) + svarint(0) + bytes(1) + uvarint(3) + uvarint(0) + uvarint(eid) + svarint(1) + svarint(0)
           + bytes(1) + bytes(8) + struct.pack("<fff", *c.pos) + bytes(12))
def hold(item, **more):
    slots = [{"part": "main", "slot": 0, "item": item}, {"part": "main", "slot": 1, "item": more.get("ammo")}]
    api("inv.set", player=a.name, slots=slots)
    api("player.set", player=a.name, fields={"held_slot": 0})

a.join(); b.join(); pump(0.5)
W = info(a)["world"]
X, Y, Z = 560, 80, 560
def stand(c, x, y, z, yaw=0.0):
    api("player.teleport", player=c.name, x=x, y=y, z=z, yaw=yaw, pitch=0.0)
    c.move(x, y + 1.62, z, yaw=yaw); c.pos = [x, y + 1.62, z]; pump(0.1)
stand(a, X + 0.5, Y + 1, Z + 0.5); pump(1.0)
print("  ", api("block.fill", world=W, **{"from": {"x": X - 4, "y": Y, "z": Z - 4}, "to": {"x": X + 4, "y": Y, "z": Z + 4}}, block="stone"))
stand(a, X + 0.5, Y + 1, Z + 0.5); stand(b, X + 0.5, Y + 1, Z + 2.5)
def command(line):
    a.send(uvarint(0x4d) + string(line) + string("player") + bytes(16) + string("") + struct.pack("<q", 0) + bytes(1) + string("")); pump(0.2)
for c in (a, b): command(f"/gamemode survival {c.name}")
A, B = info(a)["entity"], info(b)["entity"]

print("arm")
n = len(b.received)
a.send(uvarint(0x2c) + b"\x01" + uvarint(A) + struct.pack("<f", 0) + b"\x00\x00"); pump(0.3)
check(swings(b, n, A) == 1, f"a swing in the air ({swings(b, n, A)})")
n = len(b.received)
touch(a, B); pump(0.3)
check(swings(b, n, A) == 1 and any(d == uvarint(B) + bytes([2, 0, 0]) for d in got(b, n, 0x1b)), "a hit swings the arm and the one hit flinches")
check(hits(b, n, B) == (0, 0), "without particles")
n = len(b.received)
touch(a, B); pump(0.2)
check(swings(b, n, A) == 1, "a hit that does not count (too soon) swings it too")

print("using an item")
def used(item, seconds, what, ammo=None, let_go=True, expected=[True, False]):
    hold(item, ammo=ammo); pump(0.2)
    n, m = len(b.received), len(a.received)
    use(a); pump(seconds)
    if let_go: release(a)
    pump(0.4)
    seen = went(b, n, A, 4)
    check(seen == expected, f"{what} ({seen})")
    check(True not in went(a, m, A, 4), "    and the player's own game is left alone")
    return n
arrows = {"id": "arrow", "count": 8}
used({"id": "bow"}, 0.6, "drawing a bow", arrows)
used({"id": "bow"}, 0.4, "a bow without arrows is not drawn", expected=[])
used({"id": "crossbow"}, 1.6, "loading a crossbow", arrows)
used({"id": "crossbow"}, 0.4, "a crossbow without arrows is not", expected=[])
used({"id": "trident"}, 0.6, "aiming a trident")
n = used({"id": "golden_apple", "count": 3}, 2.0, "eating, until it is eaten", let_go=False)
bites = [d for d in got(b, n, 0x1b) if d.startswith(uvarint(A) + bytes([57]))]
check(len(bites) >= 5, f"with crumbs ({len(bites)})")
api("player.set", player=a.name, fields={"hunger": 20})
hold({"id": "bow"}, ammo=arrows)
n = len(b.received)
use(a); pump(0.3)
a.send(uvarint(0x1f) + uvarint(A) + bytes(8) + bytes([3, 3, 0])); pump(0.3)
check(went(b, n, A, 4) == [True, False], f"another slot lowers the bow ({went(b, n, A, 4)})")

print("effects")
api("player.clear_effects", player=a.name)
pump(0.2)
n = len(b.received)
api("player.effect", player=a.name, effect="strength", level=1, seconds=60)
api("player.effect", player=a.name, effect="speed", level=1, seconds=60); pump(0.2)
check(states(b, n, A) and states(b, n, A)[-1][131] == (1 << 1) << 7 | 5 << 1, f"bubbles of speed and strength ({[m[131] for m in states(b, n, A)]})")
n = len(b.received)
api("player.clear_effects", player=a.name); pump(0.2)
check(states(b, n, A) and states(b, n, A)[-1][131] == 0, "gone with them")
n = len(b.received)
api("player.effect", player=a.name, effect="invisibility", level=1, seconds=60, particles=False); pump(0.2)
m = (states(b, n, A) or [{0: 0, 81: 1, 131: 1}])[-1]
check(flag(m, 5) and not flag(m, 14) and m[81] == 0 and m[131] == 0, "invisible: no body, no name and, when asked, no bubbles")
n = len(b.received)
api("player.effect", player=a.name, effect="invisibility", remove=True); pump(0.2)
m = (states(b, n, A) or [{0: 1 << 5, 81: 0}])[-1]
check(not flag(m, 5) and flag(m, 14) and m[81] == 1, "and seen again")

print("hits")
for c in (a, b): api("player.set", player=c.name, fields={"health": 20})
hold({"id": "iron_sword", "enchants": {"sharpness": 1}})
n = len(b.received)
touch(a, B); pump(0.6)
check(hits(b, n, B) == (0, 1), f"an enchanted sword sparks {hits(b, n, B)}")
hold({"id": "iron_sword"})
def fall():
    """In the middle of a jump, on the way down."""
    x, _, z = a.pos
    for dy in (0.4, 0.75, 1.0, 1.15, 1.2, 1.1, 0.85, 0.6):
        a.move(x, Y + 2.62 + dy, z); a.pos = [x, Y + 2.62 + dy, z]; a.pump(0.05); b.pump(0.001)
fall()
n = len(b.received)
touch(a, B); pump(0.3)
check(hits(b, n, B) == (1, 0), f"a critical hit shows its stars {hits(b, n, B)}")
a.move(a.pos[0], Y + 2.62, a.pos[2]); pump(0.5)

print("poses")
def flags(c, *f):
    """Input flags through the client of the tests."""
    c.send(input_with(c, f)); pump(0.2)
src = open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "gameplay_test.py")).read()
start = src.index("def auth_input_with_flags"); ns = {**vars(bedrock_client)}
exec(src[start:src.index("\n\n", start)], ns)
input_with = lambda c, f: ns["auth_input_with_flags"](c, list(f))
for name, on, off, bit in [("sneaking", 27, 28, 1), ("sprinting", 25, 26, 3), ("swimming", 29, 30, 57), ("gliding", 32, 33, 32), ("crawling", 40, 41, 114)]:
    n = len(b.received)
    flags(a, on); flags(a, off)
    check(went(b, n, A, bit) == [True, False], f"{name} ({went(b, n, A, bit)})")
n = len(b.received)
a.send(uvarint(0x8a) + uvarint(A) + string("4c8ae710-df2e-47cd-814d-cc7bf21a3d67") + uvarint(40) + string("") + string("") + bytes(1)); pump(0.3)
check(len(got(b, n, 0x8a)) == 1, "an emote")
n = len(b.received)
a.move(a.pos[0] + 0.2, a.pos[1], a.pos[2], pitch=20.0, yaw=45.0); pump(0.2)
moved = [d[len(uvarint(A)):] for d in got(b, n, 0x12) if d.startswith(uvarint(A))]
check(any(d[13:16] == bytes([14, 32, 32]) for d in moved), "walking and looking around")
def last_state(since):
    return [metadata(d, len(uvarint(A))) for d in got(b, since, 0x27) if d.startswith(uvarint(A))][-1]
n = len(b.received); flags(a, 27)
check(set(last_state(n)) == {0, 54} and list(last_state(n)) == [0, 54], "crouching sends only the flags and the height, in that order")
flags(a, 28); n = len(b.received); flags(a, 25)
check(set(last_state(n)) == {0}, "running sends only the flags")
flags(a, 26); n = len(b.received)
for up, held in ((0.42, False), (0.75, False), (0.0, True)):
    a.pos[1] += up; a.send(input_with(a, [50] if held else [8])); pump(0.1); a.pos[1] -= up
grounds = [d[len(uvarint(A))] & 1 for d in got(b, n, 0x12) if d.startswith(uvarint(A))]
check(grounds == [0, 0, 1], f"in the air while jumping, on the ground after ({grounds})")

print("entities of a plugin")
api("player.teleport", player=b.name, x=a.pos[0] + 1, y=a.pos[1] - 1.62, z=a.pos[2], yaw=0, pitch=0); pump(0.4)
n = len(b.received)
cat = api("entity.spawn", world="world", x=a.pos[0] + 2, y=a.pos[1] - 1.62, z=a.pos[2], look="entity", type="minecraft:cat", name="Cat", name_near=True, pose={"sitting": True}).get("entity")
pump(0.3); born = [d for d in got(b, n, 0x0d) if b"minecraft:cat" in d]
check(len(born) == 1 and b"Cat" in born[0], "a cat with a name")
n = len(b.received); api("entity.pose", entity=cat, sleeping=True, baby=True); pump(0.3)
state = [metadata(d, len(uvarint(cat))) for d in got(b, n, 0x27) if d.startswith(uvarint(cat))]
check(state and not state[-1][0] >> 24 & 1 and state[-1][0] >> 11 & 1 and state[-1][92] >> (76 - 64) & 1, "gets up from sitting and sleeps, still small")
n = len(b.received); api("entity.pose", entity=cat, sleeping=True, baby=True); pump(0.2)
check(not [d for d in got(b, n, 0x27) if d.startswith(uvarint(cat))], "the same pose again costs nothing")
n = len(b.received); api("entity.animate", entity=cat, animation="animation.cat.sit", loop=True); pump(0.2)
check(any(b"animation.cat.sit" in d for d in got(b, n, 0x9e)), "an animation that repeats")
api("player.show", player=b.name, entities=[cat], visible=False); pump(0.1)
n = len(b.received); api("player.animate", player=a.name, animation="animation.player.wave", loop=True); pump(0.2)
check(any(b"animation.player.wave" in d and uvarint(A) in d for d in got(b, n, 0x9e)) and any(b"animation.player.wave" in d for d in a.received[-60:] and [d for p, d in a.received if p == 0x9e]), "one on a player, who sees it too")
n = len(b.received); m = len(a.received); api("player.set", player=a.name, fields={"mark_variant": 7}); pump(0.2)
check(info(a)["mark_variant"] == 7 and any(d.startswith(uvarint(A)) and b"\x2b\x02\x02\x0e" in d for d in got(b, n, 0x27)) and any(b"\x2b\x02\x02\x0e" in d for d in got(a, m, 0x27)), "a number for the packs, to the others and to the player")
n = len(b.received)
rocket = api("world.firework", world="world", x=a.pos[0], y=a.pos[1] + 2, z=a.pos[2], life=6, stars=[{"shape": "large_ball", "colors": ["red"], "fade": ["yellow"]}])
hp = info(a)["health"]; pump(0.8)
check("entity" in rocket and any(b"fireworks_rocket" in d for d in got(b, n, 0x0d)) and any(b"large.blast" in d for d in got(b, n, 0x7b)), f"a rocket with the sound of a large burst ({rocket})")
check(info(a)["health"] == hp, "that hurts no one")
n = len(b.received); api("player.teleport", player=a.name, x=a.pos[0], y=a.pos[1] - 1.62, z=a.pos[2], yaw=180, pitch=0); pump(0.3)
turned = [d[len(uvarint(A)):] for d in got(b, n, 0x12) if d.startswith(uvarint(A))]
check(any(d[14:16] == bytes([128, 128]) for d in turned), "a teleport turns the player for the others")

print("death")
n = len(b.received)
api("player.damage", player=a.name, amount=100); pump(0.4)
check(any(d == uvarint(A) + bytes([3, 0, 0]) for d in got(b, n, 0x1b)), "falls over when killed")
a.close(); b.close()
print("PASS" if ok else "FAILED")
sys.exit(0 if ok else 1)
