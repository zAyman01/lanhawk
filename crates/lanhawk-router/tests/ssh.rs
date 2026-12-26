//! The SSH adapter against an in-process SSH server.

use lanhawk_core::{RouterCredentials, Secret};
use lanhawk_router::ssh::{Ssh, generate_key};
use lanhawk_router::{Login, RouterAdapter, RouterError};
use russh::keys::{Algorithm, PrivateKey};
use russh::server::{self, Auth, Msg, Session, VerifiedPublicKey};
use russh::{Channel, ChannelId, MethodSet};
use std::net::Ipv4Addr;
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpListener;

const OUTPUT: &str = include_str!("fixtures/openwrt-23.05.txt");
const PASSWORD: &str = "test-only";

#[derive(Clone)]
struct Router {
    /// Public key line accepted for key logins.
    key: Option<String>,
    output: Vec<u8>,
}

impl server::Handler for Router {
    type Error = russh::Error;

    async fn auth_password(&mut self, user: &str, password: &str) -> Result<Auth, Self::Error> {
        Ok(if user == "root" && password == PASSWORD {
            Auth::Accept
        } else {
            Auth::reject()
        })
    }

    async fn auth_publickey(
        &mut self,
        user: &str,
        key: VerifiedPublicKey<'_>,
    ) -> Result<Auth, Self::Error> {
        let known = self.key.as_ref().is_some_and(|line| {
            russh::keys::PublicKey::from_openssh(line)
                .unwrap()
                .key_data()
                == key.public_key.key_data()
        });
        Ok(if user == "root" && known {
            Auth::Accept
        } else {
            Auth::reject()
        })
    }

    async fn channel_open_session(
        &mut self,
        _: Channel<Msg>,
        reply: server::ChannelOpenHandle,
        _: &mut Session,
    ) -> Result<(), Self::Error> {
        reply.accept().await;
        Ok(())
    }

    async fn exec_request(
        &mut self,
        channel: ChannelId,
        command: &[u8],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        assert!(String::from_utf8_lossy(command).contains("nlbw -c json"));
        session.channel_success(channel)?;
        session.data(channel, self.output.clone())?;
        session.exit_status_request(channel, 0)?;
        session.eof(channel)?;
        session.close(channel)
    }
}

fn host_key() -> PrivateKey {
    PrivateKey::random(&mut russh::keys::key::safe_rng(), Algorithm::Ed25519).unwrap()
}

async fn serve(key: Option<String>) -> u16 {
    serve_output(key, OUTPUT.into()).await
}

async fn serve_output(key: Option<String>, output: Vec<u8>) -> u16 {
    let config = Arc::new(server::Config {
        auth_rejection_time: Duration::from_millis(10),
        auth_rejection_time_initial: Some(Duration::ZERO),
        methods: MethodSet::server_supported(),
        keys: vec![host_key()],
        ..server::Config::default()
    });
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        let router = Router { key, output };
        while let Ok((stream, _)) = listener.accept().await {
            let (config, handler) = (config.clone(), router.clone());
            tokio::spawn(async move {
                if let Ok(s) = server::run_stream(config, stream, handler).await {
                    let _ = s.await;
                }
            });
        }
    });
    port
}

fn password_login(port: u16, password: &str, host_key: Option<String>) -> Ssh {
    let credentials = RouterCredentials::SshPassword {
        username: "root".into(),
        password: Secret(password.into()),
        port,
    };
    Ssh::new(
        Ipv4Addr::LOCALHOST,
        Login {
            credentials,
            ssh_key: None,
            host_key,
        },
    )
    .unwrap()
}

#[tokio::test]
async fn password_login_reads_and_pins_the_host_key() {
    let port = serve(None).await;
    let mut a = password_login(port, PASSWORD, None);
    assert_eq!(a.host_key(), None);
    let r = a.poll().await.unwrap();
    assert_eq!(r.model.as_deref(), Some("Linksys WRT3200ACM"));
    assert_eq!(r.traffic.unwrap().len(), 2);
    // Second poll on the same session.
    a.poll().await.unwrap();
    let pinned = a.host_key().unwrap();
    assert!(pinned.starts_with("SHA256:"), "{pinned}");
    password_login(port, PASSWORD, Some(pinned))
        .poll()
        .await
        .unwrap();
}

#[tokio::test]
async fn a_reply_without_end_is_refused() {
    let port = serve_output(None, vec![b'x'; 5 * 1024 * 1024]).await;
    let r = password_login(port, PASSWORD, None).poll().await;
    assert_eq!(r, Err(RouterError::Protocol("reply too large".into())));
}

#[tokio::test]
async fn wrong_password_is_auth_failed() {
    let port = serve(None).await;
    let r = password_login(port, "nope", None).poll().await;
    assert_eq!(r, Err(RouterError::AuthFailed));
}

#[tokio::test]
async fn changed_host_key_is_refused_before_login() {
    let first = serve(None).await;
    let mut a = password_login(first, PASSWORD, None);
    a.poll().await.unwrap();
    let other = serve(None).await;
    let r = password_login(other, PASSWORD, a.host_key()).poll().await;
    assert_eq!(r, Err(RouterError::HostKeyChanged));
}

#[tokio::test]
async fn generated_key_logs_in() {
    let (private, public) = generate_key().unwrap();
    assert!(
        public.starts_with("ssh-ed25519 ") && public.ends_with(" lanhawk"),
        "{public}"
    );
    let port = serve(Some(public)).await;
    let login = |key| Login {
        credentials: RouterCredentials::SshKey {
            username: "root".into(),
            port,
        },
        ssh_key: Some(key),
        host_key: None,
    };
    let mut a = Ssh::new(Ipv4Addr::LOCALHOST, login(private)).unwrap();
    a.poll().await.unwrap();
    let (stranger, _) = generate_key().unwrap();
    let mut b = Ssh::new(Ipv4Addr::LOCALHOST, login(stranger)).unwrap();
    assert_eq!(b.poll().await, Err(RouterError::AuthFailed));
}

#[tokio::test]
async fn closed_port_is_named() {
    // Taken but not listening, so that no other test can open it meanwhile.
    let taken = tokio::net::TcpSocket::new_v4().unwrap();
    taken.bind(([127, 0, 0, 1], 0).into()).unwrap();
    let port = taken.local_addr().unwrap().port();
    let r = password_login(port, PASSWORD, None).poll().await;
    assert_eq!(r, Err(RouterError::Closed(port)));
}
