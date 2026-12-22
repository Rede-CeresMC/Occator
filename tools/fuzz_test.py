"""Broken packets must never take the server down (tools/run_fuzz.sh [seconds] [seed]).

Takes the packets other tests sent (CERES_RECORD), spoils them (cut, bytes changed, huge numbers, NaN) and
sends them from bots without permissions. The server may refuse or kick; it must keep answering."""
import sys, os, random, socket, struct, threading, time
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import bedrock_client
from bedrock_client import Client, uvarint, read_uvarint, string

corpus_file = bedrock_client.RECORD
bedrock_client.RECORD = None
SECONDS = float(os.environ.get("FUZZ_SECONDS", 60))
SEED = int(os.environ.get("FUZZ_SEED", time.time()))
BOTS = 6
by_id = {}
for line in open(corpus_file):
    pk = bytes.fromhex(line)
    pid = read_uvarint(pk, 0)[0] & 0x3ff
    if pid != 0x9c and len(pk) < 60000:  # 0x9c only writes to the log what the game complains about
        by_id.setdefault(pid, set()).add(pk)
by_id = {k: sorted(v) for k, v in by_id.items()}
print(f"  {sum(map(len, by_id.values()))} packets of {len(by_id)} kinds, seed {SEED}")

FLOATS = [struct.pack("<f", v) for v in (float("nan"), float("inf"), float("-inf"), 3e38, -3e38, 2147483648.0, -30000000.0, 1e-40)]
INTS = [uvarint(v) for v in (0, 1, 2, 0x7f, 0x80, 0xffff, 0x7fffffff, 0x80000000, 0xfffffffe, 0xffffffff, 2**63, 2**64 - 1)]
BYTES = [0, 1, 2, 0x7f, 0x80, 0xfe, 0xff]

def spoil(r, pk):
    start = read_uvarint(pk, 0)[1]
    head, b = pk[:start], bytearray(pk[start:])
    if r.random() < 0.05:  # a broken format: refused when read
        at = r.randrange(len(b) + 1)
        b[at:] = r.choice((b"", bytes(r.randrange(256) for _ in range(r.randrange(1, 40)))))
        return head + bytes(b)
    # the same format with other values: gets as far as the game's rules
    for _ in range(r.choice((1, 1, 1, 2, 3))):
        at = r.randrange(len(b) + 1)
        kind = r.randrange(5)
        if kind == 0 and at + 4 <= len(b): b[at:at + 4] = r.choice(FLOATS)
        elif at == len(b): continue
        elif kind == 1 and b[at] < 0x80: b[at:at + 1] = r.choice(INTS)
        elif kind == 2: b[at] = r.randrange(128)
        elif kind == 3: b[at] ^= 1 << r.randrange(7)
        elif kind == 4: b[at] = max(0, min(127, b[at] + r.choice((-2, -1, 1, 2))))
    return head + bytes(b)

def invent(r):
    """A packet of any kind, made of plausible pieces."""
    pieces = [lambda: r.choice(FLOATS), lambda: struct.pack("<f", r.uniform(-300, 300)), lambda: r.choice(INTS), lambda: uvarint(r.randrange(40)),
              lambda: bytes([r.choice(BYTES)]), lambda: string(r.choice(("", "a", "minecraft:stone", "§k" * 40, "\0", "../../x", "%s%n"))), lambda: bytes(r.randrange(1, 9))]
    return uvarint(r.randrange(1, 0x160)) + b"".join(r.choice(pieces)() for _ in range(r.randrange(14)))

state = {"sent": 0, "sessions": 0, "kicked": 0, "down": None}
last = []  # what was sent just before a crash
lock = threading.Lock()
end = time.time() + SECONDS

def alive():
    for _ in range(4):
        probe = Client("Probe")
        try:
            probe.ping(); return True
        except OSError:
            pass
        finally:
            probe.s.close()
    return False

def run(n):
    r = random.Random(f"{SEED}-{n}")
    while time.time() < end and not state["down"]:
        c = Client(f"Fuzz{n}")
        try:
            c.join(6)
        except Exception:
            c.s.close()
            if not alive():
                state["down"] = state["down"] or time.time()
            continue
        with lock: state["sessions"] += 1
        born = time.time()
        while time.time() < min(end, born + 15) and not state["down"]:
            pks = []
            for _ in range(r.randrange(1, 4)):
                if r.random() < 0.05:
                    pk = invent(r)
                    if read_uvarint(pk, 0)[0] != 0x9c: pks.append(pk)
                    continue
                pk = r.choice(by_id[r.choice(list(by_id))])
                pks.append(spoil(r, pk) if r.random() < 0.8 else pk)
            with lock:
                state["sent"] += len(pks)
                last.extend((time.time(), n, pk) for pk in pks)
                del last[:-60]
            if not pks: continue
            before = len(c.received)
            try:
                c.send(*pks)
                c.pump(0.02)
            except Exception:
                break
            if any(p == 0x05 for p, _ in c.received[before:]):
                with lock: state["kicked"] += 1
                break
        try: c.close()
        except OSError: pass
        c.s.close()

def raw():
    """Spoiled datagrams, below the game."""
    r = random.Random(f"{SEED}-raw")
    s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    addr = ("127.0.0.1", int(os.environ.get("CERES_PORT", 19132)))
    firsts = [1, 5, 7, 0x80, 0x84, 0x8c, 0xa0, 0xc0, 0xfe]
    while time.time() < end and not state["down"]:
        body = bytes([r.choice(firsts)]) + (bedrock_client.MAGIC if r.random() < 0.5 else b"") + bytes(r.randrange(256) for _ in range(r.randrange(60)))
        s.sendto(body, addr)
        time.sleep(0.005)

def helper():
    """Gives the bots things to use, and changes their mode."""
    r = random.Random(f"{SEED}-op")
    things = ["bow", "arrow 64", "diamond_sword", "bed", "writable_book", "potion", "shulker_box", "chest 8", "bread 9", "elytra", "ender_pearl 9", "oak_sign 8", "bundle", "shield"]
    op = Client("BotOp"); op.join()
    while time.time() < end and not state["down"]:
        who = f"Fuzz{r.randrange(BOTS)}"
        line = r.choice((f"/give {who} {r.choice(things)}", f"/gamemode {r.choice(('survival', 'creative', 'adventure', 'spectator'))} {who}", f"/tp {who} 0 -58 0"))
        op.send(uvarint(0x4d) + string(line) + string("player") + bytes(16) + string("") + struct.pack("<q", 0) + bytes(1) + string(""))
        op.pump(0.15)
        op.received.clear()
    op.close()

threads = [threading.Thread(target=run, args=(n,), daemon=True) for n in range(BOTS)] + [threading.Thread(target=raw, daemon=True), threading.Thread(target=helper, daemon=True)]
for t in threads: t.start()
for t in threads: t.join(SECONDS + 30)
time.sleep(0.5)
fine = alive()
if fine:
    c = Client("Depois")
    try: c.join(10); c.close()
    except Exception as e: fine = False; print("  a new player cannot join:", e)
print(f"  {state['sent']} packets in {state['sessions']} sessions, {state['kicked']} kicks")
print(("  ok   " if fine else "  FAIL ") + "the server keeps answering")
if not fine:
    for t, n, pk in last[-25:]:
        print(f"  {t:.3f} bot {n} 0x{read_uvarint(pk, 0)[0] & 0x3ff:02x} {pk[:160].hex()}")
print("PASS" if fine else "FAILED")
sys.exit(0 if fine else 1)
