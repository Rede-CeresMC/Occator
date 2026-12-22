//! Web requests and MySQL. The server does not wait: each returns a number at once, and the answer
//! comes later in an event with that number.

use crate::*;

/// A web request. Needs `plugin-http=on` in server.properties.
#[derive(Debug, Clone)]
#[must_use = "call .send()"]
pub struct HttpRequest(Value);

impl HttpRequest {
    /// `method`: "GET", "POST"...
    pub fn new(method: &str, url: &str) -> Self {
        HttpRequest(json!({"op": "http.send", "method": method, "url": url, "headers": {}}))
    }

    pub fn header(mut self, name: &str, value: &str) -> Self {
        self.0["headers"][name] = json!(value);
        self
    }

    pub fn body(mut self, text: &str) -> Self {
        self.0["body"] = json!(text);
        self
    }

    /// Sends JSON.
    pub fn json(self, data: &Value) -> Self {
        self.header("Content-Type", "application/json").body(&data.to_string())
    }

    /// The number the answer will have in [`Plugin::on_http`].
    pub fn send(self) -> Result<u32, String> {
        try_call(self.0).map(|v| v["request"].as_u64().unwrap_or(0) as u32)
    }
}

/// Asks for a page; the answer comes in [`Plugin::on_http`].
pub fn http_get(url: &str) -> Result<u32, String> {
    HttpRequest::new("GET", url).send()
}

/// The answer to a web request.
#[derive(Debug, Clone, PartialEq)]
pub struct HttpResponse {
    /// 200, 404... (0: there was no answer, see `error`)
    pub status: u16,
    pub body: String,
    pub error: Option<String>,
}

impl HttpResponse {
    pub fn ok(&self) -> bool {
        (200..300).contains(&self.status)
    }

    /// The body read as JSON (null when it is not).
    pub fn json(&self) -> Value {
        serde_json::from_str(&self.body).unwrap_or(Value::Null)
    }

    pub(crate) fn read(e: &Value) -> Self {
        HttpResponse {
            status: e["status"].as_u64().unwrap_or(0) as u16,
            body: e["body"].as_str().unwrap_or_default().to_string(),
            error: e["error"].as_str().map(String::from),
        }
    }
}

/// Runs a query in the server's database (`plugin-mysql=` in server.properties). Queries of one
/// plugin run in the order they were made; the answer comes in [`Plugin::on_sql`].
///
/// What comes from players always goes in `params`, one `?` each, never inside the text:
///
/// ```ignore
/// sql("SELECT coins FROM players WHERE name = ?", &[json!(player.name)])?;
/// ```
pub fn sql(query: &str, params: &[Value]) -> Result<u32, String> {
    try_call(json!({"op": "sql.query", "sql": query, "params": params})).map(|v| v["request"].as_u64().unwrap_or(0) as u32)
}

/// The answer to a query.
#[derive(Debug, Clone, PartialEq)]
pub struct SqlResult {
    /// one object per row: `rows[0]["coins"]`. Dates come as text.
    pub rows: Vec<Value>,
    /// rows an INSERT, UPDATE or DELETE changed
    pub affected: u64,
    /// the AUTO_INCREMENT number of the new row
    pub insert_id: Option<u64>,
    pub error: Option<String>,
}

impl SqlResult {
    pub(crate) fn read(e: &Value) -> Self {
        SqlResult {
            rows: e["rows"].as_array().cloned().unwrap_or_default(),
            affected: e["affected"].as_u64().unwrap_or(0),
            insert_id: e["insert_id"].as_u64().filter(|id| *id != 0),
            error: e["error"].as_str().map(String::from),
        }
    }
}
