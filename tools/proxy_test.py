import json, os, struct, sys, time
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from bedrock_client import Client, uvarint, string
TRUSTED = bool(sys.argv[1]); ok = True; bots = []
def check(c, what):
    global ok
    print(("  ok   " if c else "  FAIL ") + what, flush=True); ok &= bool(c)
def enter(name, **extras):
    c = Client(name); c.device = extras
    try: c.join(6)
    except Exception: return None
    bots.append(c); return c
def pump(s):
    end = time.time() + s
    while time.time() < end:
        for c in bots: c.pump(.01)
def command(c, line, wait=.3):
    c.send(uvarint(0x4d) + string(line) + string("player") + bytes(16) + string("") + struct.pack("<q", 0) + bytes(1) + string("")); pump(wait)
def api(op, **f):
    a = bots[0]; n = len(a.received); command(a, "/api " + json.dumps({"op": op, **f}), .05)
    for _ in range(100):
        for p, d in a.received[n:]:
            i = d.find(b"api {")
            if p == 9 and i >= 0: return json.JSONDecoder().raw_decode(d[i + 4:].decode("utf-8", "replace"))[0]
        pump(.02)
    return {}
def address(name):
    line = [l for l in open(sys.argv[2], errors="replace") if f"{name} is logging in from " in l]
    return line[-1].rsplit("from ", 1)[1] if line else ""
def script(c, channel, value): c.send(uvarint(0xb1) + string(channel) + string(value)); pump(.2)
chief = enter("Chefe", Waterdog_XUID="2535400000000001", Waterdog_IP="203.0.113.5"); check(chief, "a login with the word of the proxy" if TRUSTED else "a login with xbox-auth off")
ana = enter("Ana", Waterdog_XUID="2535400000000002", Waterdog_IP="203.0.113.9"); me = api("player.get", player="Ana")
print("    ", me.get("xuid"), address("Ana"), me.get("ping"))
script(ana, "ceres:online", '{"x":1}'); script(ana, "ceres:beta", "1"); script(ana, "ceres:ping", "87"); now = api("player.get", player="Ana")
online, beta = api("proxy_value", key="ceres:online").get("value"), api("player_proxy_value", player="Ana", key="ceres:beta").get("value")
if TRUSTED:
    check(me["xuid"] == "2535400000000002" and address("Ana").startswith("203.0.113.9"), "XUID and address of the player, not of the proxy")
    check(now["ping"] == 87 and online == '{"x":1}' and beta == "1", "ping and messages of the proxy")
    check(enter("Beto") is None, "without the word of the proxy the account is checked, and refused")
    check(enter("Caio", Waterdog_XUID="abc", Waterdog_IP="203.0.113.7") is None, "nor does a bad XUID do")
    check(enter("Duda", Waterdog_XUID="2535400000000004", Waterdog_IP="203.0.113.77") is None, "a ban by address keeps that address out")
    check(enter("Edu", Waterdog_XUID="2535400000000005", Waterdog_IP="203.0.113.10"), "and nobody else")
else:
    check(me["xuid"] != "2535400000000002" and "203.0.113" not in address("Ana"), "nobody else gives themselves an XUID or an address")
    check(online is None and beta is None and now["ping"] != 87, "nor speaks for the proxy")
print("PASS" if ok else "FAIL"); sys.exit(0 if ok else 1)
