//! Who a bot says it is: the login of the real game (signed with a key of its own), a skin with the
//! size and the noise of a real one, the device, and the encryption the server asks for.

use aes::Aes256;
use base64::Engine;
use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD, URL_SAFE_NO_PAD};
use ceres_codec::binary::W;
use ceres_protocol as protocol;
use ctr::cipher::{KeyIvInit, StreamCipher};
use p384::ecdsa::{Signature, SigningKey, signature::Signer};
use p384::pkcs8::{DecodePublicKey, EncodePublicKey};
use rand::rngs::StdRng;
use rand::{Rng, RngExt};
use sha2::{Digest, Sha256};

type Aes256Ctr = ctr::Ctr32BE<Aes256>;

pub struct Identity {
    key: SigningKey,
    public: String,
}

/// Both directions of the encrypted stream, from the client's side.
pub struct Crypt {
    key: [u8; 32],
    send: (Aes256Ctr, u64),
    recv: (Aes256Ctr, u64),
}

fn checksum(key: &[u8; 32], n: u64, plain: &[u8]) -> [u8; 8] {
    let mut d = Sha256::new();
    d.update(n.to_le_bytes());
    d.update(plain);
    d.update(key);
    d.finalize()[..8].try_into().unwrap()
}

impl Crypt {
    pub fn encrypt(&mut self, batch: &[u8]) -> Vec<u8> {
        let mut out = batch.to_vec();
        out.extend(checksum(&self.key, self.send.1, batch));
        self.send.1 += 1;
        self.send.0.apply_keystream(&mut out);
        out
    }

    pub fn decrypt(&mut self, mut batch: Vec<u8>) -> Option<Vec<u8>> {
        self.recv.0.apply_keystream(&mut batch);
        let end = batch.len().checked_sub(8)?;
        let good = checksum(&self.key, self.recv.1, &batch[..end]) == batch[end..];
        self.recv.1 += 1;
        batch.truncate(end);
        good.then_some(batch)
    }
}

/// What a player plays on: the system, how it aims, and the chunks its game asks for.
#[derive(Clone, Copy, Debug)]
pub struct Device {
    /// 1 Android, 2 iOS, 7 Windows, 11 PlayStation, 12 Switch, 13 Xbox
    pub os: i64,
    /// 1 mouse, 2 touch, 3 gamepad
    pub input: u32,
    pub radius: i32,
}

impl Device {
    /// In the proportions of a Brazilian server: more than half on phones.
    pub fn any(rng: &mut StdRng) -> Device {
        match rng.random_range(0..100) {
            0..45 => Device { os: 1, input: 2, radius: rng.random_range(5..=8) },
            45..53 => Device { os: 2, input: 2, radius: rng.random_range(6..=10) },
            53..85 => Device { os: 7, input: 1, radius: rng.random_range(8..=16) },
            85..90 => Device { os: 11, input: 3, radius: 12 },
            90..94 => Device { os: 12, input: 3, radius: 8 },
            _ => Device { os: 13, input: 3, radius: 12 },
        }
    }
}

impl Identity {
    pub fn new(rng: &mut StdRng) -> Identity {
        let key = loop {
            let mut bytes = [0u8; 48];
            rng.fill_bytes(&mut bytes);
            if let Ok(k) = SigningKey::from_slice(&bytes) {
                break k;
            }
        };
        let der = key.verifying_key().to_public_key_der().unwrap();
        Identity { public: STANDARD.encode(der.as_bytes()), key }
    }

    fn sign(&self, payload: &serde_json::Value) -> String {
        let header = serde_json::json!({"alg": "ES384", "x5u": self.public});
        let text = format!("{}.{}", URL_SAFE_NO_PAD.encode(header.to_string()), URL_SAFE_NO_PAD.encode(payload.to_string()));
        let sig: Signature = self.key.sign(text.as_bytes());
        format!("{text}.{}", URL_SAFE_NO_PAD.encode(sig.to_bytes()))
    }

    /// The token of ServerToClientHandshake gives the key of the stream.
    pub fn answer(&self, token: &str) -> Option<Crypt> {
        let part = |i: usize| -> Option<serde_json::Value> {
            serde_json::from_slice(&URL_SAFE_NO_PAD.decode(token.split('.').nth(i)?).ok()?).ok()
        };
        let peer = p384::PublicKey::from_public_key_der(&STANDARD.decode(part(0)?["x5u"].as_str()?).ok()?).ok()?;
        let salt = STANDARD_NO_PAD.decode(part(1)?["salt"].as_str()?.trim_end_matches('=')).ok()?;
        let shared = p384::ecdh::diffie_hellman(self.key.as_nonzero_scalar(), peer.as_affine());
        let mut d = Sha256::new();
        d.update(&salt);
        d.update(shared.raw_secret_bytes());
        let key: [u8; 32] = d.finalize().into();
        let mut iv = [0u8; 16];
        iv[..12].copy_from_slice(&key[..12]);
        iv[15] = 2;
        let stream = || (Aes256Ctr::new(&key.into(), &iv.into()), 0);
        Some(Crypt { key, send: stream(), recv: stream() })
    }

    pub fn login(&self, name: &str, address: &str, device: Device, rng: &mut StdRng) -> Vec<u8> {
        let xuid = (2_535_400_000_000_000u64 + rng.random_range(0..99_999_999_999u64)).to_string();
        // Mojang signs the real one: a server that asks for Xbox accounts does not take this
        let token = {
            let header = URL_SAFE_NO_PAD.encode(r#"{"alg":"RS256","kid":"crowd","typ":"JWT"}"#);
            let claims = serde_json::json!({"xname": name, "xid": xuid, "cpk": self.public, "iss": "crowd", "exp": 4_000_000_000u64});
            format!("{header}.{}.{}", URL_SAFE_NO_PAD.encode(claims.to_string()), URL_SAFE_NO_PAD.encode([7u8; 256]))
        };
        let auth = serde_json::json!({"AuthenticationType": 0, "Certificate": "", "Token": token}).to_string();
        let client = self.sign(&client_data(name, address, device, rng));
        let mut blob = W::new();
        for part in [auth.as_bytes(), client.as_bytes()] {
            blob.u32_le(part.len() as u32);
            blob.bytes(part);
        }
        protocol::packet(protocol::id::LOGIN, |w| {
            w.u32_be(protocol::NEWEST_PROTOCOL);
            w.uvarint(blob.len() as u32);
            w.bytes(&blob.0);
        })
    }
}

/// A person on the usual 64x64 picture (or a larger one): hair, face, shirt, trousers and shoes, with the
/// shading and the noise people draw, so that it also weighs like theirs.
fn pixels(width: usize, height: usize, rng: &mut StdRng) -> Vec<u8> {
    const SKIN: [[u8; 3]; 6] = [[255, 219, 185], [240, 194, 155], [214, 160, 118], [176, 120, 82], [130, 84, 56], [92, 58, 40]];
    const HAIR: [[u8; 3]; 7] = [[28, 22, 20], [62, 40, 26], [110, 70, 36], [196, 154, 84], [150, 48, 28], [60, 90, 190], [190, 70, 160]];
    let skin = SKIN[rng.random_range(0..SKIN.len())];
    let hair = HAIR[rng.random_range(0..HAIR.len())];
    let mut cloth = || -> [u8; 3] { std::array::from_fn(|_| rng.random_range(20..230)) };
    let (shirt, detail, trousers, shoes) = (cloth(), cloth(), cloth().map(|c| c / 2), cloth().map(|c| c / 3));
    let (long, fringe) = (rng.random::<bool>(), rng.random_range(1..4));
    let big = width / 64;
    let mut out = vec![0u8; width * height * 4];
    for y in 0..height {
        for x in 0..width {
            let (u, v) = (x / big, y / big);
            // arms and legs are the same on both sides; the second layer of the skin stays empty
            let c = match (u, v) {
                (8..16, 0..8) => hair,
                (16..24, 0..8) => skin,
                (0..32, 8..16) => match (u, v - 8) {
                    (8..16, r) if r < fringe => hair,
                    (9 | 14, 4) => [245, 245, 245],
                    (10 | 13, 4) => [40, 60, 110],
                    (11 | 12, 6) => skin.map(|c| c / 3 * 2),
                    (8..16, _) => skin,
                    (_, r) if r < 5 => hair,
                    _ => skin,
                },
                (20..36, 16..20) | (16..40, 20..32) => if v == 25 || (27..29).contains(&u) { detail } else { shirt },
                (44..52, 16..20) | (36..44, 48..52) => shirt,
                (40..56, 20..32) => if v < if long { 30 } else { 24 } { shirt } else { skin },
                (32..48, 52..64) => if v < if long { 62 } else { 56 } { shirt } else { skin },
                (4..12, 16..20) | (20..28, 48..52) => trousers,
                (0..16, 20..32) => if v < 29 { trousers } else { shoes },
                (16..32, 52..64) => if v < 61 { trousers } else { shoes },
                _ => continue,
            };
            let shade = rng.random_range(0..4u8) * 5;
            let at = (y * width + x) * 4;
            for i in 0..3 {
                out[at + i] = c[i].saturating_sub(shade);
            }
            out[at + 3] = 255;
        }
    }
    out
}

/// A model with as many cubes as the skins with their own geometry have.
fn geometry(name: &str, cubes: usize, rng: &mut StdRng) -> String {
    let bones: Vec<_> = ["body", "head", "hat", "rightArm", "leftArm", "rightLeg", "leftLeg"]
        .iter()
        .map(|bone| {
            let cubes: Vec<_> = (0..cubes)
                .map(|_| {
                    let mut v = |most: i32| (rng.random_range(-most..most) as f32) / 10.0;
                    serde_json::json!({"origin": [v(40) - 1.0, v(60) + 17.0, v(20) - 0.5], "size": [2, 3, 1], "uv": [20, 20], "inflate": 0.25})
                })
                .collect();
            serde_json::json!({"name": bone, "pivot": [0, 24, 0], "cubes": cubes})
        })
        .collect();
    serde_json::json!({"format_version": "1.12.0", "minecraft:geometry": [{
        "description": {"identifier": name, "texture_width": 64, "texture_height": 64, "visible_bounds_width": 2, "visible_bounds_height": 3, "visible_bounds_offset": [0, 1, 0]},
        "bones": bones}]})
    .to_string()
}

fn uuid(rng: &mut StdRng) -> String {
    let b: [u8; 16] = rng.random();
    let hex: String = b.iter().map(|b| format!("{b:02x}")).collect();
    format!("{}-{}-4{}-a{}-{}", &hex[..8], &hex[8..12], &hex[13..16], &hex[17..20], &hex[20..])
}

fn client_data(name: &str, address: &str, device: Device, rng: &mut StdRng) -> serde_json::Value {
    // the size of the picture, and the cubes of the model of those who bring their own
    let (side, cubes, persona) = match rng.random_range(0..100) {
        0..45 => (64, 0, false),
        45..80 => (128, 0, false),
        80..90 => (128, 12, false),
        _ => (256, 6, true),
    };
    let skin = pixels(side, side, rng);
    let id = format!("{}.Custom{}", uuid(rng), rng.random_range(0..1_000_000_000u64));
    let model = if cubes == 0 { "geometry.humanoid.custom".to_string() } else { format!("geometry.crowd.{}", rng.random::<u32>()) };
    let geometry = if cubes == 0 { String::new() } else { geometry(&model, cubes, rng) };
    let cape = rng.random_range(0..10) < 2;
    let pieces: Vec<_> = (0..if persona { 8 } else { 0 })
        .map(|i| serde_json::json!({"IsDefault": i < 6, "PackId": uuid(rng), "PieceId": uuid(rng), "PieceType": "persona_body", "ProductId": ""}))
        .collect();
    let b64 = |b: &[u8]| STANDARD.encode(b);
    serde_json::json!({
        "AnimatedImageData": [], "ArmSize": if persona { "slim" } else { "wide" },
        "CapeData": if cape { b64(&vec![0x55u8; 64 * 32 * 4]) } else { String::new() },
        "CapeId": if cape { uuid(rng) } else { String::new() },
        "CapeImageHeight": if cape { 32 } else { 0 }, "CapeImageWidth": if cape { 64 } else { 0 }, "CapeOnClassicSkin": false,
        "ClientRandomId": rng.random::<i64>(), "CompatibleWithClientSideChunkGen": false,
        "CurrentInputMode": device.input, "DefaultInputMode": device.input, "DeviceId": uuid(rng).replace('-', ""),
        "DeviceModel": "SM-A155M", "DeviceOS": device.os, "GameVersion": protocol::NEWEST_VERSION, "GuiScale": 0,
        "GraphicsMode": 1, "IsEditorMode": false, "LanguageCode": "pt_BR", "MaxViewDistance": device.radius, "MemoryTier": 4,
        "OverrideSkin": false, "PersonaPieces": pieces, "PersonaSkin": persona, "PieceTintColors": [],
        "PlatformOfflineId": "", "PlatformOnlineId": "", "PlatformType": 0, "PlayFabId": format!("{:016x}", rng.random::<u64>()),
        "PremiumSkin": false, "SelfSignedId": uuid(rng), "ServerAddress": address, "SkinAnimationData": "",
        "SkinColor": "#ffb37b62", "SkinData": b64(&skin), "SkinGeometryData": b64(geometry.as_bytes()),
        "SkinGeometryDataEngineVersion": b64(b"0.0.0"), "SkinId": id, "SkinImageHeight": side, "SkinImageWidth": side,
        "SkinResourcePatch": b64(format!("{{\"geometry\":{{\"default\":\"{model}\"}}}}").as_bytes()),
        "ThirdPartyName": name, "TrustedSkin": true, "UIProfile": u8::from(device.input == 2),
    })
}
