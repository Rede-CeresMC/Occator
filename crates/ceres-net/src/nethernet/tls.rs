//! HTTPS on the signalling port. With a certificate the game trusts the server by it and never asks
//! the player to confirm the server's key (over plain HTTP it does, the first time).
//!
//! The certificate is read again when its file changes, so a renewal (every few weeks with Let's
//! Encrypt) needs no restart.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};
use tokio_rustls::TlsAcceptor;
use tokio_rustls::rustls::ServerConfig;
use tokio_rustls::rustls::pki_types::pem::PemObject;
use tokio_rustls::rustls::pki_types::{CertificateDer, PrivateKeyDer};

const LOOK_AGAIN: Duration = Duration::from_secs(60);

pub struct Tls {
    cert: PathBuf,
    key: PathBuf,
    now: Mutex<Loaded>,
}

struct Loaded {
    acceptor: TlsAcceptor,
    changed: Option<SystemTime>,
    looked: Instant,
}

impl Tls {
    /// `cert`: the whole chain, `key`: its private key, both PEM.
    pub fn load(cert: &Path, key: &Path) -> Result<Tls, String> {
        let now = Loaded { acceptor: read(cert, key)?, changed: changed(cert, key), looked: Instant::now() };
        Ok(Tls { cert: cert.into(), key: key.into(), now: Mutex::new(now) })
    }

    pub fn acceptor(&self) -> TlsAcceptor {
        let mut now = self.now.lock().unwrap();
        if now.looked.elapsed() >= LOOK_AGAIN {
            self.look(&mut now);
        }
        now.acceptor.clone()
    }

    fn look(&self, now: &mut Loaded) {
        now.looked = Instant::now();
        let changed = changed(&self.cert, &self.key);
        if changed == now.changed {
            return;
        }
        // half written (the certificate is new, the key still old): the one in use stays, and it is tried again
        match read(&self.cert, &self.key) {
            Ok(acceptor) => {
                now.acceptor = acceptor;
                now.changed = changed;
                crate::log("[NetherNet] new certificate loaded");
            }
            Err(e) => crate::log(&format!("[NetherNet] the new certificate was not loaded: {e}")),
        }
    }
}

fn changed(cert: &Path, key: &Path) -> Option<SystemTime> {
    let of = |p: &Path| std::fs::metadata(p).and_then(|m| m.modified()).ok();
    of(cert).max(of(key))
}

fn read(cert: &Path, key: &Path) -> Result<TlsAcceptor, String> {
    let chain: Vec<CertificateDer> = CertificateDer::pem_file_iter(cert)
        .and_then(|all| all.collect())
        .map_err(|e| format!("{}: {e}", cert.display()))?;
    if chain.is_empty() {
        return Err(format!("{}: no certificate in it", cert.display()));
    }
    let key = PrivateKeyDer::from_pem_file(key).map_err(|e| format!("{}: {e}", key.display()))?;
    let provider = Arc::new(tokio_rustls::rustls::crypto::ring::default_provider());
    let mut config = ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .and_then(|b| b.with_no_client_auth().with_single_cert(chain, key))
        .map_err(|e| e.to_string())?;
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    Ok(TlsAcceptor::from(Arc::new(config)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(dir: &Path, name: &str) {
        let made = rcgen::generate_simple_self_signed(vec![name.to_string()]).unwrap();
        std::fs::write(dir.join("cert.pem"), made.cert.pem()).unwrap();
        std::fs::write(dir.join("key.pem"), made.signing_key.serialize_pem()).unwrap();
    }

    #[test]
    fn a_renewed_certificate_is_taken_and_a_broken_one_is_not() {
        let dir = std::env::temp_dir().join(format!("ceres-tls-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        write(&dir, "one.example");
        let (cert, key) = (dir.join("cert.pem"), dir.join("key.pem"));
        let tls = Tls::load(&cert, &key).unwrap();
        let config = |tls: &Tls| Arc::as_ptr(tls.now.lock().unwrap().acceptor.config()) as usize;
        let first = config(&tls);
        let later = |n: u64| {
            let f = std::fs::File::options().append(true).open(&cert).unwrap();
            f.set_modified(SystemTime::now() + Duration::from_secs(n)).unwrap();
        };

        tls.look(&mut tls.now.lock().unwrap());
        assert_eq!(config(&tls), first, "nothing changed");

        std::fs::write(&cert, "half a file").unwrap();
        later(10);
        tls.look(&mut tls.now.lock().unwrap());
        assert_eq!(config(&tls), first, "the one in use stays");

        write(&dir, "two.example");
        later(20);
        tls.look(&mut tls.now.lock().unwrap());
        assert_ne!(config(&tls), first, "the new one is in use");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
