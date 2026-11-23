//! Pipe client used by the app.

use crate::{
    ClientMsg, Command, IpcError, PROTOCOL_VERSION, Reply, ServerMsg, read_frame, write_frame,
};
use std::collections::HashMap;
use std::io;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{ReadHalf, WriteHalf};
use tokio::net::windows::named_pipe::{ClientOptions, NamedPipeClient};
use tokio::sync::{broadcast, oneshot};

const ERROR_FILE_NOT_FOUND: i32 = 2;
const ERROR_PIPE_BUSY: i32 = 231;
const BUSY_RETRY_FOR: Duration = Duration::from_secs(2);
const HELLO_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, thiserror::Error)]
pub enum ClientError {
    #[error("the Lanhawk helper is not running")]
    NotRunning,
    #[error("helper speaks protocol {helper_protocol} (version {helper_version})")]
    VersionMismatch {
        helper_protocol: u32,
        helper_version: String,
    },
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error(transparent)]
    Ipc(#[from] IpcError),
    #[error("connection to the helper closed")]
    Closed,
}

type Pending = Arc<Mutex<Option<HashMap<u64, oneshot::Sender<Result<Reply, IpcError>>>>>>;

#[derive(Debug)]
pub struct PipeClient {
    writer: tokio::sync::Mutex<WriteHalf<NamedPipeClient>>,
    pending: Pending,
    next_id: AtomicU64,
    events: broadcast::Sender<ServerMsg>,
    helper_version: String,
    reader: tokio::task::JoinHandle<()>,
}

impl Drop for PipeClient {
    fn drop(&mut self) {
        self.reader.abort();
    }
}

impl PipeClient {
    pub async fn connect(name: &str, app_version: &str) -> Result<PipeClient, ClientError> {
        let pipe = open(name).await?;
        let (mut rd, mut wr) = tokio::io::split(pipe);
        let hello = ClientMsg::Hello {
            protocol: PROTOCOL_VERSION,
            app_version: app_version.to_owned(),
        };
        write_frame(&mut wr, &hello).await?;
        let reply = tokio::time::timeout(HELLO_TIMEOUT, read_frame::<_, ServerMsg>(&mut rd))
            .await
            .map_err(|_| ClientError::Closed)?
            .map_err(|e| match e.kind() {
                io::ErrorKind::UnexpectedEof | io::ErrorKind::BrokenPipe => ClientError::Closed,
                _ => ClientError::Io(e),
            })?;
        let helper_version = match reply {
            ServerMsg::HelloOk { helper_version } => helper_version,
            ServerMsg::VersionMismatch {
                helper_protocol,
                helper_version,
            } => {
                return Err(ClientError::VersionMismatch {
                    helper_protocol,
                    helper_version,
                });
            }
            _ => return Err(ClientError::Closed),
        };
        let pending: Pending = Arc::new(Mutex::new(Some(HashMap::new())));
        let (events, _) = broadcast::channel(1024);
        let reader = tokio::spawn(read_loop(rd, pending.clone(), events.clone()));
        Ok(PipeClient {
            writer: tokio::sync::Mutex::new(wr),
            pending,
            next_id: AtomicU64::new(1),
            events,
            helper_version,
            reader,
        })
    }

    pub fn helper_version(&self) -> &str {
        &self.helper_version
    }

    /// Live `Event` and `Resync` messages (after `Command::Subscribe`).
    pub fn events(&self) -> broadcast::Receiver<ServerMsg> {
        self.events.subscribe()
    }

    /// True once the connection has dropped.
    pub fn is_closed(&self) -> bool {
        self.reader.is_finished()
    }

    pub async fn request(&self, command: Command) -> Result<Reply, ClientError> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        {
            let mut p = self.pending.lock().expect("pending lock");
            p.as_mut().ok_or(ClientError::Closed)?.insert(id, tx);
        }
        let msg = ClientMsg::Request { id, command };
        if let Err(e) = write_frame(&mut *self.writer.lock().await, &msg).await {
            if let Some(p) = self.pending.lock().expect("pending lock").as_mut() {
                p.remove(&id);
            }
            return Err(e.into());
        }
        Ok(rx.await.map_err(|_| ClientError::Closed)??)
    }
}

async fn open(name: &str) -> Result<NamedPipeClient, ClientError> {
    let deadline = tokio::time::Instant::now() + BUSY_RETRY_FOR;
    loop {
        match ClientOptions::new().open(name) {
            Ok(p) => return Ok(p),
            Err(e) if e.raw_os_error() == Some(ERROR_FILE_NOT_FOUND) => {
                return Err(ClientError::NotRunning);
            }
            Err(e)
                if e.raw_os_error() == Some(ERROR_PIPE_BUSY)
                    && tokio::time::Instant::now() < deadline =>
            {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            Err(e) => return Err(e.into()),
        }
    }
}

async fn read_loop(
    mut rd: ReadHalf<NamedPipeClient>,
    pending: Pending,
    events: broadcast::Sender<ServerMsg>,
) {
    while let Ok(msg) = read_frame::<_, ServerMsg>(&mut rd).await {
        match msg {
            ServerMsg::Response { id, result } => {
                let tx = pending
                    .lock()
                    .expect("pending lock")
                    .as_mut()
                    .and_then(|p| p.remove(&id));
                if let Some(tx) = tx {
                    let _ = tx.send(result);
                }
            }
            other => {
                let _ = events.send(other);
            }
        }
    }
    // Dropping the senders fails every outstanding request with `Closed`.
    pending.lock().expect("pending lock").take();
}
