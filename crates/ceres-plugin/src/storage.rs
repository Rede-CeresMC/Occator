//! The plugin's own files, in `plugin_data/<Plugin>/`.

use crate::{Value, call, host, json, serde_json, try_call};

pub struct Storage;

impl Storage {
    /// Text of a file; None when it does not exist.
    pub fn read(file: &str) -> Option<String> {
        call(json!({"op": "file.read", "file": file}))["text"].as_str().map(String::from)
    }

    /// Writes the whole file at once: a crash in the middle leaves the old one.
    pub fn write(file: &str, text: &str) -> Result<(), String> {
        try_call(json!({"op": "file.write", "file": file, "text": text})).map(|_| ())
    }

    /// A JSON file, or null when there is none (or it is not JSON).
    pub fn read_json(file: &str) -> Value {
        Storage::read(file).and_then(|t| t.parse().ok()).unwrap_or(Value::Null)
    }

    pub fn write_json(file: &str, value: &Value) -> Result<(), String> {
        Storage::write(file, &serde_json::to_string_pretty(value).unwrap_or_default())
    }

    /// A file that is not text, up to 64 MB; `gunzip` opens it when it is compressed. None: no such file.
    pub fn read_bytes(file: &str, gunzip: bool) -> Result<Option<Vec<u8>>, String> {
        let v = try_call(json!({"op": "file.read_bytes", "file": file, "gunzip": gunzip}))?;
        v["bytes"].as_str().map(|t| Ok(crate::skin::from_base64(t))).transpose()
    }

    /// The same by another thread: the server does not wait for a big one. Ask the [`Reading`] in a task.
    pub fn read_bytes_later(file: &str, gunzip: bool) -> Result<Reading, String> {
        let v = try_call(json!({"op": "file.begin", "file": file, "gunzip": gunzip}))?;
        Ok(Reading(v["id"].as_u64()))
    }

    /// Another thread compresses (`gzip`) and writes it.
    pub fn write_bytes(file: &str, bytes: &[u8], gzip: bool) -> Result<(), String> {
        let mut request = json!({"op": "file.put", "file": file, "gzip": gzip}).to_string().into_bytes();
        request.reserve_exact(bytes.len() + 1);
        request.push(0);
        request.extend_from_slice(bytes);
        let answer: Value = serde_json::from_slice(&host::call(&request)).unwrap_or(Value::Null);
        answer["error"].as_str().map_or(Ok(()), |e| Err(e.into()))
    }

    pub fn delete(file: &str) {
        call(json!({"op": "file.delete", "file": file}));
    }

    /// Names of the files in a folder of the plugin ("" for the main one).
    pub fn list(folder: &str) -> Vec<String> {
        let v = call(json!({"op": "file.list", "file": folder}));
        v["files"].as_array().into_iter().flatten().filter_map(|f| f.as_str().map(String::from)).collect()
    }

    /// The same with when each one was written, in milliseconds since 1970.
    pub fn list_dated(folder: &str) -> Vec<(String, u64)> {
        let v = call(json!({"op": "file.list", "file": folder}));
        let times = v["times"].as_array().into_iter().flatten().map(|t| t.as_u64().unwrap_or(0));
        v["files"].as_array().into_iter().flatten().filter_map(|f| f.as_str().map(String::from)).zip(times).collect()
    }
}

/// A file on its way ([`Storage::read_bytes_later`]). Dropped, nobody waits for it any more.
pub struct Reading(Option<u64>);

/// How a [`Reading`] is.
#[derive(Debug, PartialEq, Eq)]
pub enum Came {
    NotYet,
    /// there is no such file
    Nothing,
    Bytes(Vec<u8>),
}

impl Reading {
    /// The bytes come only once.
    pub fn take(&mut self) -> Result<Came, String> {
        let Some(id) = self.0 else { return Ok(Came::Nothing) };
        let mut bytes = host::call(json!({"op": "file.take", "id": id}).to_string().as_bytes());
        let came = match bytes.pop() {
            Some(0) => return Ok(Came::NotYet),
            Some(1) => Ok(Came::Nothing),
            Some(2) => Ok(Came::Bytes(bytes)),
            last => {
                bytes.extend(last);
                let answer: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
                Err(answer["error"].as_str().unwrap_or("the file could not be read").into())
            }
        };
        self.0 = None;
        came
    }
}

impl Drop for Reading {
    fn drop(&mut self) {
        if let Some(id) = self.0 {
            call(json!({"op": "file.take", "id": id, "forget": true}));
        }
    }
}
