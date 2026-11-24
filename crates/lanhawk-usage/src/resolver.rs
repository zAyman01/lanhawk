//! PID → app, with a held process handle so a PID cannot be reused while it
//! is cached. The OS sits behind `ProcessOs` so the logic is testable.

use crate::identity::AppIdentity;
#[cfg(test)]
use crate::identity::exe_identity;
use std::collections::HashMap;

/// The kernel's System process: its traffic is SMB and the like.
const SYSTEM_PID: u32 = 4;

pub trait ProcessOs {
    /// Keeps the process object (and so its PID) alive while held.
    type Handle;
    /// Opens a live process and names it; `None` if it is gone or protected.
    fn open(&self, pid: u32) -> Option<(Self::Handle, AppIdentity)>;
    fn exited(&self, handle: &Self::Handle) -> bool;
}

struct Entry<H> {
    identity: AppIdentity,
    /// `None` for the System process, which never exits.
    handle: Option<H>,
    exited_seen: bool,
}

pub struct Resolver<O: ProcessOs> {
    os: O,
    cache: HashMap<u32, Entry<O::Handle>>,
}

impl<O: ProcessOs> std::fmt::Debug for Resolver<O> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Resolver")
            .field("cached", &self.cache.len())
            .finish()
    }
}

impl<O: ProcessOs> Resolver<O> {
    pub fn new(os: O) -> Self {
        Resolver {
            os,
            cache: HashMap::new(),
        }
    }

    #[cfg(test)]
    fn os(&self) -> &O {
        &self.os
    }

    /// The app of `pid`. Failures are not cached, so a later call retries.
    pub fn identity(&mut self, pid: u32) -> AppIdentity {
        if let Some(e) = self.cache.get(&pid) {
            return e.identity.clone();
        }
        let entry = if pid == SYSTEM_PID {
            Entry {
                identity: AppIdentity::system(),
                handle: None,
                exited_seen: false,
            }
        } else {
            match self.os.open(pid) {
                Some((h, identity)) => Entry {
                    identity,
                    handle: Some(h),
                    exited_seen: false,
                },
                None => return AppIdentity::unknown(),
            }
        };
        let identity = entry.identity.clone();
        self.cache.insert(pid, entry);
        identity
    }

    /// Drops PIDs whose process had already exited at the previous sweep
    /// (one sweep of grace for late ETW events) and returns them.
    pub fn sweep(&mut self) -> Vec<u32> {
        let mut dropped = Vec::new();
        for (&pid, e) in &mut self.cache {
            let Some(h) = &e.handle else { continue };
            if e.exited_seen {
                dropped.push(pid);
            } else if self.os.exited(h) {
                e.exited_seen = true;
            }
        }
        for pid in &dropped {
            self.cache.remove(pid);
        }
        dropped
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};
    use std::collections::HashSet;

    #[derive(Default)]
    struct FakeOs {
        opens: Cell<u32>,
        alive: RefCell<HashSet<u32>>,
        exited: RefCell<HashSet<u32>>,
    }

    impl ProcessOs for FakeOs {
        type Handle = u32;
        fn open(&self, pid: u32) -> Option<(u32, AppIdentity)> {
            self.opens.set(self.opens.get() + 1);
            self.alive
                .borrow()
                .contains(&pid)
                .then(|| (pid, exe_identity(&format!(r"C:\p{pid}.exe"), None)))
        }
        fn exited(&self, h: &u32) -> bool {
            self.exited.borrow().contains(h)
        }
    }

    fn resolver(alive: &[u32]) -> Resolver<FakeOs> {
        let os = FakeOs::default();
        os.alive.borrow_mut().extend(alive);
        Resolver::new(os)
    }

    #[test]
    fn identity_cached() {
        let mut r = resolver(&[9]);
        assert_eq!(r.identity(9).name, "p9");
        assert_eq!(r.identity(9).name, "p9");
        assert_eq!(r.os().opens.get(), 1);
    }

    #[test]
    fn system_pid_needs_no_handle() {
        let mut r = resolver(&[]);
        assert_eq!(r.identity(4), AppIdentity::system());
        assert_eq!(r.os().opens.get(), 0);
    }

    #[test]
    fn unresolvable_pid_is_unknown() {
        let mut r = resolver(&[]);
        assert_eq!(r.identity(9), AppIdentity::unknown());
        r.os().alive.borrow_mut().insert(9);
        assert_eq!(r.identity(9).name, "p9");
    }

    #[test]
    fn exited_pid_dropped_after_grace() {
        let mut r = resolver(&[9, 10]);
        r.identity(9);
        r.identity(10);
        r.os().exited.borrow_mut().insert(9);
        assert!(r.sweep().is_empty());
        assert_eq!(r.sweep(), vec![9]);
        assert!(r.sweep().is_empty());
        let before = r.os().opens.get();
        r.identity(9);
        assert_eq!(r.os().opens.get(), before + 1);
        r.identity(10);
        assert_eq!(r.os().opens.get(), before + 1);
    }
}
