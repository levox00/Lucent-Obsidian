//! Return from software rendering after a driver update. Keep DXGI enumeration off the event loop.

use lucent_core::win32::telemetry::graphics_cards;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

type Card = (i32, u32);
const SETTLE: Duration = Duration::from_secs(5);

struct Candidate {
    initial: Option<Vec<Card>>,
    seen: Option<(Card, Instant)>,
}

impl Candidate {
    fn ready(&mut self, cards: Option<Vec<Card>>, now: Instant) -> bool {
        let Some(cards) = cards else {
            self.seen = None;
            return false;
        };
        let Some(initial) = &self.initial else {
            // If DXGI failed at startup, establish a baseline first. Never retry a rejected card in a loop.
            self.initial = Some(cards);
            return false;
        };
        if let Some((id, since)) = self.seen {
            if cards.contains(&id) {
                return now.duration_since(since) >= SETTLE;
            }
        }
        self.seen = cards.into_iter().find(|card| !initial.contains(card)).map(|id| (id, now));
        false
    }
}

pub struct Recovery {
    candidate: Candidate,
    samples: Option<Receiver<Option<Vec<Card>>>>,
}

impl Recovery {
    /// Called once before the event loop starts, before selecting the renderer.
    pub fn new() -> Self {
        Self { candidate: Candidate { initial: graphics_cards(), seen: None }, samples: None }
    }

    /// The worker only exists during software fallback. Dropping the receiver stops it on its next sample.
    pub fn tick(&mut self, fallback: bool) -> bool {
        if !fallback {
            self.samples = None;
            self.candidate.seen = None;
            return false;
        }
        if self.samples.is_none() {
            let (tx, rx) = mpsc::sync_channel(1);
            if std::thread::Builder::new().name("gpu-recovery".into()).spawn(move || {
                while tx.send(graphics_cards()).is_ok() {
                    std::thread::sleep(Duration::from_secs(2));
                }
            }).is_ok() {
                self.samples = Some(rx);
            }
            return false;
        }
        match self.samples.as_ref().unwrap().try_recv() {
            Ok(cards) => self.candidate.ready(cards, Instant::now()),
            Err(TryRecvError::Disconnected) => {
                self.samples = None;
                self.candidate.seen = None;
                false
            }
            Err(TryRecvError::Empty) => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gpu_recovery_requires_the_same_new_card_for_five_seconds() {
        let mut c = Candidate { initial: Some(vec![(0, 7)]), seen: None };
        let start = Instant::now();
        let at = |s| start + Duration::from_secs(s);
        let card = |n| Some(vec![(0, n)]);
        assert!(!c.ready(card(7), start));
        assert!(!c.ready(card(7), at(8)));
        assert!(!c.ready(card(9), at(9)));
        assert!(!c.ready(card(9), at(13)));
        assert!(!c.ready(None, at(14)));
        assert!(!c.ready(card(9), at(15)));
        assert!(!c.ready(card(11), at(20)));
        assert!(c.ready(card(11), at(25)));
        assert!(!c.ready(Some(vec![]), at(26)));
    }

    #[test]
    fn gpu_recovery_resets_while_gaming_and_handles_a_missing_baseline() {
        let mut r = Recovery { candidate: Candidate { initial: None, seen: None }, samples: None };
        let start = Instant::now();
        assert!(!r.candidate.ready(Some(vec![(0, 1)]), start));
        assert!(!r.candidate.ready(Some(vec![(0, 1)]), start + SETTLE));
        assert!(!r.candidate.ready(Some(vec![(0, 2)]), start + SETTLE));
        assert!(!r.tick(false));
        assert!(!r.candidate.ready(Some(vec![(0, 2)]), start + SETTLE * 2));
    }
}
