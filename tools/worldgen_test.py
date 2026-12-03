"""World generation (python tools/worldgen_test.py): /world create makes a normal (noise) world
and a flat world from a layer list; going there sends its chunks; bad layers are refused."""
import sys, os, struct
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from bedrock_client import Client, uvarint, string

ok = True
def check(cond, what):
    global ok
    print(("  ok   " if cond else "  FAIL ") + what)
    ok &= bool(cond)

def command(c, line, wait=1.0):
    n = len(c.received)
    c.send(uvarint(0x4d) + string(line) + string("player") + bytes(16) + string("") + struct.pack("<q", 0) + bytes(1) + string(""))
    c.pump(wait)
    return b"".join(d for p, d in c.received[n:] if p in (0x09, 0x4f))

c = Client("BotOp")
c.join()
c.pump(0.5)
out = command(c, "/world create gentest normal 2026", 3.0)
check("criado".encode() in out and b"2026" in out, f"a normal world is created ({out[-80:]!r})")
n = c.chunks
command(c, "/world gentest", 6.0)
chunks = c.chunks - n
check(chunks >= 20, f"going there sends the generated chunks ({chunks})")
out = command(c, "/world create flattest flat bedrock,3*stone,sand", 2.0)
check("criado".encode() in out, "a flat world with custom layers is created")
out = command(c, "/world create badflat flat bedrock,nao_existe")
check("inválidas".encode() in out, "unknown blocks in the layers are refused")
out = command(c, "/world create gentest normal")
check("criado".encode() not in out, "a world that exists is not created again")
c.close()
print("PASS" if ok else "FAILED")
sys.exit(0 if ok else 1)
