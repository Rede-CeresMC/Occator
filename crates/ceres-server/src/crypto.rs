//! Bedrock login encryption: the ECDH handshake (ServerToClientHandshake) and the AES-256-CTR
//! batch stream that follows it.
//!
//! Completing the handshake is what proves the player holds the key the Xbox Live token vouches
//! for: without it a captured login (token + client data) could be replayed by anyone.
//!
//! Format checked against cinnabar-mc/axolotl-stack (jolyne `proto/crypto.rs` and
//! `proto/handshake.rs`, MIT):
//! - key = SHA-256(salt || ECDH(server secret, client cpk)), IV = key[0..12] + [0, 0, 0, 2]
//! - every batch after the 0xfe prefix (compression byte included) is encrypted, with the first
//!   8 bytes of SHA-256(counter as u64 LE || plaintext || key) appended before encrypting
//! - the AES stream and the counter never reset between batches; one stream per direction.

use aes::Aes256;
use base64::Engine;
use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD, URL_SAFE_NO_PAD};
use ctr::cipher::{KeyIvInit, StreamCipher};
use p384::ecdsa::{Signature, SigningKey, signature::Signer};
use p384::pkcs8::{DecodePublicKey, EncodePublicKey};
use sha2::{Digest, Sha256};
use std::sync::{Arc, Mutex};

type Aes256Ctr = ctr::Ctr32BE<Aes256>;
const CHECKSUM_LEN: usize = 8;

/// One direction of the encrypted batch stream.
pub struct BatchCipher {
    cipher: Aes256Ctr,
    key: [u8; 32],
    counter: u64,
    /// a checksum failed (or the stream ran out): the connection must close
    broken: bool,
}

impl BatchCipher {
    fn new(key: [u8; 32]) -> Self {
        Self::with_iv(key, key[..12].try_into().unwrap())
    }

    fn with_iv(key: [u8; 32], iv12: [u8; 12]) -> Self {
        let mut iv = [0u8; 16];
        iv[..12].copy_from_slice(&iv12);
        iv[15] = 2;
        BatchCipher { cipher: Aes256Ctr::new(&key.into(), &iv.into()), key, counter: 0, broken: false }
    }

    fn checksum(&self, counter: u64, plain: &[u8]) -> [u8; 32] {
        let mut d = Sha256::new();
        d.update(counter.to_le_bytes());
        d.update(plain);
        d.update(self.key);
        d.finalize().into()
    }

    /// Encrypts one outgoing batch (the bytes after the 0xfe prefix).
    pub fn encrypt(&mut self, batch: &[u8]) -> Result<Vec<u8>, String> {
        if self.broken {
            return Err("encryption stream closed".into());
        }
        let sum = self.checksum(self.counter, batch);
        self.counter = self.counter.wrapping_add(1);
        let mut out = Vec::with_capacity(batch.len() + CHECKSUM_LEN);
        out.extend_from_slice(batch);
        out.extend_from_slice(&sum[..CHECKSUM_LEN]);
        if self.cipher.try_apply_keystream(&mut out).is_err() {
            self.broken = true;
            return Err("encryption stream exhausted".into());
        }
        Ok(out)
    }

    /// Decrypts one incoming batch and checks its checksum.
    pub fn decrypt(&mut self, payload: &[u8]) -> Result<Vec<u8>, String> {
        if self.broken {
            return Err("encryption stream closed".into());
        }
        if payload.len() < CHECKSUM_LEN {
            self.broken = true;
            return Err("encrypted batch too short".into());
        }
        let mut buf = payload.to_vec();
        if self.cipher.try_apply_keystream(&mut buf).is_err() {
            self.broken = true;
            return Err("encryption stream exhausted".into());
        }
        let split = buf.len() - CHECKSUM_LEN;
        let ours = self.checksum(self.counter, &buf[..split]);
        self.counter = self.counter.wrapping_add(1);
        // no early exit on the first different byte
        let diff = buf[split..].iter().zip(&ours[..CHECKSUM_LEN]).fold(0u8, |acc, (a, b)| acc | (a ^ b));
        if diff != 0 {
            self.broken = true;
            return Err("bad batch checksum".into());
        }
        buf.truncate(split);
        Ok(buf)
    }
}

/// Both directions of one player's encrypted connection.
pub struct Ciphers {
    /// used by the network threads, one batch after the other
    pub send: Arc<Mutex<BatchCipher>>,
    pub recv: BatchCipher,
}

/// The server's handshake key, made once at startup.
pub struct ServerKey {
    key: SigningKey,
    /// base64 DER of the public key (the JWT's `x5u`)
    x5u: String,
}

impl ServerKey {
    pub fn generate() -> Self {
        let key = loop {
            let bytes: [u8; 48] = rand::random();
            if let Ok(k) = SigningKey::from_slice(&bytes) {
                break k;
            }
        };
        let der = key.verifying_key().to_public_key_der().expect("encode public key");
        ServerKey { x5u: STANDARD.encode(der.as_bytes()), key }
    }

    /// Starts the handshake with a client whose identity key is `cpk` (base64 DER, from the
    /// verified token). Returns the token for ServerToClientHandshake and the ciphers to switch
    /// to right after sending it.
    pub fn handshake(&self, cpk: &str) -> Result<(String, Ciphers), String> {
        let der = STANDARD.decode(cpk).map_err(|_| "bad client key encoding")?;
        let client = p384::PublicKey::from_public_key_der(&der).map_err(|_| "bad client public key")?;
        let salt: [u8; 16] = rand::random();

        let header = serde_json::json!({ "alg": "ES384", "x5u": self.x5u });
        let claims = serde_json::json!({ "salt": STANDARD_NO_PAD.encode(salt) });
        let h = URL_SAFE_NO_PAD.encode(header.to_string());
        let c = URL_SAFE_NO_PAD.encode(claims.to_string());
        let sig: Signature = self.key.sign(format!("{h}.{c}").as_bytes());
        let token = format!("{h}.{c}.{}", URL_SAFE_NO_PAD.encode(sig.to_bytes()));

        let key = derive_key(&self.key, &client, &salt);
        Ok((token, Ciphers { send: Arc::new(Mutex::new(BatchCipher::new(key))), recv: BatchCipher::new(key) }))
    }
}

fn derive_key(secret: &SigningKey, peer: &p384::PublicKey, salt: &[u8]) -> [u8; 32] {
    let shared = p384::ecdh::diffie_hellman(secret.as_nonzero_scalar(), peer.as_affine());
    let mut d = Sha256::new();
    d.update(salt);
    d.update(shared.raw_secret_bytes());
    d.finalize().into()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Same vector as jolyne's `derive_key_matches_an_independent_vector`.
    #[test]
    fn derive_key_matches_jolyne() {
        let ours = SigningKey::from_slice(&[1; 48]).unwrap();
        let peer = p384::SecretKey::from_slice(&[2; 48]).unwrap().public_key();
        let salt: Vec<u8> = (0..16).collect();
        let key = derive_key(&ours, &peer, &salt);
        let expected: [u8; 32] = [
            0x33, 0x4f, 0xf0, 0xb5, 0xe3, 0xd2, 0xbc, 0x0e, 0xe8, 0xbd, 0x68, 0x9c, 0x59, 0x94, 0x0d, 0xf9, 0xb6,
            0xa4, 0x7a, 0xd3, 0xfd, 0x83, 0xf2, 0x52, 0xcf, 0x1e, 0x46, 0x05, 0xcc, 0x1a, 0xbb, 0x60,
        ];
        assert_eq!(key, expected);
    }

    /// jolyne's `independent_vectors_cross_parallel_cache_boundaries` (Node/OpenSSL AES-256-CTR):
    /// SHA-256 of 0xfe + the encrypted batch, one continuous stream.
    #[test]
    fn matches_openssl_vectors() {
        let mut send = BatchCipher::with_iv([0x42; 32], [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12]);
        for (len, expected) in [
            (127, "7db18ae72567b7c6c6ff5ab2fd4b05bd6e897eca092fa957f4923f3ecddb6756"),
            (1, "43dbfe30e3cf3daa173b0a03ba7330caf0fe486f77c0702b2c36c4619948367c"),
            (129, "fa351c3a48276a107a64eab31a003555263413c865a65b83f21784c55bb6afbb"),
            (479, "e986be4964c93395834decce6d0367b80b01e8cf12590c776a4b6d4f396a1646"),
            (1, "d245097ad5f409da6370a5733228d13b6974778dc22a22b0ff2a3bb9a9b0b958"),
            (481, "89e6ddbc5bfe37bedaa983997a4382951261fa3cf8e82a3551df9f8e90602a7b"),
        ] {
            let plain: Vec<u8> = (0..len).map(|i| i as u8).collect();
            let mut framed = vec![0xfe];
            framed.extend(send.encrypt(&plain).unwrap());
            let hex: String = Sha256::digest(&framed).iter().map(|b| format!("{b:02x}")).collect();
            assert_eq!(hex, expected, "batch of {len} bytes");
        }
    }

    #[test]
    fn round_trip_and_tamper() {
        let mut a = BatchCipher::new([0x42; 32]);
        let mut b = BatchCipher::new([0x42; 32]);
        for len in [1usize, 15, 16, 17, 300, 4000] {
            let plain: Vec<u8> = (0..len).map(|i| i as u8).collect();
            let enc = a.encrypt(&plain).unwrap();
            assert_eq!(enc.len(), len + CHECKSUM_LEN);
            assert_eq!(b.decrypt(&enc).unwrap(), plain);
        }
        let mut enc = a.encrypt(b"hello").unwrap();
        enc[0] ^= 1;
        assert!(b.decrypt(&enc).is_err());
        assert!(b.decrypt(&a.encrypt(b"after").unwrap()).is_err(), "a broken stream stays broken");
    }

    #[test]
    fn handshake_token_is_signed_and_carries_salt() {
        use p384::ecdsa::{VerifyingKey, signature::Verifier};
        let server = ServerKey::generate();
        let client = SigningKey::from_slice(&[7; 48]).unwrap();
        let cpk = STANDARD.encode(client.verifying_key().to_public_key_der().unwrap().as_bytes());
        let (token, mut ciphers) = server.handshake(&cpk).unwrap();
        let parts: Vec<&str> = token.split('.').collect();
        let header: serde_json::Value = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(parts[0]).unwrap()).unwrap();
        let claims: serde_json::Value = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(parts[1]).unwrap()).unwrap();
        let spk = VerifyingKey::from_public_key_der(&STANDARD.decode(header["x5u"].as_str().unwrap()).unwrap()).unwrap();
        let sig = Signature::from_slice(&URL_SAFE_NO_PAD.decode(parts[2]).unwrap()).unwrap();
        spk.verify(format!("{}.{}", parts[0], parts[1]).as_bytes(), &sig).unwrap();
        // the client derives the same key from the server's public key and the salt
        let salt = STANDARD_NO_PAD.decode(claims["salt"].as_str().unwrap()).unwrap();
        let key = derive_key(&client, &p384::PublicKey::from(spk), &salt);
        let mut client_send = BatchCipher::new(key);
        assert_eq!(ciphers.recv.decrypt(&client_send.encrypt(b"\xff\x01\x04").unwrap()).unwrap(), b"\xff\x01\x04");
    }
}
