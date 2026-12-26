//! Tells from the ping rounds when this PC could not reach the internet.

use lanhawk_core::{OutageScope, PUBLIC_TARGETS, Sample, TARGET_GATEWAY, Timestamp};
use std::net::Ipv4Addr;

/// An outage is this many rounds in a row without an answer from any public
/// host, over at least `MIN_MS`. Shorter gaps are packet loss.
const MIN_ROUNDS: u32 = 3;
const MIN_MS: i64 = 20_000;
/// After a longer pause between rounds this PC was asleep.
const MAX_PAUSE_MS: i64 = 60_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutageChange {
    Began {
        start: Timestamp,
        scope: OutageScope,
    },
    /// The internet answered again.
    Back { end: Timestamp },
    /// This PC fell asleep during the outage, so its real end is unknown.
    /// `end` is the last round before.
    Unknown { end: Timestamp },
}

/// Rounds without an answer, so far.
#[derive(Debug, Clone, Copy)]
struct Silence {
    start: Timestamp,
    rounds: u32,
    router_answered: bool,
}

#[derive(Debug, Default)]
pub struct OutageDetector {
    last_round: Option<Timestamp>,
    /// The gateway through which a public host has answered. Some networks
    /// block pings; without this proof silence means nothing.
    proven: Option<Ipv4Addr>,
    /// Whether the router has ever answered a ping. Some never do.
    router_answers: bool,
    silence: Option<Silence>,
    open: bool,
}

impl OutageDetector {
    /// Reads one ping round. `connected` looks up whether this PC still has a
    /// network: without one it cannot tell anything about the internet. It is
    /// only called when an outage is about to begin.
    pub fn round(
        &mut self,
        at: Timestamp,
        gateway: Option<Ipv4Addr>,
        samples: &[Sample],
        connected: impl FnOnce() -> bool,
    ) -> Option<OutageChange> {
        let slept = self
            .last_round
            .filter(|last| at.0 - last.0 > MAX_PAUSE_MS || at.0 < last.0);
        self.last_round = Some(at);
        if let Some(end) = slept {
            self.silence = None;
            if std::mem::take(&mut self.open) {
                return Some(OutageChange::Unknown { end });
            }
        }

        let answered = |target: &str| samples.iter().any(|s| s.target == target && s.ms.is_some());
        let router = answered(TARGET_GATEWAY);
        self.router_answers |= router;
        if PUBLIC_TARGETS.iter().any(|t| answered(t)) {
            self.proven = gateway;
            self.silence = None;
            return std::mem::take(&mut self.open).then_some(OutageChange::Back { end: at });
        }
        if self.open {
            return None;
        }
        if gateway.is_none() || gateway != self.proven {
            self.silence = None;
            return None;
        }
        let s = self.silence.get_or_insert(Silence {
            start: at,
            rounds: 0,
            router_answered: false,
        });
        s.rounds += 1;
        s.router_answered |= router;
        let s = *s;
        if s.rounds < MIN_ROUNDS || at.0 - s.start.0 < MIN_MS {
            return None;
        }
        self.silence = None;
        if !connected() {
            return None;
        }
        self.open = true;
        let router_gone = self.router_answers && !s.router_answered;
        Some(OutageChange::Began {
            start: s.start,
            scope: if router_gone {
                OutageScope::Router
            } else {
                OutageScope::Internet
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lanhawk_core::SampleKind;

    const GW: Option<Ipv4Addr> = Some(Ipv4Addr::new(192, 168, 1, 1));

    /// One round every 10 s; `router` and `internet` say who answers.
    struct Net {
        d: OutageDetector,
        t: i64,
        gateway: Option<Ipv4Addr>,
        connected: bool,
    }

    impl Net {
        fn new() -> Net {
            Net {
                d: OutageDetector::default(),
                t: 0,
                gateway: GW,
                connected: true,
            }
        }

        fn round(&mut self, router: bool, internet: bool) -> Option<OutageChange> {
            self.t += 10_000;
            let sample = |target: &str, ok: bool| Sample {
                ts: Timestamp(self.t),
                target: target.into(),
                kind: SampleKind::Ping,
                ms: ok.then_some(5.0),
                jitter_ms: None,
                loss: None,
            };
            let samples = [
                sample(TARGET_GATEWAY, router),
                sample(PUBLIC_TARGETS[0], false),
                sample(PUBLIC_TARGETS[1], internet),
            ];
            let connected = self.connected;
            self.d
                .round(Timestamp(self.t), self.gateway, &samples, || connected)
        }
    }

    fn began(start: i64, scope: OutageScope) -> Option<OutageChange> {
        Some(OutageChange::Began {
            start: Timestamp(start),
            scope,
        })
    }

    #[test]
    fn outage_runs_from_the_first_miss_to_the_first_answer() {
        let mut n = Net::new();
        assert_eq!(n.round(true, true), None);
        assert_eq!(n.round(true, false), None);
        assert_eq!(n.round(true, false), None);
        assert_eq!(n.round(true, false), began(20_000, OutageScope::Internet));
        assert_eq!(n.round(true, false), None);
        assert_eq!(
            n.round(true, true),
            Some(OutageChange::Back {
                end: Timestamp(60_000)
            })
        );
        assert_eq!(n.round(true, true), None);
    }

    #[test]
    fn two_lost_rounds_are_packet_loss() {
        let mut n = Net::new();
        n.round(true, true);
        for _ in 0..5 {
            assert_eq!(n.round(true, false), None);
            assert_eq!(n.round(true, false), None);
            assert_eq!(n.round(true, true), None);
        }
    }

    #[test]
    fn many_fast_rounds_still_need_20_seconds() {
        let mut n = Net::new();
        n.round(true, true);
        let start = n.t + 1_000;
        for i in 0..25 {
            // Live mode: one round a second.
            n.t -= 9_000;
            let want = if i == 20 {
                began(start, OutageScope::Internet)
            } else {
                None
            };
            assert_eq!(n.round(true, false), want, "round {i}");
        }
    }

    #[test]
    fn slow_rounds_still_need_three_misses() {
        let mut n = Net::new();
        n.round(true, true);
        let start = n.t + 40_000;
        for want in [None, None, began(start, OutageScope::Internet)] {
            n.t += 30_000;
            assert_eq!(n.round(true, false), want);
        }
    }

    #[test]
    fn silent_router_is_named_only_if_it_used_to_answer() {
        for (answers, scope) in [(true, OutageScope::Router), (false, OutageScope::Internet)] {
            let mut n = Net::new();
            n.round(answers, true);
            n.round(false, false);
            n.round(false, false);
            assert_eq!(n.round(false, false), began(20_000, scope));
        }
    }

    #[test]
    fn no_outage_without_proof_that_pings_get_through() {
        let mut n = Net::new();
        for _ in 0..10 {
            assert_eq!(n.round(true, false), None);
        }
        // Proof from another network does not count here.
        n.round(true, true);
        n.gateway = Some(Ipv4Addr::new(10, 0, 0, 1));
        for _ in 0..10 {
            assert_eq!(n.round(true, false), None);
        }
    }

    #[test]
    fn silence_from_before_another_network_does_not_count() {
        let mut n = Net::new();
        n.round(true, true);
        n.round(true, false);
        n.round(true, false);
        n.gateway = Some(Ipv4Addr::new(10, 0, 0, 1));
        assert_eq!(n.round(true, false), None);
        n.gateway = GW;
        let start = n.t + 10_000;
        assert_eq!(n.round(true, false), None);
        assert_eq!(n.round(true, false), None);
        assert_eq!(n.round(true, false), began(start, OutageScope::Internet));
    }

    #[test]
    fn a_pc_without_a_network_reports_no_outage() {
        let mut n = Net::new();
        n.round(true, true);
        n.connected = false;
        for _ in 0..10 {
            assert_eq!(n.round(false, false), None);
        }
        n.gateway = None;
        n.connected = true;
        // Not even when something answered without a gateway.
        n.round(false, true);
        for _ in 0..10 {
            assert_eq!(n.round(false, false), None);
        }
    }

    #[test]
    fn a_long_pause_ends_an_outage_without_calling_it_back() {
        // Asleep for an hour or just over the limit, and the clock set back.
        for pause in [3_600_000, 60_001, -5_000] {
            let mut n = Net::new();
            n.round(true, true);
            for _ in 0..3 {
                n.round(true, false);
            }
            let end = Timestamp(n.t);
            n.t += pause - 10_000;
            assert_eq!(
                n.round(true, false),
                Some(OutageChange::Unknown { end }),
                "{pause}"
            );
            // Still down after waking: a new outage.
            let start = n.t + 10_000;
            assert_eq!(n.round(true, false), None);
            assert_eq!(n.round(true, false), None);
            assert_eq!(n.round(true, false), began(start, OutageScope::Internet));
        }
    }

    #[test]
    fn a_pause_of_a_minute_is_no_sleep() {
        let mut n = Net::new();
        n.round(true, true);
        for _ in 0..3 {
            n.round(true, false);
        }
        n.t += 50_000;
        assert_eq!(n.round(true, false), None);
    }

    #[test]
    fn rounds_missed_while_asleep_do_not_add_up() {
        let mut n = Net::new();
        n.round(true, true);
        n.round(true, false);
        n.round(true, false);
        n.t += 3_600_000;
        assert_eq!(n.round(true, false), None);
        assert_eq!(n.round(true, false), None);
    }
}
