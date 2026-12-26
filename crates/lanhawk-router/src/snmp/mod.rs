//! SNMP v2c and v3: router model, its ARP table and internet byte totals.

mod usm;

use crate::ber::{self, OCTETS, Oid, Reader, Value, int, oid, seq, tlv};
use crate::{RouterAdapter, RouterError, RouterReading};
use async_trait::async_trait;
use lanhawk_core::{
    AdapterKind, Mac, RouterClient, RouterCredentials, Secret, SnmpAuth, WanCounters,
};
use std::collections::BTreeMap;
use std::hash::{BuildHasher, Hasher};
use std::net::{Ipv4Addr, SocketAddr};
use std::time::Duration;
use tokio::net::UdpSocket;
use tokio::time::{Instant, timeout_at};

pub const PORT: u16 = 161;
const DEFAULT_COMMUNITY: &str = "public";

const SYS_DESCR: &[u32] = &[1, 3, 6, 1, 2, 1, 1, 1, 0];
/// Hundredths of a second.
const SYS_UPTIME: &[u32] = &[1, 3, 6, 1, 2, 1, 1, 3, 0];
/// `ipNetToMediaPhysAddress.<ifIndex>.<a>.<b>.<c>.<d>`
const ARP_MAC: &[u32] = &[1, 3, 6, 1, 2, 1, 4, 22, 1, 2];
/// `ipRouteIfIndex.0.0.0.0`: the interface of the default route.
const DEFAULT_ROUTE_IF: &[u32] = &[1, 3, 6, 1, 2, 1, 4, 21, 1, 2, 0, 0, 0, 0];
/// `inetCidrRouteIfIndex` rows for IPv4 0.0.0.0/0, the table's replacement.
const CIDR_DEFAULT_IF: &[u32] = &[1, 3, 6, 1, 2, 1, 4, 24, 7, 1, 7, 1, 4, 0, 0, 0, 0, 0];
const IF_HC_IN: &[u32] = &[1, 3, 6, 1, 2, 1, 31, 1, 1, 1, 6];
const IF_HC_OUT: &[u32] = &[1, 3, 6, 1, 2, 1, 31, 1, 1, 1, 10];
const IF_IN: &[u32] = &[1, 3, 6, 1, 2, 1, 2, 2, 1, 10];
const IF_OUT: &[u32] = &[1, 3, 6, 1, 2, 1, 2, 2, 1, 16];
/// `usmStats*` report counters: 1 bad level, 2 time window, 3 unknown user,
/// 4 unknown engine, 5 wrong digest, 6 decryption.
const USM_STATS: &[u32] = &[1, 3, 6, 1, 6, 3, 15, 1, 1];

const GET: u8 = 0xa0;
const RESPONSE: u8 = 0xa2;
const GET_BULK: u8 = 0xa5;
const REPORT: u8 = 0xa8;

const MAX_ROWS: usize = 4096;
const BULK: i64 = 20;
const TRIES: u32 = 2;
const REPLY_WAIT: Duration = Duration::from_millis(1500);
const MAX_MSG: i64 = 65_507;
/// The longest engine id (RFC 3411 5, SnmpEngineID). It goes into every
/// request, which a longer one could make too large to send.
const MAX_ENGINE_ID: usize = 32;
const USM: i64 = 3;

type Row = (Oid, Value);

#[derive(Debug, PartialEq)]
struct Pdu {
    tag: u8,
    request_id: i64,
    error: i64,
    rows: Vec<Row>,
}

fn encode_pdu(tag: u8, request_id: i64, b: i64, c: i64, oids: &[&[u32]]) -> Vec<u8> {
    let rows: Vec<_> = oids
        .iter()
        .map(|o| seq(&[oid(o), vec![ber::NULL, 0]]))
        .collect();
    tlv(tag, &[int(request_id), int(b), int(c), seq(&rows)].concat())
}

fn decode_pdu(r: &mut Reader<'_>) -> Option<Pdu> {
    let (tag, body) = r.next()?;
    let mut p = Reader(body);
    let request_id = p.int()?;
    let error = p.int()?;
    p.int()?;
    let mut list = p.seq()?;
    let mut rows = Vec::new();
    while !list.0.is_empty() && rows.len() < MAX_ROWS {
        let mut row = list.seq()?;
        let Value::Oid(o) = row.value()? else {
            return None;
        };
        rows.push((o, row.value()?));
    }
    Some(Pdu {
        tag,
        request_id,
        error,
        rows,
    })
}

/// SNMPv3 user and what discovery learned about the router's engine.
#[derive(Debug)]
struct User {
    name: String,
    auth: SnmpAuth,
    password: Secret,
    privacy: Option<Secret>,
    engine: Option<Engine>,
    salt: u64,
}

struct Engine {
    id: Vec<u8>,
    boots: u32,
    time: u32,
    synced: Instant,
    auth_key: Vec<u8>,
    priv_key: Option<Vec<u8>>,
}

impl std::fmt::Debug for Engine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Engine").finish_non_exhaustive()
    }
}

#[derive(Debug)]
enum Security {
    Community(Secret),
    User(Box<User>),
}

/// A v3 message: the clear header fields and the PDU inside.
struct V3 {
    engine: Vec<u8>,
    boots: u32,
    time: u32,
    pdu: Pdu,
}

impl User {
    fn learn(&mut self, m: &V3) {
        let same = self.engine.as_ref().is_some_and(|e| e.id == m.engine);
        if !same {
            // Stretching a password hashes 1 MiB: only when the engine changes.
            let key = |p: &Secret| usm::localized_key(self.auth, p.0.as_bytes(), &m.engine);
            self.engine = Some(Engine {
                id: m.engine.clone(),
                boots: 0,
                time: 0,
                synced: Instant::now(),
                auth_key: key(&self.password),
                priv_key: self.privacy.as_ref().map(key),
            });
        }
        let e = self.engine.as_mut().expect("set above");
        (e.boots, e.time, e.synced) = (m.boots, m.time, Instant::now());
    }

    /// Without a known engine this is the unauthenticated discovery request.
    fn encode(&mut self, msg_id: i64, pdu: &[u8]) -> Vec<u8> {
        const REPORTABLE: u8 = 4;
        self.salt = self.salt.wrapping_add(1);
        let salt = self.salt.to_be_bytes();
        let Some(e) = &self.engine else {
            let scoped = seq(&[tlv(OCTETS, &[]), tlv(OCTETS, &[]), pdu.to_vec()]);
            return message(
                msg_id,
                REPORTABLE,
                &usm_params(&[], 0, 0, "", &[], &[]),
                scoped,
            );
        };
        let time = e
            .time
            .saturating_add(u32::try_from(e.synced.elapsed().as_secs()).unwrap_or(u32::MAX));
        let scoped = seq(&[tlv(OCTETS, &e.id), tlv(OCTETS, &[]), pdu.to_vec()]);
        let (flags, body, priv_param): (u8, _, &[u8]) = match &e.priv_key {
            Some(k) => (
                REPORTABLE | 3,
                tlv(
                    OCTETS,
                    &usm::cfb(k, usm::iv(e.boots, time, salt), &scoped, true),
                ),
                &salt,
            ),
            None => (REPORTABLE | 1, scoped, &[]),
        };
        let build = |mac: &[u8]| {
            let p = usm_params(&e.id, e.boots, time, &self.name, mac, priv_param);
            message(msg_id, flags, &p, body.clone())
        };
        let mac = usm::sign(
            self.auth,
            &e.auth_key,
            &build(&vec![0; usm::mac_len(self.auth)]),
        );
        build(&mac)
    }

    fn decode(&self, raw: &[u8]) -> Option<V3> {
        let mut m = Reader(raw).seq()?;
        if m.int()? != 3 {
            return None;
        }
        let mut header = m.seq()?;
        header.int()?;
        header.int()?;
        let flags = *header.expect(OCTETS)?.first()?;
        let mut p = Reader(m.expect(OCTETS)?).seq()?;
        let engine = p
            .expect(OCTETS)
            .filter(|e| e.len() <= MAX_ENGINE_ID)?
            .to_vec();
        let boots = u32::try_from(p.int()?).ok()?;
        let time = u32::try_from(p.int()?).ok()?;
        p.expect(OCTETS)?;
        let mac = p.expect(OCTETS)?;
        let salt = p.expect(OCTETS)?;
        let known = self.engine.as_ref().filter(|e| e.id == engine);
        if flags & 1 != 0 {
            // Signed: the MAC is computed with its own field zeroed.
            let e = known?;
            let at = mac.as_ptr() as usize - raw.as_ptr() as usize;
            let mut zeroed = raw.to_vec();
            zeroed[at..at + mac.len()].fill(0);
            if !usm::verify(self.auth, &e.auth_key, &zeroed, mac) {
                return None;
            }
        }
        let plain;
        let mut scoped = if flags & 2 != 0 {
            let key = known?.priv_key.as_ref()?;
            let iv = usm::iv(boots, time, salt.try_into().ok()?);
            plain = usm::cfb(key, iv, m.expect(OCTETS)?, false);
            Reader(&plain).seq()?
        } else {
            m.seq()?
        };
        scoped.expect(OCTETS)?;
        scoped.expect(OCTETS)?;
        let pdu = decode_pdu(&mut scoped)?;
        // Only reports may come unsigned.
        if flags & 1 == 0 && pdu.tag != REPORT {
            return None;
        }
        Some(V3 {
            engine,
            boots,
            time,
            pdu,
        })
    }
}

fn usm_params(
    engine: &[u8],
    boots: u32,
    time: u32,
    user: &str,
    mac: &[u8],
    salt: &[u8],
) -> Vec<u8> {
    seq(&[
        tlv(OCTETS, engine),
        int(boots.into()),
        int(time.into()),
        tlv(OCTETS, user.as_bytes()),
        tlv(OCTETS, mac),
        tlv(OCTETS, salt),
    ])
}

fn message(msg_id: i64, flags: u8, params: &[u8], body: Vec<u8>) -> Vec<u8> {
    let header = seq(&[int(msg_id), int(MAX_MSG), tlv(OCTETS, &[flags]), int(USM)]);
    seq(&[int(3), header, tlv(OCTETS, params), body])
}

fn encode_v2c(community: &str, pdu: &[u8]) -> Vec<u8> {
    seq(&[int(1), tlv(OCTETS, community.as_bytes()), pdu.to_vec()])
}

fn decode_v2c(raw: &[u8]) -> Option<Pdu> {
    let mut m = Reader(raw).seq()?;
    if m.int()? != 1 {
        return None;
    }
    m.expect(OCTETS)?;
    decode_pdu(&mut m)
}

/// Unpredictable start for request ids and salts, from std's hash seeds.
fn seed() -> u64 {
    std::hash::RandomState::new().build_hasher().finish()
}

#[derive(Debug)]
struct Client {
    socket: UdpSocket,
    security: Security,
    next_id: i32,
}

impl Client {
    async fn new(addr: SocketAddr, security: Security) -> Result<Client, RouterError> {
        let io = |e: std::io::Error| RouterError::Unreachable(e.to_string());
        let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))
            .await
            .map_err(io)?;
        // Connected: datagrams from anyone else are dropped by the OS.
        socket.connect(addr).await.map_err(io)?;
        Ok(Client {
            socket,
            security,
            next_id: (seed() as i32) & 0x3fff_ffff,
        })
    }

    /// One request; follows v3 discovery and clock-sync reports.
    async fn request(
        &mut self,
        tag: u8,
        b: i64,
        c: i64,
        oids: &[&[u32]],
    ) -> Result<Vec<Row>, RouterError> {
        // Discovery and one clock correction each cost an extra round.
        for _ in 0..3 {
            self.next_id = (self.next_id + 1) & 0x7fff_ffff;
            let id = i64::from(self.next_id);
            let pdu = encode_pdu(tag, id, b, c, oids);
            let raw = match &mut self.security {
                Security::Community(s) => encode_v2c(&s.0, &pdu),
                Security::User(u) => u.encode(id, &pdu),
            };
            let reply = self.exchange(&raw, id).await?;
            if reply.tag == RESPONSE {
                return match reply.error {
                    0 | 2 => Ok(reply.rows),
                    // authorizationError and noAccess.
                    6 | 16 => Err(RouterError::AuthFailed),
                    e => Err(RouterError::Protocol(format!("SNMP error {e}"))),
                };
            }
            let stat = reply
                .rows
                .first()
                .filter(|(o, _)| o.starts_with(USM_STATS))
                .and_then(|(o, _)| o.get(USM_STATS.len()).copied());
            match stat {
                // `exchange` has stored the engine's id and clock.
                Some(2 | 4) => {}
                Some(1 | 3 | 5 | 6) => return Err(RouterError::AuthFailed),
                _ => return Err(RouterError::Protocol("unexpected SNMP report".into())),
            }
        }
        Err(RouterError::Protocol(
            "SNMP clock could not be matched".into(),
        ))
    }

    /// Sends and waits for the matching reply, twice at most.
    async fn exchange(&mut self, raw: &[u8], id: i64) -> Result<Pdu, RouterError> {
        let mut buf = vec![0u8; MAX_MSG as usize];
        for _ in 0..TRIES {
            // A closed port shows up as an error on a later call: keep waiting.
            let _ = self.socket.send(raw).await;
            let deadline = Instant::now() + REPLY_WAIT;
            while let Ok(r) = timeout_at(deadline, self.socket.recv(&mut buf)).await {
                let Ok(n) = r else { continue };
                let pdu = match &mut self.security {
                    Security::Community(_) => decode_v2c(&buf[..n]),
                    Security::User(u) => u.decode(&buf[..n]).map(|m| {
                        u.learn(&m);
                        m.pdu
                    }),
                };
                // Reports to unreadable requests may carry request id 0.
                if let Some(p) = pdu
                    && (p.request_id == id || p.tag == REPORT)
                {
                    return Ok(p);
                }
            }
        }
        Err(RouterError::Unreachable("no SNMP reply".into()))
    }

    async fn get(&mut self, o: &[u32]) -> Result<Value, RouterError> {
        let rows = self.request(GET, 0, 0, &[o]).await?;
        Ok(rows
            .into_iter()
            .find(|(got, _)| got == o)
            .map_or(Value::Missing, |(_, v)| v))
    }

    /// Every row below `root`.
    async fn walk(&mut self, root: &[u32]) -> Result<Vec<Row>, RouterError> {
        let mut out: Vec<Row> = Vec::new();
        let mut at = root.to_vec();
        while out.len() < MAX_ROWS {
            let rows = self.request(GET_BULK, 0, BULK, &[&at]).await?;
            if rows.is_empty() {
                break;
            }
            for (o, v) in rows {
                // Leaving the subtree or going backwards ends the walk.
                if !o.starts_with(root) || o <= at || v == Value::Missing {
                    return Ok(out);
                }
                at.clone_from(&o);
                out.push((o, v));
            }
        }
        Ok(out)
    }
}

fn first_line(v: Value) -> Option<String> {
    let Value::Octets(b) = v else { return None };
    let s = String::from_utf8_lossy(&b);
    let line: String = s
        .lines()
        .next()?
        .chars()
        .filter(|c| !c.is_control())
        .take(80)
        .collect();
    (!line.trim().is_empty()).then(|| line.trim().to_owned())
}

/// `sysDescr` when the router answers the default community.
pub async fn probe(addr: SocketAddr) -> Option<String> {
    let security = Security::Community(Secret(DEFAULT_COMMUNITY.into()));
    let mut c = Client::new(addr, security).await.ok()?;
    first_line(c.get(SYS_DESCR).await.ok()?)
}

/// Clients from ARP rows, without the internet side's own entries.
fn arp_clients(rows: Vec<Row>, wan_if: Option<u32>) -> Vec<RouterClient> {
    let mut by_mac = BTreeMap::new();
    for (o, v) in rows {
        let [ifx, a, b, c, d] = o[ARP_MAC.len().min(o.len())..] else {
            continue;
        };
        let Value::Octets(m) = v else { continue };
        let Ok(m) = <[u8; 6]>::try_from(m.as_slice()) else {
            continue;
        };
        let ip = [a, b, c, d]
            .iter()
            .try_fold(0u32, |ip, o| (*o <= 255).then_some(ip << 8 | o));
        let mac = Mac(m);
        if mac.is_unicast() && Some(ifx) != wan_if {
            by_mac.entry(mac).or_insert(RouterClient {
                mac,
                ip: ip.map(Ipv4Addr::from),
                name: None,
                online: true,
            });
        }
    }
    by_mac.into_values().collect()
}

#[derive(Debug)]
pub struct Snmp {
    addr: SocketAddr,
    credentials: Option<RouterCredentials>,
    client: Option<Client>,
}

impl Snmp {
    pub fn new(
        addr: SocketAddr,
        credentials: Option<RouterCredentials>,
    ) -> Result<Snmp, RouterError> {
        Ok(Snmp {
            addr,
            credentials,
            client: None,
        })
    }

    fn security(&self) -> Result<Security, RouterError> {
        Ok(match &self.credentials {
            None => Security::Community(Secret(DEFAULT_COMMUNITY.into())),
            Some(RouterCredentials::SnmpCommunity { community }) => {
                Security::Community(community.clone())
            }
            Some(RouterCredentials::SnmpUser {
                username,
                auth,
                password,
                privacy,
            }) => Security::User(Box::new(User {
                name: username.clone(),
                auth: *auth,
                password: password.clone(),
                privacy: privacy.clone(),
                engine: None,
                salt: seed(),
            })),
            Some(_) => return Err(RouterError::NeedsLogin),
        })
    }
}

async fn wan_interface(c: &mut Client) -> Result<Option<u32>, RouterError> {
    if let Value::Integer(i) = c.get(DEFAULT_ROUTE_IF).await? {
        return Ok(u32::try_from(i).ok());
    }
    Ok(c.walk(CIDR_DEFAULT_IF)
        .await?
        .into_iter()
        .find_map(|(_, v)| match v {
            Value::Integer(i) => u32::try_from(i).ok(),
            _ => None,
        }))
}

async fn wan_counters(
    c: &mut Client,
    ifx: u32,
    uptime_secs: Option<u64>,
) -> Result<Option<WanCounters>, RouterError> {
    let at = |base: &[u32]| [base, &[ifx]].concat();
    // 64-bit counters first; 32-bit ones wrap within minutes on fast links.
    for (rx, tx) in [(IF_HC_IN, IF_HC_OUT), (IF_IN, IF_OUT)] {
        if let (Value::Unsigned(rx), Value::Unsigned(tx)) =
            (c.get(&at(rx)).await?, c.get(&at(tx)).await?)
        {
            return Ok(Some(WanCounters {
                rx,
                tx,
                uptime_secs,
            }));
        }
    }
    Ok(None)
}

#[async_trait]
impl RouterAdapter for Snmp {
    fn kind(&self) -> AdapterKind {
        AdapterKind::Snmp
    }

    async fn poll(&mut self) -> Result<RouterReading, RouterError> {
        let mut c = match self.client.take() {
            Some(c) => c,
            None => Client::new(self.addr, self.security()?).await?,
        };
        let model = first_line(c.get(SYS_DESCR).await?);
        let uptime_secs = match c.get(SYS_UPTIME).await? {
            Value::Unsigned(t) => Some(t / 100),
            _ => None,
        };
        let wan_if = wan_interface(&mut c).await?;
        let wan = match wan_if {
            Some(i) => wan_counters(&mut c, i, uptime_secs).await?,
            None => None,
        };
        let clients = arp_clients(c.walk(ARP_MAC).await?, wan_if);
        self.client = Some(c);
        Ok(RouterReading {
            model,
            // Routers without this table answer with no rows.
            clients: (!clients.is_empty()).then_some(clients),
            wan,
            uptime_secs,
            ..RouterReading::default()
        })
    }
}

#[cfg(test)]
mod tests;
