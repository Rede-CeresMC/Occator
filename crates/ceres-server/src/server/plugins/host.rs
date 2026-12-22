//! One plugin's WebAssembly instance and the only door out of it: `ceres.call`, a JSON request
//! answered on the spot by the server (see `api/`).

use super::*;
use wasmi::{Caller, Config, Engine, Linker, Memory, Module, Store, StoreLimits, StoreLimitsBuilder, TypedFunc};

/// instructions a plugin may run per event before it is stopped
const FUEL_PER_EVENT: u64 = 4_000_000_000;
const MEMORY_LIMIT: usize = 128 * 1024 * 1024;
const MAX_REQUEST: usize = 8 * 1024 * 1024;

struct HostState {
    /// The server, only while an event is being delivered (null otherwise).
    ///
    /// Safety: `Server::deliver_now` takes the `Runtime` out of the server before running it, so
    /// the server never holds a reference into this store while a request uses the pointer; and
    /// the outer `&mut Server` is not touched until the call returns. Everything is one thread.
    server: *mut Server,
    plugin: usize,
    answer: Vec<u8>,
    outcome: Outcome,
    limits: StoreLimits,
}

/// What a plugin decided about the event it just handled.
#[derive(Default)]
pub(crate) struct Outcome {
    pub cancelled: bool,
    /// fields of the event it changed (damage, death message, respawn place...)
    pub set: serde_json::Map<String, Value>,
}

pub(crate) struct Runtime {
    store: Store<HostState>,
    memory: Memory,
    alloc: TypedFunc<u32, u32>,
    event: TypedFunc<(u32, u32), ()>,
}

fn answer_request(state: &mut HostState, bytes: &[u8]) -> Value {
    let request: Value = match serde_json::from_slice(bytes) {
        Ok(v) => v,
        Err(e) => return json!({"error": format!("bad request: {e}")}),
    };
    match request["op"].as_str().unwrap_or_default() {
        "" => json!({"error": "no op"}),
        "cancel" => {
            state.outcome.cancelled = true;
            json!({"ok": true})
        }
        // changes fields of the event being handled
        "event.set" => {
            if let Some(m) = request["fields"].as_object() {
                state.outcome.set.extend(m.clone());
            }
            json!({"ok": true})
        }
        _ if state.server.is_null() => json!({"error": "no event is being handled"}),
        op => {
            // SAFETY: see HostState::server
            let server = unsafe { &mut *state.server };
            server.plugin_request(state.plugin, op, &request)
        }
    }
}

impl Runtime {
    pub(super) fn new(wasm: &[u8]) -> Result<Runtime, String> {
        let mut config = Config::default();
        config.consume_fuel(true);
        let engine = Engine::new(&config);
        let module = Module::new(&engine, wasm).map_err(|e| format!("invalid wasm: {e}"))?;
        let state = HostState {
            server: std::ptr::null_mut(),
            plugin: 0,
            answer: Vec::new(),
            outcome: Outcome::default(),
            limits: StoreLimitsBuilder::new().memory_size(MEMORY_LIMIT).build(),
        };
        let mut store = Store::new(&engine, state);
        store.limiter(|s| &mut s.limits);
        store.set_fuel(FUEL_PER_EVENT).map_err(|e| e.to_string())?;
        let mut linker = <Linker<HostState>>::new(&engine);
        linker
            .func_wrap("ceres", "call", |mut caller: Caller<'_, HostState>, ptr: u32, len: u32| -> u32 {
                let Some(mem) = caller.get_export("memory").and_then(|e| e.into_memory()) else { return 0 };
                if len as usize > MAX_REQUEST {
                    caller.data_mut().answer = br#"{"error":"request too big"}"#.to_vec();
                    return caller.data().answer.len() as u32;
                }
                let mut buf = vec![0u8; len as usize];
                if mem.read(&caller, ptr as usize, &mut buf).is_err() {
                    return 0;
                }
                let state = caller.data_mut();
                let answer = answer_request(state, &buf);
                state.answer = serde_json::to_vec(&answer).unwrap_or_default();
                state.answer.len() as u32
            })
            .map_err(|e| e.to_string())?;
        linker
            .func_wrap("ceres", "take_answer", |mut caller: Caller<'_, HostState>, ptr: u32| {
                let Some(mem) = caller.get_export("memory").and_then(|e| e.into_memory()) else { return };
                let answer = std::mem::take(&mut caller.data_mut().answer);
                let _ = mem.write(&mut caller, ptr as usize, &answer);
            })
            .map_err(|e| e.to_string())?;
        let instance = linker.instantiate_and_start(&mut store, &module).map_err(|e| format!("cannot start: {e}"))?;
        let memory = instance.get_memory(&store, "memory").ok_or("the plugin exports no memory")?;
        let alloc = instance
            .get_typed_func::<u32, u32>(&store, "ceres_alloc")
            .map_err(|_| "no ceres_alloc: is ceres_plugin::plugin!(...) missing?")?;
        let event = instance.get_typed_func::<(u32, u32), ()>(&store, "ceres_event").map_err(|_| "no ceres_event")?;
        Ok(Runtime { store, memory, alloc, event })
    }

    /// Runs the plugin on one event. `server` must stay valid and unused by the caller until this returns.
    pub(super) fn deliver(&mut self, server: *mut Server, plugin: usize, event: &[u8]) -> Result<Outcome, String> {
        let state = self.store.data_mut();
        state.server = server;
        state.plugin = plugin;
        state.outcome = Outcome::default();
        let result = self.run(event);
        let state = self.store.data_mut();
        state.server = std::ptr::null_mut();
        result.map(|()| std::mem::take(&mut state.outcome))
    }

    fn run(&mut self, event: &[u8]) -> Result<(), String> {
        self.store.set_fuel(FUEL_PER_EVENT).map_err(|e| e.to_string())?;
        let len = event.len() as u32;
        let ptr = self.alloc.call(&mut self.store, len).map_err(|e| e.to_string())?;
        self.memory.write(&mut self.store, ptr as usize, event).map_err(|e| e.to_string())?;
        self.event.call(&mut self.store, (ptr, len)).map_err(|e| {
            if e.as_trap_code() == Some(wasmi::TrapCode::OutOfFuel) {
                "took too long (endless loop?)".to_string()
            } else {
                e.to_string()
            }
        })
    }
}
