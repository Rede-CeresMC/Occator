"""Fair players and cheaters, on a survival server with anticheat=alert (tools/run_anticheat.sh).

Every bot has the physics of the game and plays 20 inputs a second in its own thread, with lag. The
fair ones (running, fighting) must never be flagged; each cheater must be, for the right reason.
Then the server is told to correct (/ac on).
"""
import sys, os, struct, time, math, random, threading, re, json
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from bedrock_client import PROTOCOL, Client, uvarint, svarint, string, read_uvarint

LOG = os.environ["CERES_LOG"]
SECONDS = float(os.environ.get("CERES_SECONDS", "22"))
OLD = PROTOCOL == 2193
EYES = 1.62
ok = True
def check(cond, what):
    global ok
    print(("  ok   " if cond else "  FAIL ") + what, flush=True)
    ok &= bool(cond)

class Bot(Client):
    answers_latency = False

    def __init__(self, name, lag=0):
        super().__init__(name)
        self.lag, self.inbox = lag, []
        self.feet, self.v, self.ground = [0.0] * 3, [0.0] * 3, True
        self.eid, self.floor, self.seen = None, 0.0, {}
        self.ticks, self.yaw, self.speed = 0, 0.0, 0.1
        self.hurt = self.back = 0
        self.take_kb = True

    def _handle(self, pid, d):
        if pid == 0x0b and self.eid is None:
            v, _ = read_uvarint(d, 0)
            self.eid = (v >> 1) ^ -(v & 1)
        if pid in (0x73, 0x28, 0x13, 0x12):
            self.inbox.append((self.ticks + self.lag, pid, d))
        super()._handle(pid, d)
        if len(self.received) > 4000:
            del self.received[100:3000]

    def arrive(self):
        while self.inbox and self.inbox[0][0] <= self.ticks:
            _, pid, d = self.inbox.pop(0)
            if pid == 0x73:
                self.send(uvarint(0x73) + struct.pack("<Q", struct.unpack("<Q", d[:8])[0] * 1_000_000) + b"\x00")
                continue
            eid, p = read_uvarint(d, 0)
            x, y, z = struct.unpack("<fff", d[p:p + 12])
            if pid == 0x28 and eid == self.eid:
                self.hurt += 1
                if self.take_kb:
                    self.v, self.ground = [x, y, z], False
            elif pid == 0x13 and eid == self.eid:
                self.back += 1
                self.feet, self.v, self.ground = [x, y - EYES, z], [0.0] * 3, False
            elif pid == 0x12:
                x, y, z = struct.unpack("<fff", d[p + 1:p + 13])  # after the flags
                self.seen[eid] = [x, y - EYES, z]
            elif pid == 0x13:
                self.seen[eid] = [x, y - EYES, z]

    def tell(self, pitch=0.0):
        x, y, z = self.feet
        self.move(x, y + EYES, z, pitch, self.yaw)

    def physics(self, forward=False, jump=False):
        """One client tick: sprinting the way it looks, maybe jumping."""
        a = math.radians(self.yaw)
        fx, fz = -math.sin(a), math.cos(a)
        grip = 0.546 if self.ground else 0.91
        if jump and self.ground:
            self.v[1] = 0.42
            if forward: self.v[0] += fx * 0.2; self.v[2] += fz * 0.2
        if forward:
            s = self.speed * 1.3 if self.ground else 0.026
            self.v[0] += fx * s; self.v[2] += fz * s
        for i in range(3): self.feet[i] += self.v[i]
        self.ground = self.feet[1] <= self.floor
        if self.ground: self.feet[1], self.v[1] = self.floor, 0.0
        self.v[1] = (self.v[1] - 0.08) * 0.98
        self.v[0] *= grip; self.v[2] *= grip

    def hit(self, eid):
        pk = uvarint(0x1e) + svarint(0) + bytes(1) + uvarint(3) + uvarint(0) + uvarint(eid) + svarint(1) + svarint(0)
        self.send(pk + bytes(0 if OLD else 1) + bytes(8) + struct.pack("<fff", *self.pos) + bytes(12))

    def run(self, seconds, act, rate=20.0):
        end = nxt = time.perf_counter()
        end += seconds
        while nxt < end:
            for body in self._recv(0.001):
                if body[0] == 0xfe:
                    for pk in self._decode(body):
                        pid, p = read_uvarint(pk, 0)
                        self._handle(pid & 0x3ff, pk[p:])
            self._resend_stale()
            if time.perf_counter() < nxt: continue
            nxt += 1.0 / rate
            self.ticks += 1
            self.arrive()
            act(self)
            self.tell()

    def distance(self, feet):
        eye = [self.feet[0], self.feet[1] + EYES, self.feet[2]]
        lo = [feet[0] - 0.3, feet[1], feet[2] - 0.3]; hi = [feet[0] + 0.3, feet[1] + 1.8, feet[2] + 0.3]
        return math.sqrt(sum(max(lo[i] - eye[i], eye[i] - hi[i], 0) ** 2 for i in range(3)))

    def look_at(self, feet):
        self.yaw = math.degrees(math.atan2(-(feet[0] - self.feet[0]), feet[2] - self.feet[2]))

def stand(b): b.physics()

def runner(b):
    if b.ticks % 9 == 0: b.yaw += random.uniform(-70, 70); b.go = random.random() < 0.9; b.hop = random.random() < 0.6
    far = [b.home[0] - b.feet[0], b.home[2] - b.feet[2]]
    if math.hypot(*far) > 14: b.look_at(b.home)
    b.physics(getattr(b, "go", True), getattr(b, "hop", True))

def fighter(b):
    """Chases what it sees and hits at a fair distance, a little beyond what a person would."""
    foe = b.seen.get(b.foe.eid)
    if not foe: return stand(b)
    b.look_at(foe)
    d = b.distance(foe)
    b.physics(d > 1.5, d > 2.0 and b.ticks % 4 == 0)
    if b.distance(foe) <= 2.95 and b.ticks % 2 == 0: b.hit(b.foe.eid)

def hopper(b):
    """Jumps along rows of blocks with gaps: the client falls first and moves sideways after, so it
    often leaves the edge in the same tick it lands on it, and jumps from there."""
    z = b.feet[2] - b.home[2]
    if abs(z) > 14: b.yaw = 180.0 if z > 0 else 0.0
    row = any(math.floor(b.feet[2] + e) % 3 == 0 for e in (-0.3, 0.3))
    b.floor = G + 1 if row and b.feet[1] >= G + 1 else G
    b.physics(random.random() < 0.95, random.random() < 0.8)
    b.left = getattr(b, "left", 0) + (b.ground and b.feet[1] == G + 1 and all(math.floor(b.feet[2] + e) % 3 for e in (-0.3, 0.3)))

def homely(b):
    """Walks back to its place when it was pushed away."""
    dx, dz = b.home[0] - b.feet[0], b.home[2] - b.feet[2]
    if math.hypot(dx, dz) > 0.5: b.look_at(b.home)
    b.physics(math.hypot(dx, dz) > 0.5)

def still_hitter(b):
    stand(b)
    b.look_at(b.foe.feet)
    if b.ticks % 12 == 0: b.hit(b.foe.eid)

def flyer(b):
    b.feet[1] = b.floor + 3 + math.sin(b.ticks / 10) * 0.5
    b.feet[0] += 0.2 * (1 if b.ticks % 80 < 40 else -1)

def riser(b):
    """Goes up from wherever it was put."""
    b.feet[1] += 0.3
    b.top = max(getattr(b, "top", 0), b.feet[1])

def speeder(b): b.feet[0] += 0.5 * (1 if b.ticks % 60 < 30 else -1)

def blind(b):
    stand(b)
    b.look_at(b.foe.feet)
    b.yaw += 180
    if b.ticks % 6 == 0: b.hit(b.foe.eid)

fair = [Bot("Corredor", 2), Bot("Corredor2", 7), Bot("LutaA", 3), Bot("LutaB", 6), Bot("LutaC", 1), Bot("LutaD", 0), Bot("Beirada", 1)]
flying, speeding, timing = Bot("Voador", 1), Bot("Rapido", 1), Bot("Relogio", 1)
heavy, puncher = Bot("SemKb", 2), Bot("Batedor", 1)
far, blindman, dummy = Bot("Longe", 2), Bot("Costas", 2), Bot("Alvo", 1)
heavy.take_kb = False
puncher.foe, far.foe, blindman.foe = heavy, dummy, dummy
for a, b in ((2, 3), (4, 5)): fair[a].foe, fair[b].foe = fair[b], fair[a]
bots = fair + [flying, speeding, timing, heavy, puncher, far, blindman, dummy]
threads = [threading.Thread(target=b.join) for b in bots]
for t in threads: t.start()
for t in threads: t.join()
check(all(b.spawned for b in bots), f"{len(bots)} bots in")

admin = Bot("BotAdmin"); admin.join()
def command(line, wait=0.3):
    admin.send(uvarint(0x4d) + string(line) + string("player") + bytes(16) + string("") + struct.pack("<q", 0) + bytes(1) + string(""))
    admin.pump(wait)
def api(op, **f):
    n = len(admin.received)
    command("/api " + json.dumps({"op": op, **f}), 0.04)
    for _ in range(100):
        for p, d in admin.received[n:]:
            i = d.find(b"api {")
            if p == 0x09 and i >= 0:
                return json.JSONDecoder().raw_decode(d[i + 4:].decode("utf-8", "replace"))[0]
        admin.pump(0.02)
    return {"error": "no answer"}

G = 4.0  # floor of the flat world
places = {fair[0]: (0, 0), fair[1]: (0, 40), fair[2]: (40, 0), fair[3]: (43, 0), fair[4]: (40, 40), fair[5]: (42, 40),
          fair[6]: (70, 0), flying: (-25, 0), speeding: (-30, 25), timing: (-25, 50), heavy: (0, -30), puncher: (0, -32.5),
          far: (25, -35.7), dummy: (25, -30), blindman: (25, -28)}
for b, (x, z) in places.items():
    b.floor = G
    b.home = [x + 0.5, G, z + 0.5]
    api("player.teleport", player=b.name, x=b.home[0], y=G, z=b.home[2])
for b in bots:
    api("player.set", player=b.name, fields={"max_health": 1000, "health": 1000})
    b.back = 0

for z in range(-30, 31, 3):
    api("block.fill", world="world", **{"from": {"x": 68, "y": 4, "z": z}, "to": {"x": 73, "y": 4, "z": z}}, block="minecraft:glass")

def play(jobs, seconds):
    errors = []
    def one(b, act, rate):
        try: b.run(seconds, act, rate)
        except Exception as e: errors.append(f"{b.name}: {e!r}")
    threads = [threading.Thread(target=one, args=j) for j in jobs]
    for t in threads: t.start()
    while any(t.is_alive() for t in threads): admin.pump(0.2)
    check(not errors, f"bots ran {errors or ''}")

def flags(since=0):
    out = {}
    for name, what in re.findall(r"\[AntiCheat\] (\w+): (\w+)", open(LOG, encoding="utf-8", errors="replace").read()[since:]):
        out.setdefault(name, set()).add(what)
    return out

def far_hitter(b):
    b.feet = list(b.home)
    b.look_at(b.foe.feet)
    if b.ticks % 10 == 0: b.hit(b.foe.eid)

# two seconds standing, so that the teleports are over
play([(b, stand, 20.0) for b in bots], 2.0)
for b in bots: b.back = b.hurt = 0
start = len(open(LOG, encoding="utf-8", errors="replace").read())
def by_name(b):
    return {flying: flyer, speeding: speeder, puncher: still_hitter, far: far_hitter, blindman: blind, heavy: stand, dummy: homely,
            timing: runner, fair[0]: runner, fair[1]: runner, fair[6]: hopper}.get(b, fighter)
play([(b, by_name(b), 26.0 if b is timing else 20.0) for b in bots], SECONDS)
n = len(admin.received); command("/tps", 0.6)
print("  info ", [d[4:].decode("utf-8", "replace") for p, d in admin.received[n:] if p == 0x09][-1:])
f = flags(start)
print("  info  flagged:", {k: sorted(v) for k, v in f.items()}, flush=True)
for b in fair + [puncher, dummy]:
    check(b.name not in f, f"{b.name} plays fair and is not flagged ({b.hurt} pushes)")
check(fair[6].left >= 2, f"{fair[6].name} left the edge as it landed {fair[6].left} times")
check(min(b.hurt for b in fair[2:6]) >= 5, "the fair fighters really hit each other")
for b, what in ((flying, "fly"), (speeding, "speed"), (timing, "timer"), (heavy, "velocity"), (far, "reach"), (blindman, "aura")):
    check(what in f.get(b.name, ()), f"{b.name} is flagged for {what}")
check(all(b.back == 0 for b in bots), f"alert mode moves nobody {[(b.name, b.back) for b in bots if b.back]}")
n = sum(p == 0x09 and b"[AntiCheat]" in d for p, d in admin.received)
check(n > 0, f"staff was told in the chat ({n} messages)")

# ---- correcting
command("/ac on")
play([(b, homely if b in (dummy, far) else stand, 20.0) for b in bots], 2.0)
for b in bots: b.back = b.hurt = 0
flying.feet = [flying.feet[0], G, flying.feet[2]]
play([(b, riser if b is flying else by_name(b), 20.0) for b in (flying, speeding, far, dummy, fair[0], fair[2], fair[3])], 8.0)
check(flying.back >= 2, f"the flyer is sent back ({flying.back} times)")
check(speeding.back >= 2, f"the speeder is sent back ({speeding.back} times)")
check(flying.top < G + 6, f"and never gets high ({flying.top - G:.1f} blocks)")
check(dummy.hurt == 0, "hits from too far do not count")
check(all(b.back == 0 for b in (fair[0], fair[2], fair[3])), f"fair players are left alone {[(b.name, b.back) for b in fair if b.back]}")
n = len(admin.received)
command("/ac Voador", 0.6)
said = [d for p, d in admin.received[n:] if p == 0x09]
check(any(b"fly x" in d for d in said), "/ac shows the score")
command("/ac off")
size = len(open(LOG, encoding="utf-8", errors="replace").read())
flying.back = 0
play([(flying, flyer, 20.0)], 3.0)
check(flying.back == 0 and not flags(size), "/ac off: nothing is watched")
print("PASS" if ok else "FAILED")
sys.exit(0 if ok else 1)
