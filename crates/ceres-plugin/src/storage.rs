//! The plugin's own files, in `plugin_data/<Plugin>/`.

use crate::{Value, call, json, try_call};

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

    pub fn write_bytes(file: &str, bytes: &[u8], gzip: bool) -> Result<(), String> {
        try_call(json!({"op": "file.write_bytes", "file": file, "bytes": crate::skin::to_base64(bytes), "gzip": gzip})).map(|_| ())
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
