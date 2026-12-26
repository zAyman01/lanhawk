//! Real-time ETW session on `Microsoft-Windows-Kernel-Network`.

use crate::UsageError;
use crate::tally::{Tally, classify, is_internet, is_loopback};
use ferrisetw::EventRecord;
use ferrisetw::parser::Parser;
use ferrisetw::provider::Provider;
use ferrisetw::schema_locator::SchemaLocator;
use ferrisetw::trace::{TraceProperties, TraceTrait, UserTrace, stop_trace_by_name};
use std::net::{IpAddr, Ipv4Addr};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, RwLock};
use std::thread::JoinHandle;
use std::time::Duration;

pub const SESSION_NAME: &str = "Lanhawk-Usage";
const KERNEL_NETWORK: &str = "7DD42A49-5329-4832-8DFD-43D979153A88";
/// `KERNEL_NETWORK_KEYWORD_IPV4 | KERNEL_NETWORK_KEYWORD_IPV6`.
const KEYWORDS: u64 = 0x10 | 0x20;

/// This PC's addresses on its real networks; see `is_internet`.
pub type OwnAddresses = Arc<RwLock<Vec<Ipv4Addr>>>;

/// A running session; dropping it stops the session.
pub struct Session {
    trace: UserTrace,
    /// Runs `ProcessTrace`, which returns once the session is stopped by
    /// anyone, so its end means no more events.
    processor: JoinHandle<()>,
}

impl std::fmt::Debug for Session {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Session").finish_non_exhaustive()
    }
}

struct Packet {
    pid: u32,
    size: u32,
    saddr: IpAddr,
    daddr: IpAddr,
}

fn parse(record: &EventRecord, locator: &SchemaLocator) -> Option<Packet> {
    let schema = locator.event_schema(record).ok()?;
    let p = Parser::create(record, &schema);
    Some(Packet {
        pid: p.try_parse("PID").ok()?,
        size: p.try_parse("size").ok()?,
        saddr: p.try_parse("saddr").ok()?,
        daddr: p.try_parse("daddr").ok()?,
    })
}

impl Session {
    /// Starts the session. Counts go to `tally`; a PID's first sight is sent
    /// on `first_sight`. A stale session of the same name (a crashed helper)
    /// is stopped first.
    pub fn start(
        tally: Arc<Mutex<Tally>>,
        own: OwnAddresses,
        first_sight: Sender<u32>,
    ) -> Result<Session, UsageError> {
        // Not running is the normal case; any real problem shows on start.
        let _ = stop_trace_by_name(SESSION_NAME);
        let first_sight = Mutex::new(first_sight);
        let callback = move |record: &EventRecord, locator: &SchemaLocator| {
            let Some(dir) = classify(record.event_id()) else {
                return;
            };
            let Some(pkt) = parse(record, locator) else {
                return;
            };
            if is_loopback(pkt.saddr, pkt.daddr) {
                return;
            }
            let internet = is_internet(
                pkt.saddr,
                pkt.daddr,
                &own.read().unwrap_or_else(|p| p.into_inner()),
            );
            let new = tally.lock().unwrap_or_else(|p| p.into_inner()).add(
                pkt.pid,
                dir,
                u64::from(pkt.size),
                internet,
            );
            if new {
                // The resolver may be gone during shutdown; that is fine.
                let _ = first_sight
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .send(pkt.pid);
            }
        };
        let provider = Provider::by_guid(KERNEL_NETWORK)
            .any(KEYWORDS)
            .add_callback(callback)
            .build();
        // 64 KiB buffers, up to 64 of them (4 MiB): headroom for 1 Gbit/s bursts.
        let props = TraceProperties {
            buffer_size: 64,
            min_buffer: 16,
            max_buffer: 64,
            flush_timer: Duration::from_secs(1),
            ..TraceProperties::default()
        };
        let (trace, handle) = UserTrace::new()
            .named(SESSION_NAME.to_owned())
            .set_trace_properties(props)
            .enable(provider)
            .start()
            .map_err(|e| UsageError::Etw(format!("{e:?}")))?;
        let processor = std::thread::Builder::new()
            .name("usage-etw".into())
            .spawn(move || {
                // Its error says only why processing ended; the helper sees
                // the end through `is_alive` and logs it.
                let _ = UserTrace::process_from_handle(handle);
            })
            .map_err(|e| UsageError::Os(e.to_string()))?;
        Ok(Session { trace, processor })
    }

    /// False once the session has stopped delivering events.
    pub fn is_alive(&self) -> bool {
        !self.processor.is_finished()
    }

    /// Events delivered to the callback so far (diagnostics).
    pub fn events_handled(&self) -> usize {
        self.trace.events_handled()
    }
}
