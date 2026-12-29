"""What plugins do besides the game: commands with parameters, talking to each other, clock, chance,
ping, web requests and MySQL (python tools/links_test.py). The database part needs a MariaDB
folder (CERES_MARIADB, or ../MariaDB): it starts one of its own, empty, and stops it at the end."""
import sys, os, struct, json, time, threading, subprocess, tempfile, shutil, http.server
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from bedrock_client import Client, uvarint, string

ok = True
def check(cond, what):
    global ok
    print(("  ok   " if cond else "  FAIL ") + what, flush=True)
    ok &= bool(cond)

PORT = int(os.environ.get("CERES_PORT", "19132"))
ME = "BotApi"
c = Client(ME); c.join(); c.pump(0.5)
def say(who, line, until=None, wait=0.3):
    """Runs a command and returns the chat that came after it."""
    n = len(who.received)
    who.send(uvarint(0x4d) + string(line) + string("player") + bytes(16) + string("") + struct.pack("<q", 0) + bytes(1) + string(""))
    heard = lambda: "\n".join(d.decode("utf-8", "replace") for p, d in who.received[n:] if p == 0x09)
    if until: who.pump(12.0, lambda: until in heard())
    else: who.pump(wait)
    return heard()
def api(op, **f):
    t = say(c, "/api " + json.dumps({"op": op, **f}), "api {")
    i = t.find("api {")
    return json.JSONDecoder().raw_decode(t[i + 4:])[0] if i >= 0 else {"error": "no answer"}

print("commands")
api("player.teleport", player=ME, x=320.5, y=90, z=320.5); c.pump(0.3)
at = api("player.get", player=ME)
check("clan criar|Os Bons|3" in say(c, '/clan criar "Os Bons" 3'), "a name between quotes and a number")
check("clan criar|Bons" in say(c, "/c criar Bons"), "the other name of the command")
check("não é um número inteiro" in say(c, "/clan criar Bons muitos"), "a word is not a number")
check("clan convidar|BotApi" in say(c, "/clan convidar botapi"), "a player, with the exact name")
check("não está online" in say(c, "/clan convidar Ninguem"), "someone who is not here")
check(f"clan base|{at['x']:g}|" in (t := say(c, "/clan base ~ ~1 5 olha isto")) and "|5|olha isto" in t, "a position, absolute")
check("Uso: /clan criar <nome> [cor]" in say(c, "/clan voar"), "how to use it")
check("worlds " in (t := say(c, "/worlds")) and "tick" not in t.lower(), "a plugin takes the place of a command")
check("say oi" not in say(c, "/say oi"), "but only when it asks")
check("console clan criar|Bons" in say(c, '/api {"op":"console_command","line":"clan criar Bons"}'), "from the console")
b = Client("BotComum"); b.join(); b.pump(0.5)
lists = [d for p, d in b.received if p == 0x4c]
check("permissão" in say(b, "/cofre") and "cofre abre" in say(c, "/cofre abre"), "only who has the permission")
check(lists and b"clan" in lists[-1] and b"convidar" in lists[-1] and b"cofre" not in lists[-1], "and the others do not even see it")
check("clan criar|Dela" in say(c, '/api {"op":"player.command","player":"BotApi","line":"clan criar Dela"}'), "a plugin runs one as the player")

print("plugins")
check('"soma": Number(5)' in (t := say(c, "/amigo inicio")) and "Amigo" in t, f"one asks the other, already when it starts")
check('Err("não sei")' in say(c, "/amigo errado"), "the other refuses")
check("Err(" in say(c, "/amigo ninguem"), "the other does not exist")
check('amigo ouviu Teste festa {"x":1}' in say(c, '/api {"op":"plugin.emit","name":"festa","data":{"x":1}}'), "news for all")
names = [p["name"] for p in api("plugin.list").get("plugins", [])]
check(names.index("Teste") < names.index("Amigo") and "Orfao" not in names, f"the order, and who needs what is missing stays out {names}")
t = say(c, "/amigo sorte").split("amigo ")[-1]
check(t.startswith("true ") and abs(int(t.split()[1][:13]) / 1000 - time.time()) < 5, "chance and clock")
# a game sends the number back times a million. The first answers are to numbers that waited while
# nobody was looking, and the ping is an average: it comes down as fresh ones are answered
ping, stop = None, time.time() + 30
while time.time() < stop and (ping is None or ping >= 500):
    for _ in range(20):
        n = len(b.received); b.pump(0.1)
        for p, d in b.received[n:]:
            if p == 0x73 and d[-1]:
                b.send(uvarint(0x73) + struct.pack("<Q", struct.unpack("<Q", d[:8])[0] * 1000000) + bytes(1))
    ping = api("player.get", player="BotComum").get("ping")
check(ping is not None and 0 <= ping < 500, f"ping ({ping} ms)")

print("web")
class Page(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        if self.path == "/devagar": time.sleep(2)
        code = 404 if self.path == "/nada" else 200
        self.send_response(code); self.end_headers(); self.wfile.write(b"pagina " + self.path.encode())
    def do_POST(self):
        body = self.rfile.read(int(self.headers["Content-Length"]))
        self.send_response(201); self.end_headers(); self.wfile.write(self.headers["X-Chave"].encode() + b" " + body)
    def log_message(self, *a): pass
web = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Page)
threading.Thread(target=web.serve_forever, daemon=True).start()
url = f"http://127.0.0.1:{web.server_port}"
def later(kind, op, **f):
    t = say(c, "/api " + json.dumps({"op": op, **f}), f"{kind} ")
    n = json.JSONDecoder().raw_decode(t[t.find("api {") + 4:])[0].get("request")
    if f"{kind} {n} " not in t:
        c.pump(12.0, lambda: any(f"{kind} {n} ".encode() in d for p, d in c.received if p == 0x09))
    text = [d.decode("utf-8", "replace") for p, d in c.received if p == 0x09 and f"{kind} {n} ".encode() in d]
    return text[-1].split(f"{kind} {n} ", 1)[1] if n and text else t
check(later("http", "http.send", method="GET", url=url + "/oi").startswith("200 pagina /oi None"), "a page")
check(later("http", "http.send", method="GET", url=url + "/nada").startswith("404 pagina /nada None"), "a page that does not exist")
check(later("http", "http.send", method="POST", url=url, headers={"X-Chave": "k1"}, body="corpo").startswith("201 k1 corpo"), "sending")
check(later("http", "http.send", method="GET", url="http://127.0.0.1:1/").startswith("0  Some("), "nobody there: an error, not silence")
check("error" in api("http.send", method="GET", url="file:///etc/passwd"), "only web addresses")
n = len(c.received); t0 = time.time()
say(c, "/api " + json.dumps({"op": "http.send", "method": "GET", "url": url + "/devagar"}), "api {")
check("clan criar|Rapido" in say(c, "/clan criar Rapido", "Rapido") and time.time() - t0 < 1.5, "the server does not wait for a slow page")
c.pump(5, lambda: any(b"/devagar" in d and b"http " in d for p, d in c.received[n:] if p == 0x09))
check(any(b"pagina /devagar" in d for p, d in c.received[n:] if p == 0x09), "whose answer comes later")

print("database")
root = os.path.abspath(os.environ.get("CERES_MARIADB") or os.path.join(os.path.dirname(os.path.abspath(__file__)), "../../MariaDB"))
if not os.path.isfile(os.path.join(root, "bin/mariadbd")):
    print("  skip  no MariaDB")
else:
    check("Some(" in later("sql", "sql.query", sql="SELECT 1", params=[]), "database off: an error")
    data = tempfile.mkdtemp(prefix="ceres-sql-")
    env = {**os.environ, "LD_LIBRARY_PATH": os.path.join(root, "lib/compat")}
    quiet = {"env": env, "stdout": subprocess.DEVNULL, "stderr": subprocess.DEVNULL}
    subprocess.run([os.path.join(root, "scripts/mariadb-install-db"), "--no-defaults", f"--basedir={root}", f"--datadir={data}",
                    "--auth-root-authentication-method=normal"], cwd=root, check=True, **quiet)
    db = subprocess.Popen([os.path.join(root, "bin/mariadbd"), "--no-defaults", f"--basedir={root}", f"--datadir={data}",
                           "--bind-address=127.0.0.1", f"--port={PORT + 5000}", f"--socket={data}/s.sock"], **quiet)
    try:
        client = [os.path.join(root, "bin/mariadb"), "--no-defaults", "-uroot", f"--socket={data}/s.sock"]
        for _ in range(60):
            if subprocess.run(client + ["-e", "CREATE DATABASE IF NOT EXISTS teste"], **quiet).returncode == 0: break
            c.pump(0.5)
        def sql(q, *params): return later("sql", "sql.query", sql=q, params=list(params))
        check(sql("CREATE TABLE contas (id INT AUTO_INCREMENT PRIMARY KEY, nome VARCHAR(40), moedas BIGINT, nota DOUBLE, dia DATETIME)").startswith("[] 0 None None"), "a table")
        evil = "x'); DROP TABLE contas; --"
        check(sql("INSERT INTO contas (nome, moedas, nota, dia) VALUES (?, ?, ?, ?)", "Ana Açaí", 9007199254740993, 1.5, "2026-12-22 15:00:00").startswith("[] 1 Some(1) None"), "a row")
        check("Some(2)" in sql("INSERT INTO contas (nome, moedas) VALUES (?, ?)", evil, None), "what a player writes is never a command")
        r = json.JSONDecoder().raw_decode(sql("SELECT * FROM contas ORDER BY id"))[0]
        check(r == [{"id": 1, "nome": "Ana Açaí", "moedas": 9007199254740993, "nota": 1.5, "dia": "2026-12-22 15:00:00"},
                    {"id": 2, "nome": evil, "moedas": None, "nota": None, "dia": None}], f"and back {r}")
        check(sql("UPDATE contas SET moedas = moedas - ? WHERE id = ?", 3, 1).startswith("[] 1 None"), "changing")
        check("Some(" in sql("SELECT nada FROM contas"), "a wrong query: an error")
        # the database closes the connection; the next query opens another
        subprocess.run(client + ["-e", "SELECT CONCAT('KILL ', id) FROM information_schema.processlist WHERE db='teste'"], env=env, capture_output=True)
        ids = subprocess.run(client + ["-N", "-e", "SELECT id FROM information_schema.processlist WHERE db='teste'"], env=env, capture_output=True, text=True).stdout.split()
        for i in ids: subprocess.run(client + ["-e", f"KILL {i}"], **quiet)
        check(ids and '"n":2' in sql("SELECT COUNT(*) AS n FROM contas"), "the connection comes back by itself")
    finally:
        db.terminate(); db.wait(20); shutil.rmtree(data, ignore_errors=True)
b.close(); c.close(); c.pump(0.3)
print("PASS" if ok else "FAILED")
sys.exit(0 if ok else 1)
