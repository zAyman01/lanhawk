//! Pipe server: local-only, ACL-restricted, client SID checked, versioned
//! handshake, validated commands, optional live event stream.

use super::security::{SecurityDescriptor, client_identity, current_user_sid, pipe_sddl};
use crate::{
    ClientMsg, Command, IpcError, PROTOCOL_VERSION, Reply, ServerMsg, read_frame, validate,
    write_frame,
};
use lanhawk_core::Event;
use std::io;
use std::os::windows::io::AsRawHandle;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{ReadHalf, WriteHalf};
use tokio::net::windows::named_pipe::{NamedPipeServer, ServerOptions};
use tokio::sync::{broadcast, mpsc, watch};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Security::SECURITY_ATTRIBUTES;

const HELLO_TIMEOUT: Duration = Duration::from_secs(5);
const SYSTEM_SID: &str = "S-1-5-18";
const OUTGOING_QUEUE: usize = 256;

/// Executes commands and supplies the event stream. Called off the async
/// runtime, so implementations may block (e.g. on SQLite).
pub trait Handler: Send + Sync + 'static {
    fn handle(&self, cmd: Command) -> Result<Reply, IpcError>;
    /// Same as `handle`, also passing the connecting client's PID when known.
    fn handle_from(&self, cmd: Command, _client_pid: Option<u32>) -> Result<Reply, IpcError> {
        self.handle(cmd)
    }
    fn subscribe(&self) -> broadcast::Receiver<Event>;
}

/// A bound pipe: the first instance exists, so clients can connect as soon as
/// `bind` returns and no other process can claim the name.
#[derive(Debug)]
pub struct PipeListener {
    name: String,
    allowed_sids: Vec<String>,
    sd: SecurityDescriptor,
    first: NamedPipeServer,
}

pub fn bind(name: &str, allowed_sids: Vec<String>) -> io::Result<PipeListener> {
    let user = allowed_sids
        .iter()
        .find(|s| s.as_str() != SYSTEM_SID)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "no allowed user SID"))?;
    let sd = SecurityDescriptor::from_sddl(&pipe_sddl(user, &current_user_sid()?)?)?;
    let first = create(name, &sd, true)?;
    let mut allowed_sids = allowed_sids;
    if !allowed_sids.iter().any(|s| s == SYSTEM_SID) {
        allowed_sids.push(SYSTEM_SID.to_owned());
    }
    Ok(PipeListener {
        name: name.to_owned(),
        allowed_sids,
        sd,
        first,
    })
}

fn create(name: &str, sd: &SecurityDescriptor, first: bool) -> io::Result<NamedPipeServer> {
    let mut attrs = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: sd.as_ptr(),
        bInheritHandle: false.into(),
    };
    // SAFETY: `attrs` points to a valid descriptor that outlives this call;
    // the OS copies it into the pipe object.
    unsafe {
        ServerOptions::new()
            .first_pipe_instance(first)
            .reject_remote_clients(true)
            .create_with_security_attributes_raw(name, (&raw mut attrs).cast())
    }
}

impl PipeListener {
    /// Accepts clients until `shutdown` becomes true.
    pub async fn run(
        self,
        handler: Arc<dyn Handler>,
        mut shutdown: watch::Receiver<bool>,
    ) -> io::Result<()> {
        let PipeListener {
            name,
            allowed_sids,
            sd,
            first,
        } = self;
        let allowed = Arc::new(allowed_sids);
        let mut server = first;
        loop {
            let r = tokio::select! {
                r = server.connect() => r,
                _ = shutdown.changed() => if *shutdown.borrow() { return Ok(()) } else { continue },
            };
            if let Err(e) = r {
                // E.g. the client left before we accepted it. Keep serving:
                // a dead listener would look like "helper not running".
                tracing::debug!(error = %e, "pipe connect failed; new instance");
                server = create(&name, &sd, false)?;
                continue;
            }
            let connected = std::mem::replace(&mut server, create(&name, &sd, false)?);
            tokio::spawn(serve_client(
                connected,
                allowed.clone(),
                handler.clone(),
                shutdown.clone(),
            ));
        }
    }
}

async fn serve_client(
    pipe: NamedPipeServer,
    allowed: Arc<Vec<String>>,
    handler: Arc<dyn Handler>,
    shutdown: watch::Receiver<bool>,
) {
    let client_pid = match client_identity(HANDLE(pipe.as_raw_handle())) {
        Ok((pid, sid)) if allowed.iter().any(|a| a == &sid) => pid,
        other => {
            tracing::warn!(client = ?other, "rejected pipe client");
            return;
        }
    };
    if let Err(e) = session(pipe, client_pid, handler, shutdown).await {
        tracing::debug!(error = %e, "pipe client disconnected");
    }
}

async fn session(
    pipe: NamedPipeServer,
    client_pid: u32,
    handler: Arc<dyn Handler>,
    mut shutdown: watch::Receiver<bool>,
) -> io::Result<()> {
    let (mut rd, mut wr) = tokio::io::split(pipe);
    let hello = tokio::time::timeout(HELLO_TIMEOUT, read_frame::<_, ClientMsg>(&mut rd))
        .await
        .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "no hello"))??;
    let helper_version = env!("CARGO_PKG_VERSION").to_owned();
    match hello {
        ClientMsg::Hello { protocol, .. } if protocol == PROTOCOL_VERSION => {
            write_frame(&mut wr, &ServerMsg::HelloOk { helper_version }).await?;
        }
        ClientMsg::Hello { .. } => {
            let msg = ServerMsg::VersionMismatch {
                helper_protocol: PROTOCOL_VERSION,
                helper_version,
            };
            return write_frame(&mut wr, &msg).await;
        }
        ClientMsg::Request { .. } => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "request before hello",
            ));
        }
    }

    let (out_tx, out_rx) = mpsc::channel::<ServerMsg>(OUTGOING_QUEUE);
    let mut writer = tokio::spawn(write_loop(wr, out_rx));
    // A failed write (a reply over the frame limit, a broken pipe) ends the
    // session, so the client sees the pipe close instead of waiting forever.
    let result = tokio::select! {
        r = read_loop(&mut rd, client_pid, handler, out_tx) => r,
        w = &mut writer => w.unwrap_or_else(|e| Err(io::Error::other(e))),
        _ = shutdown.changed() => Ok(()),
    };
    writer.abort();
    result
}

async fn write_loop(
    mut wr: WriteHalf<NamedPipeServer>,
    mut rx: mpsc::Receiver<ServerMsg>,
) -> io::Result<()> {
    while let Some(msg) = rx.recv().await {
        write_frame(&mut wr, &msg).await?;
    }
    Ok(())
}

async fn read_loop(
    rd: &mut ReadHalf<NamedPipeServer>,
    client_pid: u32,
    handler: Arc<dyn Handler>,
    out: mpsc::Sender<ServerMsg>,
) -> io::Result<()> {
    let mut forwarding: Option<tokio::task::JoinHandle<()>> = None;
    let closed = || io::Error::new(io::ErrorKind::BrokenPipe, "writer closed");
    let result = loop {
        let msg = match read_frame::<_, ClientMsg>(rd).await {
            Ok(m) => m,
            Err(e) => break Err(e),
        };
        let ClientMsg::Request { id, command } = msg else {
            break Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "unexpected hello",
            ));
        };
        let result = match validate(command) {
            Err(e) => Err(e),
            Ok(Command::Subscribe) => {
                if forwarding.is_none() {
                    forwarding = Some(tokio::spawn(forward_events(
                        handler.subscribe(),
                        out.clone(),
                    )));
                }
                Ok(Reply::Ok)
            }
            Ok(cmd) => {
                let h = handler.clone();
                tokio::task::spawn_blocking(move || h.handle_from(cmd, Some(client_pid)))
                    .await
                    .unwrap_or(Err(IpcError::Internal))
            }
        };
        if out.send(ServerMsg::Response { id, result }).await.is_err() {
            break Err(closed());
        }
    };
    if let Some(f) = forwarding {
        f.abort();
    }
    result
}

async fn forward_events(mut rx: broadcast::Receiver<Event>, out: mpsc::Sender<ServerMsg>) {
    loop {
        let msg = match rx.recv().await {
            Ok(e) => ServerMsg::Event(e),
            Err(broadcast::error::RecvError::Lagged(_)) => ServerMsg::Resync,
            Err(broadcast::error::RecvError::Closed) => return,
        };
        if out.send(msg).await.is_err() {
            return;
        }
    }
}
