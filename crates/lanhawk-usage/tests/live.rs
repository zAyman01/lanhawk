//! Live checks against the real `Microsoft-Windows-Kernel-Network` provider.
//! Run from an elevated terminal (kernel providers need admin):
//! `cargo test -p lanhawk-usage --test live -- --ignored --nocapture --test-threads 1`
#![cfg(windows)]

use lanhawk_usage::Tally;
use lanhawk_usage::win::Session;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

fn start() -> (Session, Arc<Mutex<Tally>>) {
    let tally = Arc::new(Mutex::new(Tally::default()));
    let (tx, _rx) = mpsc::channel();
    let s = Session::start(tally.clone(), Default::default(), tx)
        .expect("session starts (run elevated)");
    // Let the provider enable before generating traffic.
    std::thread::sleep(Duration::from_secs(2));
    (s, tally)
}

#[test]
#[ignore]
fn kernel_network_events_counted() {
    let (s, tally) = start();
    let req = b"GET / HTTP/1.1\r\nHost: one.one.one.one\r\nConnection: close\r\n\r\n";
    let mut c = TcpStream::connect("1.1.1.1:80").unwrap();
    c.write_all(req).unwrap();
    let mut body = Vec::new();
    c.read_to_end(&mut body).unwrap();
    std::thread::sleep(Duration::from_secs(3));
    let (counts, internet) = tally.lock().unwrap().take();
    println!("events handled: {}", s.events_handled());
    let me = counts
        .get(&std::process::id())
        .copied()
        .expect("this process was counted");
    println!("{me:?}, response {} bytes", body.len());
    assert!(me.bytes_out >= req.len() as u64);
    assert!(me.bytes_in > 0);
    // Other programs may add to it; this process talked to the internet only.
    assert!(internet.bytes_in >= me.bytes_in && internet.bytes_out >= me.bytes_out);
}

#[test]
#[ignore]
fn loopback_not_counted() {
    let (_s, tally) = start();
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    let server = std::thread::spawn(move || {
        let (mut sock, _) = l.accept().unwrap();
        sock.write_all(&vec![7u8; 1 << 20]).unwrap();
    });
    let mut c = TcpStream::connect(addr).unwrap();
    let mut got = Vec::new();
    c.read_to_end(&mut got).unwrap();
    server.join().unwrap();
    std::thread::sleep(Duration::from_secs(3));
    let (counts, _) = tally.lock().unwrap().take();
    let me = counts.get(&std::process::id()).copied().unwrap_or_default();
    println!("{me:?}");
    assert!(me.total() < 64 * 1024);
}

#[test]
#[ignore]
fn drain_names_this_process() {
    let c = lanhawk_usage::win::Collector::start(Default::default())
        .expect("collector starts (run elevated)");
    std::thread::sleep(Duration::from_secs(2));
    let mut s = TcpStream::connect("1.1.1.1:80").unwrap();
    s.write_all(b"GET / HTTP/1.1\r\nHost: one.one.one.one\r\nConnection: close\r\n\r\n")
        .unwrap();
    let mut body = Vec::new();
    s.read_to_end(&mut body).unwrap();
    std::thread::sleep(Duration::from_secs(3));
    let exe = std::env::current_exe().unwrap();
    let file = exe.file_name().unwrap().to_string_lossy().to_lowercase();
    let drained = c.drain().apps;
    for (id, counts) in &drained {
        println!("{} | {} | {counts:?}", id.name, id.key);
    }
    assert!(
        drained.iter().any(|(id, _)| id.key.ends_with(&file)),
        "no entry for {file}"
    );
}

#[test]
#[ignore]
fn stale_session_replaced() {
    let (s, _) = start();
    std::mem::forget(s);
    let tally = Arc::new(Mutex::new(Tally::default()));
    let (tx, _rx) = mpsc::channel();
    assert!(Session::start(tally, Default::default(), tx).is_ok());
}

#[test]
#[ignore]
fn stopped_session_is_detected() {
    let c = lanhawk_usage::win::Collector::start(Default::default())
        .expect("collector starts (run elevated)");
    assert!(c.is_alive());
    // Another process stopping our session by name, as a second helper would.
    ferrisetw::trace::stop_trace_by_name(lanhawk_usage::win::SESSION_NAME).unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while c.is_alive() && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(!c.is_alive(), "a stopped session reads as dead");
}
