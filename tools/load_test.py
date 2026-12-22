"""How much a crowd costs: bots fight in the Practice FFA (tools/run_load.sh [bots] [seconds]).
Prints the CPU of the server, its memory and the answer of /tps."""
import sys, os, struct, time, math, random, multiprocessing as mp
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from bedrock_client import Client, uvarint, svarint, string

BOTS, SECONDS, PID = int(sys.argv[1]), int(sys.argv[2]), int(sys.argv[3])
PER_PROCESS = 5

def command(c, line):
    c.send(uvarint(0x4d) + string(line) + string("player") + bytes(16) + string("") + struct.pack("<q", 0) + bytes(1) + string(""))

def group(first, count, ready, go, end):
    bots = [Client(f"Carga{first + i}") for i in range(count)]
    for c in bots:
        c.join(); command(c, "/ffa nodebuff"); c.pump(0.2)
        c.received.clear()
    ready.release()
    while not go.is_set():
        for c in bots:
            c.pump(0.01); c.received.clear()
    start = time.time(); next_tick = start
    ticks = 0
    while time.time() < start + end:
        for n, c in enumerate(bots):
            # walking in circles, swinging the arm: 20 inputs and up to 6 clicks a second
            a = ticks / 20 + first + n
            c.move(8 * math.cos(a) + n, 66.62, 8 * math.sin(a), yaw=math.degrees(a) % 360)
            if ticks % 3 == 0:
                c.send(uvarint(0x2c) + b"\x01" + uvarint(1) + struct.pack("<f", 0) + b"\x00")
            c.pump(0.001)
            c.received.clear()
        ticks += 1
        next_tick += 0.05
        time.sleep(max(0, next_tick - time.time()))

def cpu(): f = open(f"/proc/{PID}/stat").read().rsplit(")", 1)[1].split(); return (int(f[11]) + int(f[12])) / os.sysconf("SC_CLK_TCK")
def memory(): return int(next(l for l in open(f"/proc/{PID}/status") if l.startswith("VmRSS")).split()[1]) / 1024

if __name__ == "__main__":
    print(f"empty: {memory():.0f} MB")
    ready, go = mp.Semaphore(0), mp.Event()
    groups = [mp.Process(target=group, args=(i, min(PER_PROCESS, BOTS - i), ready, go, SECONDS + 4)) for i in range(0, BOTS, PER_PROCESS)]
    for g in groups: g.start()
    for _ in groups: ready.acquire()
    go.set(); time.sleep(2)
    t, used = time.time(), cpu()
    time.sleep(SECONDS)
    share = (cpu() - used) / (time.time() - t) * 100
    drops = sum(int(l.split()[-1]) for l in open('/proc/net/udp').readlines()[1:] if l.split()[1].endswith(f":{int(os.environ['CERES_PORT']):04X}"))
    print(f"{BOTS} bots ({drops} packets lost at the door): {share:.0f}% of one core, {memory():.0f} MB")
    for g in groups: g.join()
