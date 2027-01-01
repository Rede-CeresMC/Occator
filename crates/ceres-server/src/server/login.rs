//! Who comes in. Checking an account (signatures of the token and of the client data, the skin, the
//! key of the encryption) takes a couple of milliseconds: a thread does it, so that a crowd coming in
//! at once, or somebody sending logins only to weigh, is not felt by those who play.

use super::*;
use crate::crypto::Ciphers;
use base64::Engine;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

/// a connection with nothing from the game for this long gives its place to who comes back
const QUIET_SECONDS: u64 = 3;

/// A login as it came, and what it is checked against.
pub(super) struct Login {
    pub sid: SessionId,
    pub blob: Vec<u8>,
    pub keys: Option<Arc<crate::auth::MojangKeys>>,
    /// it came from an address of `proxies`, whose word is taken
    pub from_proxy: bool,
    /// NetherNet: the login must come from the key that signed the connection's offer
    pub transport_key: Option<String>,
    pub encrypt: bool,
    pub encrypt_unverified: bool,
}

/// What came out of it.
pub(super) struct Checked {
    sid: SessionId,
    name: String,
    xuid: String,
    identity: Option<String>,
    /// the account is theirs; the error: why not
    verified: Result<(), String>,
    proxied: bool,
    /// the player's, when it was a proxy that connected
    address: Option<std::net::IpAddr>,
    device: sight::Device,
    device_id: String,
    skin: Vec<u8>,
    handshake: Option<(String, Ciphers)>,
}

#[derive(Default)]
pub(crate) struct Logins {
    thread: Option<(Sender<Login>, Receiver<(SessionId, Res<Checked>)>)>,
}

impl Logins {
    pub(super) fn check(&mut self, login: Login) {
        let (ask, _) = self.thread.get_or_insert_with(|| {
            let ((ask, asked), (done, checked)) = (channel::<Login>(), channel());
            let (key, game) = (crate::crypto::ServerKey::generate(), std::thread::current());
            let work = move || {
                for login in asked {
                    let sid = login.sid;
                    if done.send((sid, look(login, &key))).is_err() {
                        break;
                    }
                    game.unpark();
                }
            };
            std::thread::Builder::new().name("logins".into()).spawn(work).expect("start the thread of the logins");
            (ask, checked)
        });
        ask.send(login).ok();
    }

    fn done(&mut self) -> Option<(SessionId, Res<Checked>)> {
        self.thread.as_ref()?.1.try_recv().ok()
    }
}

fn look(login: Login, key: &crate::crypto::ServerKey) -> Res<Checked> {
    let mut blob = R::new(&login.blob);
    let len = blob.u32_le()? as usize;
    let auth_json = blob.take(len)?;
    let len = blob.u32_le()? as usize;
    let client_data = blob.take(len)?;
    let cd = handler::jwt_payload(client_data).unwrap_or_default();
    let (chain_name, mut xuid, identity) = extract_auth_claims(auth_json);
    let mut name = chain_name
        .or_else(|| cd["ThirdPartyName"].as_str().filter(|s| !s.is_empty()).map(str::to_string))
        .unwrap_or_else(|| format!("Player{}", login.sid));
    let said = login.from_proxy.then(|| proxy_word(&cd)).flatten();
    let proxied = said.is_some();
    let (mut address, mut cpk) = (None, None);
    // Xbox Live verification: the token's gamertag and XUID replace whatever the client claims
    let verified = match said {
        Some((id, at)) => {
            (xuid, address) = (id, at);
            Ok(())
        }
        None => match crate::auth::verify_login(auth_json, client_data, login.keys.as_deref()) {
            Ok(v) if login.transport_key.as_ref().is_some_and(|bound| *bound != v.cpk) => Err("login identity does not match the connection's identity".into()),
            Ok(v) => {
                (name, xuid, cpk) = (v.gamertag, v.xuid, Some(v.cpk));
                Ok(())
            }
            Err(e) => Err(e),
        },
    };
    let cpk = cpk.or_else(|| login.encrypt_unverified.then(|| jwt_key(client_data)).flatten());
    let handshake = cpk.filter(|_| login.encrypt).map(|cpk| key.handshake(&cpk)).transpose()?;
    Ok(Checked {
        sid: login.sid,
        name,
        xuid,
        identity,
        verified,
        proxied,
        address,
        device: sight::Device::read(&cd),
        device_id: cd["DeviceId"].as_str().unwrap_or("").to_string(),
        skin: skin::encode(&cd),
        handshake,
    })
}

/// The key that signed a token, as it says.
fn jwt_key(token: &[u8]) -> Option<String> {
    let header = std::str::from_utf8(token).ok()?.split('.').next()?;
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(header.trim_end_matches('=')).ok()?;
    let v: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    v["x5u"].as_str().map(str::to_string)
}

/// The XUID and address a proxy wrote in the client data of the login.
fn proxy_word(cd: &serde_json::Value) -> Option<(String, Option<std::net::IpAddr>)> {
    let xuid = cd["Waterdog_XUID"].as_str().filter(|x| (1..=20).contains(&x.len()) && x.bytes().all(|b| b.is_ascii_digit()))?;
    Some((xuid.to_string(), cd["Waterdog_IP"].as_str().and_then(|a| a.parse().ok())))
}

/// Extracts `(displayName, XUID, identityUUID)` from the Xbox/OpenID login auth JSON if present.
fn extract_auth_claims(auth_json: &[u8]) -> (Option<String>, String, Option<String>) {
    let Ok(v) = serde_json::from_slice::<serde_json::Value>(auth_json) else {
        return (None, String::new(), None);
    };
    // Modern Token (1.21.50+) or legacy Certificate chain
    if let Some(tok) = v["Token"].as_str().filter(|t| !t.is_empty()) {
        if let Some(claims) = handler::jwt_payload(tok.as_bytes()) {
            let name = claims["xname"].as_str().filter(|s| !s.is_empty()).map(str::to_string);
            let xuid = claims["xid"].as_str().unwrap_or("").to_string();
            let id = claims["leguuid"].as_str().filter(|u| !u.is_empty()).map(str::to_string);
            return (name, xuid, id);
        }
    }
    if let Some(cert_str) = v["Certificate"].as_str() {
        if let Ok(cert) = serde_json::from_str::<serde_json::Value>(cert_str) {
            if let Some(chain) = cert["chain"].as_array() {
                for link in chain {
                    if let Some(s) = link.as_str() {
                        if let Some(p) = handler::jwt_payload(s.as_bytes()) {
                            let extra = &p["extraData"];
                            if extra.is_object() {
                                let name = extra["displayName"].as_str().filter(|n| !n.is_empty()).map(str::to_string);
                                let xuid = extra["XUID"].as_str().unwrap_or("").to_string();
                                let id = extra["identity"].as_str().filter(|u| !u.is_empty()).map(str::to_string);
                                return (name, xuid, id);
                            }
                        }
                    }
                }
            }
        }
    }
    (None, String::new(), None)
}

/// Of each tick, at most this goes to who is coming in; the others come in the next ones.
const ENTERING_PER_TICK: std::time::Duration = std::time::Duration::from_millis(15);

impl Server {
    /// Lets in those whose login was checked, or tells them why not.
    pub(super) fn poll_logins(&mut self) -> bool {
        let mut any = false;
        // hundreds at the door (after a restart): who is playing does not wait for them all
        while !self.no_more_entering() {
            let Some((sid, checked)) = self.logins.done() else { break };
            let start = std::time::Instant::now();
            any = true;
            // (they may have left meanwhile)
            if self.players.get(&sid).is_none_or(|p| p.state != State::CheckingLogin || p.close.is_some()) {
                continue;
            }
            match checked {
                Ok(c) => self.come_in(c),
                Err(e) => {
                    eprintln!("[Net] session {sid}: {e}");
                    self.kick(sid, "Pacote inválido");
                }
            }
            self.entered_for(start.elapsed());
        }
        any
    }

    /// This tick already spent what it may with who is coming in.
    pub(super) fn no_more_entering(&self) -> bool {
        self.entering.0 == self.ticks && self.entering.1 >= ENTERING_PER_TICK
    }

    /// Time of this tick spent with somebody coming in.
    pub(super) fn entered_for(&mut self, took: std::time::Duration) {
        if self.entering.0 != self.ticks {
            self.entering = (self.ticks, std::time::Duration::ZERO);
        }
        self.entering.1 += took;
    }

    fn come_in(&mut self, c: Checked) {
        let Checked { sid, name, xuid, identity: identity_uuid, verified, proxied, address, device, device_id, skin, handshake } = c;
        if let Err(e) = &verified {
            if self.cfg.xbox_auth {
                println!("[Auth] refused login from {} ({name}): {e}", self.players[&sid].addr);
                self.kick(sid, &format!("§cFalha ao verificar sua conta Xbox: {e}"));
                return;
            }
            if ceres_net::debug_enabled() {
                println!("[Auth] unverified login ({name}): {e}");
            }
        }
        let verified = verified.is_ok();
        let p = self.players.get_mut(&sid).unwrap();
        p.ext.proxied = proxied;
        p.ext.verified = verified;
        if let Some(address) = address {
            p.addr.set_ip(address); // bans and plugins see the player's, not the proxy's
        }

        // operators need a verified account (or allow-unverified-ops for local tests)
        let is_op = self.op_at_login(&name, verified);
        let ip = self.players[&sid].addr.ip();
        if let Err(reason) = self.moderation.check_login(&name, ip, self.cfg.white_list, is_op) {
            self.kick(sid, &reason);
            return;
        }
        let ev = serde_json::json!({
            "event": "login", "player": name, "xuid": xuid, "verified": verified, "address": ip.to_string(), "op": is_op,
            "device": device.to_json(),
        });
        let answer = self.plugins_ask(ev);
        let refused = match &answer {
            None => Some("§cVocê não pode entrar agora."),
            Some(set) => set.get("reason").and_then(|r| r.as_str()),
        };
        if let Some(reason) = refused {
            let reason = reason.to_string();
            crate::logfile::log(&format!("[Game] a plugin refused {name}: {reason}"));
            self.kick(sid, &reason);
            return;
        }
        let sight = answer.as_ref().and_then(|a| a.get("sight")).cloned().unwrap_or_default();
        // The same name is online. The same account (verified) takes its place, and so does
        // anyone when that connection went quiet: a game that crashed comes back at once
        // instead of waiting for the timeout. Otherwise the one who is playing stays, or
        // anybody could push others out.
        let same_name = |(o, q): (&SessionId, &Player)| (*o != sid && q.name.eq_ignore_ascii_case(&name)).then_some(*o);
        if let Some(old) = self.players.iter().find_map(same_name) {
            let q = &self.players[&old];
            let same_account = verified && !xuid.is_empty() && q.info.as_ref().is_some_and(|i| i.xuid == xuid);
            let quiet = self.started_at.elapsed().as_secs().saturating_sub(q.pkt_sec) >= QUIET_SECONDS;
            if !same_account && !quiet {
                self.kick(sid, "§cJá existe um jogador com esse nome online.");
                return;
            }
            self.kick(old, "§cSua conta entrou por outra conexão.");
            self.flush_players(); // sends the reason, saves the player and closes
        }
        let online = self.players.values().filter(|q| q.state == State::Spawned).count();
        if online >= self.cfg.max_players && !is_op {
            self.kick(sid, "§cO servidor está cheio!");
            return;
        }

        let p = self.players.get_mut(&sid).unwrap();
        p.op = is_op;
        let small = name.to_ascii_lowercase();
        p.name = name;
        p.ext.device = device;
        for (k, v) in sight.as_object().into_iter().flatten() {
            p.ext.sight.set(k, v);
        }
        p.entity_id = self.next_entity_id;
        self.next_entity_id += 1;
        self.by_entity.insert(p.entity_id, sid);
        self.by_name.insert(small, sid);
        // the one the player's own game knows itself by, or it ignores the skins and the list entries that
        // are about itself. Never one that is in use: an unverified login can claim anybody's.
        let own = if xuid.is_empty() { identity_uuid.map(|u| skin::uuid_wire(&u)) } else { Some(skin::uuid_of_account(&xuid)) };
        let taken = |u: &[u8; 16]| self.players.iter().any(|(o, q)| *o != sid && q.info.as_ref().is_some_and(|i| i.uuid == *u));
        let uuid = own.filter(|u| !taken(u)).unwrap_or_else(|| skin::wire(skin::random_uuid()));
        let p = self.players.get_mut(&sid).unwrap();
        p.info = Some(PlayerInfo {
            uuid,
            entity_id: p.entity_id,
            name: p.name.clone(),
            xuid,
            device_id,
            build_platform: p.ext.device.os as i32,
            skin: std::rc::Rc::new(skin),
        });
        crate::logfile::log(&format!("[Game] {} is logging in from {}", p.name, p.addr));
        match handshake {
            // prove the player holds the token's key before letting them in
            Some((token, ciphers)) => self.start_encryption(sid, &token, ciphers),
            None => self.login_success(sid),
        }
    }
}
