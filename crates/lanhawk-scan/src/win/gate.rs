//! The one place that knows which networks may be scanned.

use super::lock;
use crate::network::{Answers, Neighbor, Networks};
use crate::subnet::IfInfo;
use lanhawk_core::{GatewayInfo, Network};
use std::sync::{Arc, Mutex};
use tokio::sync::watch;
use tokio::time::Instant;

/// Shared by all that send into this PC's networks. The scanner keeps it up
/// to date.
#[derive(Debug)]
pub struct NetworkGate {
    networks: Mutex<Networks>,
    list: watch::Sender<Vec<Network>>,
}

impl NetworkGate {
    pub fn new(answers: Answers) -> Arc<NetworkGate> {
        Arc::new(NetworkGate {
            networks: Mutex::new(Networks::new(answers)),
            list: watch::Sender::default(),
        })
    }

    /// Changes something and tells the subscribers when the list differs.
    fn update<T>(&self, change: impl FnOnce(&mut Networks) -> T) -> T {
        let mut networks = lock(&self.networks);
        let out = change(&mut networks);
        let now = networks.list();
        self.list.send_if_modified(|list| {
            let changed = *list != now;
            *list = now;
            changed
        });
        out
    }

    /// See [`Networks::look`]; the scanner does this.
    pub fn look(&self, adapters: Vec<IfInfo>, neighbors: &[Neighbor]) {
        self.update(|n| n.look(adapters, neighbors, Instant::now().into_std()));
    }

    /// The networks this PC is on.
    pub fn networks(&self) -> Vec<Network> {
        self.list.borrow().clone()
    }

    /// Follows [`NetworkGate::networks`], the user's answers included.
    pub fn subscribe(&self) -> watch::Receiver<Vec<Network>> {
        self.list.subscribe()
    }

    /// See [`Networks::is_here`].
    pub fn is_here(&self, gateway: GatewayInfo) -> bool {
        lock(&self.networks).is_here(gateway)
    }

    /// See [`Networks::answer`].
    pub fn answer(&self, gateway: GatewayInfo) -> Option<bool> {
        lock(&self.networks).answer(gateway)
    }

    /// Takes the user's answer for one network.
    pub fn set_answer(&self, gateway: GatewayInfo, scan: bool) {
        self.update(|n| n.set(gateway, scan));
    }

    /// See [`Networks::allowed`].
    pub fn allowed(&self) -> Option<Vec<IfInfo>> {
        lock(&self.networks).allowed()
    }

    /// See [`Networks::router`].
    pub fn router(&self, last: Option<GatewayInfo>) -> Option<Option<GatewayInfo>> {
        lock(&self.networks).router(last)
    }
}
