"""Players coming and going without rest (tools/run_load.sh churn [seconds]): half of them just
vanish. The memory of the server must settle, and nobody may stay behind."""
import sys, os, struct, time, random, multiprocessing as mp
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from bedrock_client import Client
from load_test import command, memory, PID, SECONDS

def visitor(n, end, count):
    while time.time() < end:
        c = Client(f"Vai{n}")
        try:
            c.join()
            for line in random.sample(["/ffa nodebuff", "/ffa gapple", "/duelo sumo", "/duelo boxe", "/lobby", "/ranking", "/perfil", "/ffa sopa"], 3):
                command(c, line)
                for i in range(random.randint(5, 25)):
                    c.move(random.uniform(-9, 9), 66.62, random.uniform(-9, 9)); c.pump(0.05)
                c.received.clear()
            if random.random() < 0.5:
                c.close(); c.pump(0.1)
            with count.get_lock(): count.value += 1
        except Exception as e:
            print("  ", type(e).__name__, e, flush=True)
        c.s.close()
        # someone who vanished is kicked when the name comes back, or after the timeout
        time.sleep(random.uniform(0, 0.5))

if __name__ == "__main__":
    count, end = mp.Value("i", 0), time.time() + SECONDS
    bots = [mp.Process(target=visitor, args=(n, end, count)) for n in range(24)]
    for b in bots: b.start()
    seen = []
    while time.time() < end:
        time.sleep(SECONDS / 10); seen.append(memory())
        print(f"  {count.value:5d} visits, {seen[-1]:.0f} MB", flush=True)
    for b in bots: b.join()
    time.sleep(16)
    c = Client("Ultimo"); c.join(); n = len(c.received); command(c, "/list"); c.pump(0.6)
    text = " ".join(d.decode("utf-8", "replace") for p, d in c.received[n:] if p == 0x09)
    alone = "Vai" not in text
    grew = seen[-1] - seen[len(seen) // 2]
    print("  after everyone left:", text[:120], f"{memory():.0f} MB")
    print("PASS" if alone and grew < 15 else f"FAILED (alone: {alone}, grew {grew:.0f} MB)")
