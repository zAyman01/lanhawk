use super::*;
use proptest::prelude::*;
use std::collections::BTreeMap;

const LAN_MAC: [u8; 6] = [0xda, 0, 0, 0, 0, 7];
const ISP_MAC: [u8; 6] = [0, 1, 0x5c, 0, 0, 1];
const ENGINE: &[u8] = b"\x80\x00\x1f\x88\x04test";

/// (encoded value, or `None` for a missing instance)
type Mib = BTreeMap<Oid, Vec<u8>>;

fn mib() -> Mib {
    let arp = |ifx: u32, ip: [u32; 4]| [ARP_MAC, &[ifx], &ip].concat();
    let counter64 = |n: u64| tlv(0x46, &n.to_be_bytes());
    BTreeMap::from([
        (SYS_DESCR.to_vec(), tlv(OCTETS, b"RouterOS RB750\r\nx")),
        (SYS_UPTIME.to_vec(), tlv(0x43, &[0x01, 0x86, 0xa3])),
        (DEFAULT_ROUTE_IF.to_vec(), int(3)),
        (arp(2, [192, 168, 1, 9]), tlv(OCTETS, &LAN_MAC)),
        (arp(3, [203, 0, 113, 1]), tlv(OCTETS, &ISP_MAC)),
        ([IF_HC_IN, &[3]].concat(), counter64(5_000_000_000)),
        ([IF_HC_OUT, &[3]].concat(), counter64(7)),
    ])
}

/// Answers a request PDU from the MIB.
fn answer(mib: &Mib, p: &Pdu, max_rep: i64) -> Vec<u8> {
    let mut rows = Vec::new();
    for (o, _) in &p.rows {
        if p.tag == GET {
            let v = mib.get(o).cloned().unwrap_or(vec![0x81, 0]);
            rows.push(seq(&[oid(o), v]));
        } else {
            let after = (
                std::ops::Bound::Excluded(o.clone()),
                std::ops::Bound::Unbounded,
            );
            for (o, v) in mib.range(after).take(max_rep as usize) {
                rows.push(seq(&[oid(o), v.clone()]));
            }
        }
    }
    tlv(
        RESPONSE,
        &[int(p.request_id), int(0), int(0), seq(&rows)].concat(),
    )
}

async fn agent_v2c(community: &'static str) -> SocketAddr {
    let mib = mib();
    agent(community, move |p| vec![answer(&mib, p, BULK)]).await
}

/// Sends what `reply` makes of each request, in that order.
async fn agent(
    community: &'static str,
    reply: impl Fn(&Pdu) -> Vec<Vec<u8>> + Send + 'static,
) -> SocketAddr {
    let s = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let addr = s.local_addr().unwrap();
    tokio::spawn(async move {
        let mut buf = vec![0; 2048];
        loop {
            let Ok((n, from)) = s.recv_from(&mut buf).await else {
                continue;
            };
            let mut m = Reader(&buf[..n]).seq().unwrap();
            m.int();
            if m.expect(OCTETS) != Some(community.as_bytes()) {
                continue;
            }
            let p = decode_pdu(&mut m).unwrap();
            for pdu in reply(&p) {
                let raw = encode_v2c(community, &pdu);
                s.send_to(&raw, from).await.unwrap();
            }
        }
    });
    addr
}

fn response(request_id: i64, rows: &[(Oid, Vec<u8>)]) -> Vec<u8> {
    let rows: Vec<_> = rows
        .iter()
        .map(|(o, v)| seq(&[oid(o), v.clone()]))
        .collect();
    tlv(
        RESPONSE,
        &[int(request_id), int(0), int(0), seq(&rows)].concat(),
    )
}

fn report(stat: u32) -> Vec<u8> {
    let row = seq(&[oid(&[USM_STATS, &[stat, 0]].concat()), tlv(0x41, &[1])]);
    tlv(REPORT, &[int(0), int(0), int(0), seq(&[row])].concat())
}

/// A v3 authPriv agent that insists on discovery and clock sync, using the
/// same `User` type for the wire format with the agent's own keys.
async fn agent_v3(auth: SnmpAuth) -> SocketAddr {
    let s = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let addr = s.local_addr().unwrap();
    tokio::spawn(async move {
        let (mib, mut buf) = (mib(), vec![0; 4096]);
        let mut me = user(auth, "authpass1");
        me.learn(&V3 {
            engine: ENGINE.to_vec(),
            boots: 9,
            time: 5000,
            pdu: Pdu {
                tag: REPORT,
                request_id: 0,
                error: 0,
                rows: vec![],
            },
        });
        loop {
            let Ok((n, from)) = s.recv_from(&mut buf).await else {
                continue;
            };
            let raw = &buf[..n];
            let reply = match me.decode(raw) {
                Some(m) if m.boots == 9 => me.encode(1, &answer(&mib, &m.pdu, BULK)),
                // Signed but with an old clock: signed report.
                Some(_) => me.encode(1, &report(2)),
                None => {
                    let known = raw.windows(ENGINE.len()).any(|w| w == ENGINE);
                    let stat = if known { 5 } else { 4 };
                    let scoped = seq(&[tlv(OCTETS, ENGINE), tlv(OCTETS, &[]), report(stat)]);
                    // Clock left at zero, as some agents do in discovery.
                    message(1, 0, &usm_params(ENGINE, 0, 0, "", &[], &[]), scoped)
                }
            };
            s.send_to(&reply, from).await.unwrap();
        }
    });
    addr
}

fn user(auth: SnmpAuth, password: &str) -> User {
    User {
        name: "lanhawk".into(),
        auth,
        password: Secret(password.into()),
        privacy: Some(Secret("privpass1".into())),
        engine: None,
        salt: 1,
    }
}

fn v3_login(auth: SnmpAuth, password: &str) -> Option<RouterCredentials> {
    Some(RouterCredentials::SnmpUser {
        username: "lanhawk".into(),
        auth,
        password: Secret(password.into()),
        privacy: Some(Secret("privpass1".into())),
    })
}

fn check(r: &RouterReading) {
    assert_eq!(r.model.as_deref(), Some("RouterOS RB750"));
    let c = r.clients.as_ref().unwrap();
    assert_eq!(c.len(), 1, "the ISP side is not a client");
    assert_eq!(c[0].mac, Mac(LAN_MAC));
    assert_eq!(c[0].ip, Some(Ipv4Addr::new(192, 168, 1, 9)));
    assert_eq!(
        r.wan,
        Some(WanCounters {
            rx: 5_000_000_000,
            tx: 7,
            uptime_secs: Some(1000),
        })
    );
}

#[tokio::test]
async fn v2c_reads_clients_and_wan() {
    let addr = agent_v2c("public").await;
    assert_eq!(probe(addr).await.as_deref(), Some("RouterOS RB750"));
    let mut a = Snmp::new(addr, None).unwrap();
    check(&a.poll().await.unwrap());
}

#[tokio::test]
async fn v2c_wrong_community_is_no_reply() {
    let addr = agent_v2c("secret").await;
    let mut a = Snmp::new(addr, None).unwrap();
    assert!(matches!(a.poll().await, Err(RouterError::Unreachable(_))));
}

#[tokio::test]
async fn a_late_answer_to_another_request_is_ignored() {
    let addr = agent("public", |p| {
        let says = |id, text: &[u8]| response(id, &[(SYS_DESCR.to_vec(), tlv(OCTETS, text))]);
        vec![says(p.request_id - 1, b"old"), says(p.request_id, b"new")]
    })
    .await;
    assert_eq!(probe(addr).await.as_deref(), Some("new"));
}

#[tokio::test]
async fn a_walk_ends_with_its_table() {
    let first = [ARP_MAC, &[1]].concat();
    let next_table = [&ARP_MAC[..ARP_MAC.len() - 1], &[3, 1]].concat();
    let end_of_mib = vec![0x82, 0];
    for (o, v) in [
        (next_table, int(1)),
        // A router that answers the same row for ever.
        (first.clone(), int(1)),
        ([ARP_MAC, &[2]].concat(), end_of_mib),
    ] {
        let rows = [(first.clone(), int(1)), (o, v)];
        let addr = agent("public", move |p| vec![response(p.request_id, &rows)]).await;
        let security = Security::Community(Secret("public".into()));
        let mut c = Client::new(addr, security).await.unwrap();
        let got = c.walk(ARP_MAC).await.unwrap();
        assert_eq!(got, [(first.clone(), Value::Integer(1))]);
    }
}

#[test]
fn address_table_rows_become_clients() {
    let odd = [0xda, 0, 0, 0, 0, 8];
    let row = |ifx: u32, ip: [u32; 4], mac: [u8; 6]| {
        let o = [ARP_MAC, &[ifx], &ip].concat();
        (o, Value::Octets(mac.to_vec()))
    };
    let all = arp_clients(
        vec![
            row(2, [192, 168, 1, 9], LAN_MAC),
            row(2, [192, 168, 1, 255], [0xff; 6]),
            row(2, [192, 168, 1, 256], odd),
            row(3, [203, 0, 113, 1], ISP_MAC),
        ],
        Some(3),
    );
    let got: Vec<_> = all.iter().map(|c| (c.mac, c.ip)).collect();
    let nine = Ipv4Addr::new(192, 168, 1, 9);
    assert_eq!(got, [(Mac(LAN_MAC), Some(nine)), (Mac(odd), None)]);
}

#[tokio::test]
async fn v3_discovers_syncs_and_decrypts() {
    for auth in [SnmpAuth::Sha1, SnmpAuth::Sha256] {
        let addr = agent_v3(auth).await;
        let mut a = Snmp::new(addr, v3_login(auth, "authpass1")).unwrap();
        check(&a.poll().await.unwrap());
        check(&a.poll().await.unwrap());
    }
}

#[tokio::test]
async fn v3_wrong_password_is_auth_failed() {
    let addr = agent_v3(SnmpAuth::Sha1).await;
    let mut a = Snmp::new(addr, v3_login(SnmpAuth::Sha1, "wrongpass")).unwrap();
    assert_eq!(a.poll().await, Err(RouterError::AuthFailed));
}

#[test]
fn unsigned_response_refused_in_v3() {
    let u = user(SnmpAuth::Sha1, "authpass1");
    let pdu = tlv(RESPONSE, &[int(1), int(0), int(0), seq(&[])].concat());
    let scoped = seq(&[tlv(OCTETS, ENGINE), tlv(OCTETS, &[]), pdu]);
    let raw = message(1, 0, &usm_params(ENGINE, 1, 1, "lanhawk", &[], &[]), scoped);
    assert!(u.decode(&raw).is_none());
}

#[test]
fn an_engine_id_longer_than_the_standard_allows_is_refused() {
    let from = |engine: &[u8]| {
        let scoped = seq(&[tlv(OCTETS, engine), tlv(OCTETS, &[]), report(4)]);
        let raw = message(1, 0, &usm_params(engine, 0, 0, "", &[], &[]), scoped);
        user(SnmpAuth::Sha1, "authpass1").decode(&raw)
    };
    assert!(from(&[1; 32]).is_some());
    assert!(from(&[1; 33]).is_none());
}

proptest! {
    #[test]
    fn decoders_never_panic(b in proptest::collection::vec(any::<u8>(), 0..300)) {
        let _ = decode_v2c(&b);
        let _ = user(SnmpAuth::Sha1, "authpass1").decode(&b);
    }

    #[test]
    fn mutated_messages_never_panic(i in 0usize..60, x in any::<u8>()) {
        let mut raw = encode_v2c("public", &encode_pdu(GET, 5, 0, 0, &[SYS_DESCR]));
        let at = i % raw.len();
        raw[at] = x;
        let _ = decode_v2c(&raw);
    }
}
