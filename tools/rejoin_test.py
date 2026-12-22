"""Coming back after the game crashed (python tools/rejoin_test.py): the old connection gives its
place once it is quiet, with nothing lost; whoever is playing is not pushed out."""
import sys, os, struct, threading, time
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from bedrock_client import Client, uvarint, string

ok = True
def check(cond, what):
    global ok
    print(("  ok   " if cond else "  FAIL ") + what, flush=True)
    ok &= bool(cond)
def command(c, line, wait=0.4):
    n = len(c.received)
    c.send(uvarint(0x4d) + string(line) + string("player") + bytes(16) + string("") + struct.pack("<q", 0) + bytes(1) + string(""))
    c.pump(wait)
    return "\n".join(d.decode("utf-8", "replace") for p, d in c.received[n:] if p == 0x09)
def enters(name):
    c = Client(name)
    try:
        c.join(); return c
    except Exception:
        c.s.close(); return None

a = Client("BotApi"); a.join()
command(a, "/clear"); command(a, "/give @s diamond 7")
found, spot = [], list(a.pos)
other = threading.Thread(target=lambda: found.append(enters("botapi"))); other.start()
while other.is_alive():
    a.move(*spot); a.pump(0.05)
check(found == [None], "the name of someone playing is refused")
a.pump(0.3)
check("BotApi" in command(a, "/list"), "and they stay")
a.s.close()  # the game crashed: no goodbye
time.sleep(3.5)
t = time.time(); a = enters("BotApi")
check(a is not None, f"back right after a crash ({time.time() - t:.1f} s)")
if a:
    a.pump(0.4)
    text = command(a, '/api {"op": "inv.count", "player": "BotApi", "id": "diamond"}')
    check('"count":7' in text.replace(" ", ""), f"with what they had ({text[-60:]!r})")
    text = command(a, "/list")
    check(text.count("BotApi") == 1, "and only once in the list")
    # the game restarts and gets the same port: the old connection must not stay as a ghost
    port = a.s.getsockname()[1]; a.s.close(); time.sleep(0.2)
    a = Client("BotApi"); a.s.bind(("0.0.0.0", port)); t = time.time(); a.join(); a.pump(0.4)
    text = command(a, "/list")
    check(text.count("BotApi") == 1, f"back on the same port ({time.time() - t:.1f} s), once in the list")
    # someone pretending to be that address (here: without the cookie) changes nothing
    a.pump(3.2)
    a.s.sendto(b"\x07" + bytes.fromhex("00ffff00fefefefefdfdfdfd12345678") + b"\x04\x80\xff\xff\xfe\x00\x09" + struct.pack(">HQ", 1400, 1 << 63), a.addr)
    a.pump(0.3)
    check("BotApi" in command(a, "/list"), "a handshake without the cookie does not end a connection")
    command(a, "/clear"); a.close(); a.pump(0.2)
print("PASS" if ok else "FAILED")
sys.exit(0 if ok else 1)
