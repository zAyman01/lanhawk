#![cfg(windows)]

use lanhawk_core::*;
use lanhawk_ipc::win::{ClientError, Handler, PipeClient, bind, current_user_sid};
use lanhawk_ipc::{
    ClientMsg, Command, IpcError, PROTOCOL_VERSION, Reply, ServerMsg, read_frame, write_frame,
};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;
use tokio::net::windows::named_pipe::ClientOptions;
use tokio::sync::{broadcast, watch};

static COUNTER: AtomicU32 = AtomicU32::new(0);

fn pipe_name() -> String {
    format!(
        r"\\.\pipe\lanhawk-test-{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    )
}

fn device(id: i64) -> Device {
    Device {
        id: DeviceId(id),
        mac: Mac([0, 1, 2, 3, 4, id as u8]),
        private_mac: false,
        ip: None,
        hostname: None,
        vendor: None,
        device_type: DeviceType::Unknown,
        type_by_user: false,
        first_seen: Timestamp(0),
        last_seen: Timestamp(0),
        online: true,
        label: None,
        pinned: false,
        trusted: false,
        merged_into: None,
    }
}

struct Fake {
    events: broadcast::Sender<Event>,
}

impl Handler for Fake {
    fn handle(&self, cmd: Command) -> Result<Reply, IpcError> {
        match cmd {
            Command::ListDevices => Ok(Reply::Devices(vec![device(1), device(2)])),
            // A reply over the 1 MiB frame limit.
            Command::DevicePresence { .. } => Ok(Reply::Presence(
                (0..200_000).map(|t| (Timestamp(t), None)).collect(),
            )),
            // Stands in for a helper that stalls on a request.
            Command::UnshownAlerts => {
                std::thread::sleep(Duration::from_secs(3));
                Ok(Reply::Alerts(vec![]))
            }
            Command::SetLabel { id, label } => Ok(Reply::Device(Device {
                label,
                ..device(id.0)
            })),
            _ => Err(IpcError::Internal),
        }
    }

    fn subscribe(&self) -> broadcast::Receiver<Event> {
        self.events.subscribe()
    }
}

struct Server {
    name: String,
    events: broadcast::Sender<Event>,
    _stop: watch::Sender<bool>,
}

fn start(allowed: Vec<String>) -> Server {
    let name = pipe_name();
    let (events, _) = broadcast::channel(16);
    let (stop, stop_rx) = watch::channel(false);
    let listener = bind(&name, allowed).unwrap();
    let handler = Arc::new(Fake {
        events: events.clone(),
    });
    tokio::spawn(listener.run(handler, stop_rx));
    Server {
        name,
        events,
        _stop: stop,
    }
}

fn me() -> Vec<String> {
    vec![current_user_sid().unwrap()]
}

#[tokio::test(flavor = "multi_thread")]
async fn hello_and_list_devices() {
    let s = start(me());
    let c = PipeClient::connect(&s.name, "test").await.unwrap();
    assert_eq!(c.helper_version(), env!("CARGO_PKG_VERSION"));
    match c.request(Command::ListDevices).await.unwrap() {
        Reply::Devices(d) => assert_eq!(d.len(), 2),
        other => panic!("{other:?}"),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn version_mismatch_reported() {
    let s = start(me());
    let mut raw = ClientOptions::new().open(&s.name).unwrap();
    write_frame(
        &mut raw,
        &ClientMsg::Hello {
            protocol: 99,
            app_version: "x".into(),
        },
    )
    .await
    .unwrap();
    let reply: ServerMsg = read_frame(&mut raw).await.unwrap();
    assert_eq!(
        reply,
        ServerMsg::VersionMismatch {
            helper_protocol: PROTOCOL_VERSION,
            helper_version: env!("CARGO_PKG_VERSION").into()
        }
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn no_hello_times_out() {
    let s = start(me());
    let mut raw = ClientOptions::new().open(&s.name).unwrap();
    let r =
        tokio::time::timeout(Duration::from_secs(7), read_frame::<_, ServerMsg>(&mut raw)).await;
    assert!(
        matches!(r, Ok(Err(_))),
        "server should close the pipe, got {r:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn wrong_sid_rejected() {
    let s = start(vec!["S-1-5-21-1-2-3-1000".into()]);
    let r = PipeClient::connect(&s.name, "test").await;
    assert!(r.is_err(), "connection must not be accepted");
}

#[tokio::test(flavor = "multi_thread")]
async fn events_forwarded_after_subscribe() {
    let s = start(me());
    let c = PipeClient::connect(&s.name, "test").await.unwrap();
    let mut rx = c.events();
    assert_eq!(c.request(Command::Subscribe).await.unwrap(), Reply::Ok);
    let ev = Event::DeviceLost {
        id: DeviceId(1),
        at: Timestamp(5),
    };
    s.events.send(ev.clone()).unwrap();
    let got = tokio::time::timeout(Duration::from_secs(2), rx.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(got, ServerMsg::Event(ev));
}

#[tokio::test(flavor = "multi_thread")]
async fn invalid_command_returns_error() {
    let s = start(me());
    let c = PipeClient::connect(&s.name, "test").await.unwrap();
    let r = c
        .request(Command::SetLabel {
            id: DeviceId(1),
            label: Some("x".repeat(65)),
        })
        .await;
    assert!(
        matches!(r, Err(ClientError::Ipc(IpcError::Invalid(_)))),
        "{r:?}"
    );
    // Normalized label reaches the handler trimmed.
    let r = c
        .request(Command::SetLabel {
            id: DeviceId(1),
            label: Some(" tv ".into()),
        })
        .await
        .unwrap();
    assert!(matches!(r, Reply::Device(d) if d.label.as_deref() == Some("tv")));
}

#[tokio::test(flavor = "multi_thread")]
async fn missing_pipe_is_not_running() {
    let r = PipeClient::connect(&pipe_name(), "test").await;
    assert!(matches!(r, Err(ClientError::NotRunning)), "{r:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn several_clients_served() {
    let s = start(me());
    let a = PipeClient::connect(&s.name, "test").await.unwrap();
    let b = PipeClient::connect(&s.name, "test").await.unwrap();
    assert!(a.request(Command::ListDevices).await.is_ok());
    assert!(b.request(Command::ListDevices).await.is_ok());
}

#[tokio::test(flavor = "multi_thread")]
async fn second_server_on_same_name_fails() {
    let name = pipe_name();
    let _first = bind(&name, me()).unwrap();
    assert!(
        bind(&name, me()).is_err(),
        "first_pipe_instance must block squatting"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn abrupt_clients_do_not_kill_listener() {
    let s = start(me());
    // Open and drop immediately, racing the server's next ConnectNamedPipe.
    let mut storm = Vec::new();
    for _ in 0..8 {
        let name = s.name.clone();
        storm.push(std::thread::spawn(move || {
            for _ in 0..2000 {
                // Plain std open/close: no runtime, as tight as possible.
                let _ = std::fs::OpenOptions::new()
                    .read(true)
                    .write(true)
                    .open(&name);
            }
        }));
    }
    for t in storm {
        t.join().unwrap();
    }
    tokio::time::sleep(Duration::from_millis(200)).await;
    let c = PipeClient::connect(&s.name, "test")
        .await
        .expect("listener alive");
    assert!(matches!(
        c.request(Command::ListDevices).await.unwrap(),
        Reply::Devices(_)
    ));
}

#[tokio::test(flavor = "multi_thread")]
async fn stalled_request_times_out() {
    let s = start(me());
    let mut c = PipeClient::connect(&s.name, "test").await.unwrap();
    c.set_request_timeout(Duration::from_millis(200));
    let started = std::time::Instant::now();
    let r = c.request(Command::UnshownAlerts).await;
    assert!(matches!(r, Err(ClientError::Timeout)), "{r:?}");
    assert!(started.elapsed() < Duration::from_secs(2));
}

#[tokio::test(flavor = "multi_thread")]
async fn oversized_reply_closes_connection() {
    let s = start(me());
    let mut c = PipeClient::connect(&s.name, "test").await.unwrap();
    c.set_request_timeout(Duration::from_secs(10));
    let cmd = Command::DevicePresence {
        id: DeviceId(1),
        from: Timestamp(0),
        to: Timestamp(1),
    };
    let r = c.request(cmd).await;
    assert!(matches!(r, Err(ClientError::Closed)), "{r:?}");
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires an installed and running lanhawk-helper service"]
async fn live_service_connects() {
    let c = PipeClient::connect(lanhawk_ipc::win::PIPE_NAME, env!("CARGO_PKG_VERSION"))
        .await
        .expect("should connect to installed LocalSystem helper");
    assert_eq!(c.helper_version(), env!("CARGO_PKG_VERSION"));
}
