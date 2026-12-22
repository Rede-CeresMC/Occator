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

    pub fn delete(file: &str) {
        call(json!({"op": "file.delete", "file": file}));
    }

    /// Names of the files in a folder of the plugin ("" for the main one).
    pub fn list(folder: &str) -> Vec<String> {
        let v = call(json!({"op": "file.list", "file": folder}));
        v["files"].as_array().into_iter().flatten().filter_map(|f| f.as_str().map(String::from)).collect()
    }
}
