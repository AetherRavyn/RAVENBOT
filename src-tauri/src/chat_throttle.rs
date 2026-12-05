//! Per-conversation inbound rate limits for the native chat adapters.
//!
//! The platforms rate-limit outbound sends, but a paired chat can still spam a
//! local bot. One run per conversation is already enforced while a run is
//! active; this limiter bounds the message handling rate after a run finishes
//! and bounds pairing/command floods.
//!
//! Pairing attempts get a stricter, dedicated limiter
//! ([`allow_pairing_attempt`]) mirroring the remote listener's pairing caps
//! in `crates/remote/src/lib.rs`: 5 attempts per minute per conversation
//! (the chat equivalent of per-IP) and 30 per minute globally across all
//! providers/conversations. The counters are in-memory, so a restart resets
//! them; the durable backstop is the per-code failed-attempt burn in the
//! database (`MAX_CHAT_PAIRING_FAILURES`, migration 088), which survives
//! restarts. This limiter only gates attempts before the database consume;
//! the generic 30/minute message throttle above still applies to all chat
//! traffic, pairing included.

use std::collections::{HashMap, VecDeque};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

pub struct ChatThrottle {
    limit: usize,
    window: Duration,
    hits: Mutex<HashMap<String, VecDeque<Instant>>>,
}

impl ChatThrottle {
    pub fn new(limit: usize, window: Duration) -> Self {
        Self {
            limit,
            window,
            hits: Mutex::new(HashMap::new()),
        }
    }

    pub fn allow(&self, key: &str) -> bool {
        let now = Instant::now();
        let Ok(mut hits) = self.hits.lock() else {
            return false;
        };
        let queue = hits.entry(key.to_string()).or_default();
        while queue
            .front()
            .is_some_and(|instant| now.duration_since(*instant) >= self.window)
        {
            queue.pop_front();
        }
        if queue.len() >= self.limit {
            return false;
        }
        queue.push_back(now);
        if hits.len() > 4_096 {
            hits.retain(|_, queue| !queue.is_empty());
        }
        true
    }
}

static TELEGRAM: OnceLock<ChatThrottle> = OnceLock::new();
static SLACK: OnceLock<ChatThrottle> = OnceLock::new();
static DISCORD: OnceLock<ChatThrottle> = OnceLock::new();
static WHATSAPP: OnceLock<ChatThrottle> = OnceLock::new();
static TEAMS: OnceLock<ChatThrottle> = OnceLock::new();

fn throttle(provider: &str) -> Option<&'static ChatThrottle> {
    let cell = match provider {
        "telegram" => &TELEGRAM,
        "slack" => &SLACK,
        "discord" => &DISCORD,
        "whatsapp" => &WHATSAPP,
        "teams" => &TEAMS,
        _ => return None,
    };
    Some(cell.get_or_init(|| ChatThrottle::new(30, Duration::from_secs(60))))
}

/// Returns false when this conversation has sent more than 30 messages in the
/// last minute. Callers silently drop the excess to avoid amplifying a flood.
pub fn allow(provider: &str, conversation: &str) -> bool {
    throttle(provider)
        .map(|throttle| throttle.allow(conversation))
        .unwrap_or(true)
}

/// Pairing caps, mirroring the remote listener (`MAX_PAIRING_ATTEMPTS_PER_MINUTE`
/// and `MAX_GLOBAL_PAIRING_ATTEMPTS_PER_MINUTE` in `crates/remote/src/lib.rs`).
pub const MAX_PAIRING_ATTEMPTS_PER_MINUTE: usize = 5;
pub const MAX_GLOBAL_PAIRING_ATTEMPTS_PER_MINUTE: usize = 30;

/// Pairing-attempt limiter built from the same [`ChatThrottle`] windows as
/// the generic message limiter: one per-conversation window plus one global
/// window shared across providers. Checks are sequential, so an attempt
/// refused by the second window may already have consumed per-conversation
/// quota (and vice versa) — the conservative direction for a guess counter.
pub struct PairingThrottle {
    per_conversation: ChatThrottle,
    global: ChatThrottle,
}

impl PairingThrottle {
    pub fn new(per_conversation: usize, global: usize, window: Duration) -> Self {
        Self {
            per_conversation: ChatThrottle::new(per_conversation, window),
            global: ChatThrottle::new(global, window),
        }
    }

    pub fn allow(&self, provider: &str, conversation: &str) -> bool {
        let key = format!("{provider}:{conversation}");
        self.per_conversation.allow(&key) && self.global.allow("pairing")
    }
}

static PAIRING: OnceLock<PairingThrottle> = OnceLock::new();

fn pairing_throttle() -> &'static PairingThrottle {
    PAIRING.get_or_init(|| {
        PairingThrottle::new(
            MAX_PAIRING_ATTEMPTS_PER_MINUTE,
            MAX_GLOBAL_PAIRING_ATTEMPTS_PER_MINUTE,
            Duration::from_secs(60),
        )
    })
}

/// Returns false when pairing attempts from this conversation (or globally)
/// exceed the caps above in the last minute. Adapters call this before
/// consuming a pairing code and treat a refusal like an invalid code, so a
/// throttled guess never reaches the database.
pub fn allow_pairing_attempt(provider: &str, conversation: &str) -> bool {
    pairing_throttle().allow(provider, conversation)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_conversation_is_limited_but_other_conversations_are_not() {
        let throttle = ChatThrottle::new(2, Duration::from_secs(60));
        assert!(throttle.allow("a"));
        assert!(throttle.allow("a"));
        assert!(!throttle.allow("a"));
        assert!(throttle.allow("b"));
    }

    #[test]
    fn pairing_attempts_are_capped_per_conversation() {
        let throttle = PairingThrottle::new(2, 100, Duration::from_secs(60));
        assert!(throttle.allow("telegram", "42"));
        assert!(throttle.allow("telegram", "42"));
        assert!(!throttle.allow("telegram", "42"));
        // Another conversation, or the same id on another provider, is a
        // different counter.
        assert!(throttle.allow("telegram", "43"));
        assert!(throttle.allow("slack", "42"));
    }

    #[test]
    fn pairing_attempts_are_capped_globally_across_providers() {
        let throttle = PairingThrottle::new(100, 3, Duration::from_secs(60));
        assert!(throttle.allow("telegram", "a"));
        assert!(throttle.allow("slack", "b"));
        assert!(throttle.allow("discord", "c"));
        assert!(!throttle.allow("whatsapp", "d"));
        assert!(!throttle.allow("teams", "e"));
    }

    #[test]
    fn the_window_expires() {
        let throttle = ChatThrottle::new(1, Duration::from_millis(10));
        assert!(throttle.allow("a"));
        assert!(!throttle.allow("a"));
        std::thread::sleep(Duration::from_millis(20));
        assert!(throttle.allow("a"));
    }
}
