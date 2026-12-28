"""NetherNet signalling over HTTPS: the same port answers HTTP and HTTPS, and whoever sends rubbish or
holds connections open does not get in the way.
(python tools/nethernet_tls_test.py, on a server with nethernet-tls-cert set)"""
import sys, os, json, socket, ssl, time, http.client

port = int(os.environ.get("CERES_PORT", "19132"))
ok = True
def check(cond, what):
    global ok
    print(("  ok   " if cond else "  FAIL ") + what)
    ok &= bool(cond)

trust = ssl.create_default_context()
trust.check_hostname = False
trust.verify_mode = ssl.CERT_NONE

def ask(kind, method, path, body=None, headers={}):
    conn = http.client.HTTPSConnection("127.0.0.1", port, timeout=10, context=trust) if kind == "https" else http.client.HTTPConnection("127.0.0.1", port, timeout=10)
    conn.request(method, path, body=body, headers=headers)
    r = conn.getresponse()
    data = r.read(); conn.close()
    return r.status, data

for kind in ("http", "https"):
    status, data = ask(kind, "GET", "/v1/join")
    check(status == 200 and json.loads(data)["transportLayer"] == 2, f"the server list entry over {kind}")
    check(ask(kind, "POST", "/v1/join/1", b"")[0] == 400, f"an empty offer over {kind} is refused")
    check(ask(kind, "GET", "/etc/passwd")[0] == 404, f"any other path over {kind}: not found")

for version in (ssl.TLSVersion.TLSv1_2, ssl.TLSVersion.TLSv1_3):
    context = ssl.create_default_context(); context.check_hostname = False; context.verify_mode = ssl.CERT_NONE
    context.minimum_version = context.maximum_version = version
    with context.wrap_socket(socket.create_connection(("127.0.0.1", port), 5)) as s:
        check(s.version() in ("TLSv1.2", "TLSv1.3"), f"{s.version()} is spoken")

# a body that waits for "100 Continue" (what some HTTP libraries do with long ones)
s = socket.create_connection(("127.0.0.1", port), 5)
s.sendall(b"POST /v1/join/1 HTTP/1.1\r\nHost: x\r\nContent-Length: 3\r\nExpect: 100-continue\r\n\r\n")
check(s.recv(100).startswith(b"HTTP/1.1 100"), "the server asks for a body that waits for it")
s.sendall(b"abc"); check(b"503" in s.recv(1000), "and then answers"); s.close()

s = socket.create_connection(("127.0.0.1", port), 5)
# with its true length: a longer one would, rightly, be waited for
s.sendall(b"\x16\x03\x01\x01\x90" + os.urandom(400)); s.settimeout(5)
try: end = s.recv(1000)
except ConnectionError: end = b""
check(len(end) < 100, "rubbish that looks like TLS is dropped"); s.close()

idle = [socket.create_connection(("127.0.0.1", port), 5) for _ in range(200)]
time.sleep(0.5)
closed = 0
for c in idle:
    c.setblocking(False)
    try: closed += c.recv(1) == b""
    except BlockingIOError: pass
    except ConnectionError: closed += 1
check(closed >= 160, f"one address cannot hold hundreds of connections open ({closed} of 200 dropped)")
for c in idle: c.close()
time.sleep(0.5)
check(ask("https", "GET", "/v1/join")[0] == 200, "and the server answers as before")

print("PASS" if ok else "FAILED")
sys.exit(0 if ok else 1)
