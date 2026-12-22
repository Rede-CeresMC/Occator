//! What a plugin asks of the world outside: web requests and MySQL. Both run in other threads, so
//! the server never waits; the answer comes back as an event (`http`, `sql`).
//!
//! Off unless the owner allows it: `plugin-http=on` and `plugin-mysql=mysql://user:password@host/base`
//! in server.properties.

use super::*;
use mysql::prelude::Queryable;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};

const HTTP_WORKERS: usize = 4;
const HTTP_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_BODY: u64 = 4 * 1024 * 1024;
const MAX_ROWS: usize = 10_000;
/// requests of one plugin waiting for an answer
const MAX_WAITING: usize = 1000;

pub(super) struct Job {
    plugin: String,
    id: u32,
    ask: Value,
}

/// (plugin, event)
type Answer = (String, Value);

pub(crate) struct Outside {
    http: Option<Sender<Job>>,
    /// one worker and one connection per plugin: its queries run in the order it made them
    sql: HashMap<String, Sender<Job>>,
    answers: (Sender<Answer>, Receiver<Answer>),
    waiting: HashMap<String, usize>,
    next: u32,
}

impl Default for Outside {
    fn default() -> Self {
        Outside { http: None, sql: HashMap::new(), answers: channel(), waiting: HashMap::new(), next: 1 }
    }
}

fn http_worker(jobs: Arc<Mutex<Receiver<Job>>>, answers: Sender<Answer>) {
    let config = ureq::Agent::config_builder().timeout_global(Some(HTTP_TIMEOUT)).http_status_as_error(false).build();
    let agent = ureq::Agent::new_with_config(config);
    loop {
        let job = match jobs.lock() {
            Ok(q) => q.recv(),
            Err(_) => return,
        };
        let Ok(job) = job else { return };
        let mut ev = match http_request(&agent, &job.ask) {
            Ok((status, body)) => json!({"status": status, "body": body}),
            Err(e) => json!({"status": 0, "error": e}),
        };
        ev["event"] = "http".into();
        ev["request"] = job.id.into();
        if answers.send((job.plugin, ev)).is_err() {
            return;
        }
    }
}

fn http_request(agent: &ureq::Agent, ask: &Value) -> Result<(u16, String), String> {
    let mut r = ureq::http::Request::builder()
        .method(ask["method"].as_str().unwrap_or("GET"))
        .uri(ask["url"].as_str().unwrap_or_default());
    for (k, v) in ask["headers"].as_object().into_iter().flatten() {
        r = r.header(k.as_str(), v.as_str().unwrap_or_default());
    }
    let body = ask["body"].as_str().unwrap_or_default().to_string();
    let sent = if body.is_empty() {
        agent.run(r.body(()).map_err(|e| e.to_string())?)
    } else {
        agent.run(r.body(body).map_err(|e| e.to_string())?)
    };
    let mut resp = sent.map_err(|e| e.to_string())?;
    let status = resp.status().as_u16();
    let bytes = resp.body_mut().with_config().limit(MAX_BODY).read_to_vec().map_err(|e| e.to_string())?;
    Ok((status, String::from_utf8_lossy(&bytes).into_owned()))
}

fn sql_worker(url: String, jobs: Receiver<Job>, answers: Sender<Answer>) {
    let mut conn: Option<mysql::Conn> = None;
    while let Ok(job) = jobs.recv() {
        let mut ev = match sql_query(&url, &mut conn, &job.ask) {
            Ok(v) => v,
            Err(e) => json!({"error": e}),
        };
        ev["event"] = "sql".into();
        ev["request"] = job.id.into();
        if answers.send((job.plugin, ev)).is_err() {
            return;
        }
    }
}

fn sql_query(url: &str, conn: &mut Option<mysql::Conn>, ask: &Value) -> Result<Value, String> {
    // a connection the database closed while idle: noticed here, before the query, so that a query
    // is never sent twice
    if conn.as_mut().is_some_and(|c| c.ping().is_err()) {
        *conn = None;
    }
    let c = match conn {
        Some(c) => c,
        None => {
            // the address has the password in it: it never appears in an error
            let opts = mysql::Opts::from_url(url).map_err(|_| "plugin-mysql is not a valid address".to_string())?;
            let wait = Some(Duration::from_secs(10));
            let opts = mysql::OptsBuilder::from_opts(opts)
                .prefer_socket(false)
                .tcp_connect_timeout(wait)
                .read_timeout(Some(Duration::from_secs(30)))
                .write_timeout(wait);
            conn.insert(mysql::Conn::new(opts).map_err(|e| format!("cannot connect: {e}"))?)
        }
    };
    let params: Vec<mysql::Value> = ask["params"].as_array().into_iter().flatten().map(to_sql).collect();
    let params = if params.is_empty() { mysql::Params::Empty } else { mysql::Params::Positional(params) };
    let result = c.exec_iter(ask["sql"].as_str().unwrap_or_default(), params).map_err(|e| e.to_string())?;
    let (affected, insert) = (result.affected_rows(), result.last_insert_id());
    let mut rows = Vec::new();
    for row in result {
        let row = row.map_err(|e| e.to_string())?;
        if rows.len() >= MAX_ROWS {
            return Err(format!("more than {MAX_ROWS} rows: use LIMIT"));
        }
        let names: Vec<String> = row.columns_ref().iter().map(|c| c.name_str().into_owned()).collect();
        rows.push(Value::Object(names.into_iter().zip(row.unwrap().into_iter().map(from_sql)).collect()));
    }
    Ok(json!({"rows": rows, "affected": affected, "insert_id": insert}))
}

fn to_sql(v: &Value) -> mysql::Value {
    match v {
        Value::Null => mysql::Value::NULL,
        Value::Bool(b) => mysql::Value::Int(*b as i64),
        Value::Number(n) => match (n.as_i64(), n.as_u64()) {
            (Some(i), _) => mysql::Value::Int(i),
            (_, Some(u)) => mysql::Value::UInt(u),
            _ => mysql::Value::Double(n.as_f64().unwrap_or(0.0)),
        },
        Value::String(s) => mysql::Value::Bytes(s.clone().into_bytes()),
        // lists and objects are kept as JSON text
        other => mysql::Value::Bytes(other.to_string().into_bytes()),
    }
}

fn from_sql(v: mysql::Value) -> Value {
    match v {
        mysql::Value::NULL => Value::Null,
        mysql::Value::Bytes(b) => json!(String::from_utf8_lossy(&b)),
        mysql::Value::Int(i) => json!(i),
        mysql::Value::UInt(u) => json!(u),
        mysql::Value::Float(f) => json!(f),
        mysql::Value::Double(f) => json!(f),
        mysql::Value::Date(y, m, d, h, min, s, _) => json!(format!("{y:04}-{m:02}-{d:02} {h:02}:{min:02}:{s:02}")),
        mysql::Value::Time(neg, d, h, m, s, _) => {
            json!(format!("{}{:02}:{m:02}:{s:02}", if neg { "-" } else { "" }, d * 24 + h as u32))
        }
    }
}

impl Server {
    /// `http.send` and `sql.query`: `{"request": number}`, and later an event with that number.
    pub(super) fn outside_api(&mut self, plugin: &str, op: &str, a: &Value) -> Result<Value, String> {
        let out = &mut self.plugins.outside;
        if out.waiting.get(plugin).is_some_and(|n| *n >= MAX_WAITING) {
            return Err(format!("{MAX_WAITING} requests still waiting for an answer"));
        }
        let id = out.next;
        let job = Job { plugin: plugin.to_string(), id, ask: a.clone() };
        let answers = out.answers.0.clone();
        let sent = match op {
            "http.send" => {
                if !self.cfg.plugin_http {
                    return Err("web requests are off (plugin-http=on in server.properties)".into());
                }
                let url = a["url"].as_str().unwrap_or_default();
                if !url.starts_with("https://") && !url.starts_with("http://") {
                    return Err(format!("not a web address: {url}"));
                }
                let queue = out.http.get_or_insert_with(|| {
                    let (tx, rx) = channel();
                    let rx = Arc::new(Mutex::new(rx));
                    for _ in 0..HTTP_WORKERS {
                        let (rx, answers) = (rx.clone(), answers.clone());
                        std::thread::spawn(move || http_worker(rx, answers));
                    }
                    tx
                });
                queue.send(job).is_ok()
            }
            "sql.query" => {
                if self.cfg.plugin_mysql.is_empty() {
                    return Err("no database (plugin-mysql= in server.properties)".into());
                }
                let url = self.cfg.plugin_mysql.clone();
                let queue = out.sql.entry(plugin.to_string()).or_insert_with(|| {
                    let (tx, rx) = channel();
                    std::thread::spawn(move || sql_worker(url, rx, answers));
                    tx
                });
                queue.send(job).is_ok()
            }
            _ => return Err(format!("unknown request {op}")),
        };
        if !sent {
            out.sql.remove(plugin);
            out.waiting.remove(plugin);
            out.http = None;
            return Err("the worker stopped; try again".into());
        }
        out.next = out.next.wrapping_add(1).max(1);
        *out.waiting.entry(plugin.to_string()).or_default() += 1;
        Ok(json!({"request": id}))
    }

    /// Delivers the answers that arrived.
    pub(crate) fn poll_outside(&mut self) {
        while let Ok((plugin, ev)) = self.plugins.outside.answers.1.try_recv() {
            if let Some(n) = self.plugins.outside.waiting.get_mut(&plugin) {
                *n = n.saturating_sub(1);
            }
            if let Some(idx) = self.plugins.index_of(&plugin) {
                self.plugin_event(idx, ev);
            }
        }
    }

    /// Before the server stops: what plugins still wanted to write is written (up to 10 seconds).
    pub(crate) fn finish_outside(&mut self) {
        self.plugins.outside.sql.clear(); // the workers end after their last query
        let waiting = |s: &Server| s.plugins.outside.waiting.values().sum::<usize>();
        let limit = Instant::now() + Duration::from_secs(10);
        while waiting(self) > 0 && Instant::now() < limit {
            let Ok((plugin, ev)) = self.plugins.outside.answers.1.recv_timeout(Duration::from_millis(200)) else { continue };
            if let Some(n) = self.plugins.outside.waiting.get_mut(&plugin) {
                *n = n.saturating_sub(1);
            }
            if let Some(e) = ev["error"].as_str() {
                eprintln!("[Plugins] {plugin}: {e}");
            }
        }
    }
}
