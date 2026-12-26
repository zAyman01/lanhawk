//! One SSH session to the router, kept open between polls. The host key is
//! pinned at the first login.

use crate::RouterError;
use crate::net::{down, refused};
use lanhawk_core::Secret;
use russh::ChannelMsg;
use russh::client::{self, Handle};
use russh::keys::ssh_key::LineEnding;
use russh::keys::{Algorithm, HashAlg, PrivateKey, PrivateKeyWithHashAlg, PublicKeyOrCertificate};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::time::timeout;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(8);
const RUN_TIMEOUT: Duration = Duration::from_secs(12);
const MAX_OUTPUT: usize = 4 * 1024 * 1024;
const KEY_COMMENT: &str = "lanhawk";

pub enum Auth {
    Password(Secret),
    Key(Arc<PrivateKey>),
}

impl std::fmt::Debug for Auth {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Auth::Password(_) => "Password",
            Auth::Key(_) => "Key",
        })
    }
}

impl Auth {
    pub fn key(openssh: &str) -> Result<Auth, RouterError> {
        PrivateKey::from_openssh(openssh)
            .map(|k| Auth::Key(Arc::new(k)))
            .map_err(|_| RouterError::NeedsLogin)
    }
}

/// A new Ed25519 key: (OpenSSH private key, public key line for the router).
pub fn generate_key() -> Result<(Secret, String), RouterError> {
    let fail = |e: russh::keys::ssh_key::Error| RouterError::Protocol(e.to_string());
    let mut key =
        PrivateKey::random(&mut russh::keys::key::safe_rng(), Algorithm::Ed25519).map_err(fail)?;
    key.set_comment(KEY_COMMENT);
    let public = key.public_key().to_openssh().map_err(fail)?;
    let private = key.to_openssh(LineEnding::LF).map_err(fail)?;
    Ok((Secret(private.to_string()), public))
}

/// What the handshake saw; shared with the russh handler.
#[derive(Debug, Default)]
struct HostKey {
    pinned: Option<String>,
    refused: bool,
}

struct Client(Arc<Mutex<HostKey>>);

impl client::Handler for Client {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        key: &PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        let mut h = self.0.lock().unwrap_or_else(|p| p.into_inner());
        let ok = match key {
            PublicKeyOrCertificate::PublicKey { key, .. } => {
                let seen = key.fingerprint(HashAlg::Sha256).to_string();
                *h.pinned.get_or_insert_with(|| seen.clone()) == seen
            }
            PublicKeyOrCertificate::Certificate(_) => false,
        };
        h.refused = !ok;
        Ok(ok)
    }
}

pub struct Session {
    addr: SocketAddr,
    username: String,
    auth: Auth,
    host: Arc<Mutex<HostKey>>,
    handle: Option<Handle<Client>>,
}

impl std::fmt::Debug for Session {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Session")
            .field("addr", &self.addr)
            .field("username", &self.username)
            .field("auth", &self.auth)
            .finish_non_exhaustive()
    }
}

impl Session {
    pub fn new(addr: SocketAddr, username: String, auth: Auth, pinned: Option<String>) -> Session {
        Session {
            addr,
            username,
            auth,
            host: Arc::new(Mutex::new(HostKey {
                pinned,
                refused: false,
            })),
            handle: None,
        }
    }

    pub fn host_key(&self) -> Option<String> {
        self.host
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .pinned
            .clone()
    }

    async fn connect(&self) -> Result<Handle<Client>, RouterError> {
        let config = Arc::new(client::Config {
            keepalive_interval: Some(Duration::from_secs(30)),
            keepalive_max: 3,
            ..client::Config::default()
        });
        let mut handle = client::connect(config, self.addr, Client(self.host.clone()))
            .await
            .map_err(|e| {
                if self.host.lock().unwrap_or_else(|p| p.into_inner()).refused {
                    RouterError::HostKeyChanged
                } else if let russh::Error::IO(e) = &e {
                    refused(e, self.addr.port())
                } else {
                    down(e)
                }
            })?;
        let user = self.username.clone();
        let result = match &self.auth {
            Auth::Password(p) => handle.authenticate_password(user, p.0.clone()).await,
            Auth::Key(k) => {
                let key = PrivateKeyWithHashAlg::new(k.clone(), None);
                handle.authenticate_publickey(user, key).await
            }
        }
        .map_err(down)?;
        if result.success() {
            Ok(handle)
        } else {
            Err(RouterError::AuthFailed)
        }
    }

    /// Runs a fixed command and returns its standard output.
    pub async fn run(&mut self, command: &str) -> Result<String, RouterError> {
        let handle = match self.handle.take().filter(|h| !h.is_closed()) {
            Some(h) => h,
            None => timeout(CONNECT_TIMEOUT, self.connect())
                .await
                .map_err(|_| down("timed out"))??,
        };
        // On any failure the session is dropped and the next poll reconnects.
        let out = timeout(RUN_TIMEOUT, exec(&handle, command))
            .await
            .map_err(|_| down("timed out"))??;
        self.handle = Some(handle);
        Ok(out)
    }
}

async fn exec(handle: &Handle<Client>, command: &str) -> Result<String, RouterError> {
    let mut channel = handle.channel_open_session().await.map_err(down)?;
    channel.exec(true, command).await.map_err(down)?;
    let mut out = Vec::new();
    while let Some(msg) = channel.wait().await {
        if let ChannelMsg::Data { data } = msg {
            if out.len() + data.len() > MAX_OUTPUT {
                return Err(RouterError::Protocol("reply too large".into()));
            }
            out.extend_from_slice(&data);
        }
    }
    Ok(String::from_utf8_lossy(&out).into_owned())
}
