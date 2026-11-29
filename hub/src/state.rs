use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use object_store::ObjectStore;
use object_store::multipart::MultipartStore;
use sqlx::PgPool;
use tokio::sync::Semaphore;

use crate::config::Config;
use crate::crypto::Crypto;

#[derive(Clone)]
pub struct AppState {
    pub db: PgPool,
    pub cfg: Arc<Config>,
    pub store: Arc<dyn ObjectStore>,
    /// The same storage through its low-level multipart API (chunked upload sessions, `api::uploads`).
    pub multipart: Arc<dyn MultipartStore>,
    pub http: reqwest::Client,
    pub crypto: Arc<Crypto>,
    /// Failed logins per e-mail address.
    pub login_limiter: Arc<LoginLimiter>,
    /// Failed logins per client IP (peer address of the TCP connection).
    pub ip_limiter: Arc<LoginLimiter>,
    /// Bounds concurrent Argon2 work (login verification and password hashing) to roughly the number of CPUs.
    pub password_permits: Arc<Semaphore>,
}

impl AppState {
    pub fn new<S: ObjectStore + MultipartStore>(db: PgPool, cfg: Config, store: Arc<S>) -> Self {
        let crypto = Arc::new(Crypto::new(&cfg.token_key));
        let http = reqwest::Client::builder()
            .user_agent(concat!("fanout-hub/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(Duration::from_secs(15))
            // Overall default; long uploads override this per request.
            .timeout(Duration::from_secs(60))
            .build()
            .expect("http client");
        let cpus = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).max(1);
        AppState {
            db,
            cfg: Arc::new(cfg),
            store: store.clone(),
            multipart: store,
            http,
            crypto,
            login_limiter: Arc::new(LoginLimiter::new(MAX_FAILURES_PER_EMAIL)),
            ip_limiter: Arc::new(LoginLimiter::new(MAX_FAILURES_PER_IP)),
            password_permits: Arc::new(Semaphore::new(cpus)),
        }
    }
}

const MAX_FAILURES_PER_EMAIL: u32 = 5;
/// Generous because several users may share one address (NAT, a reverse proxy in front of the Hub).
const MAX_FAILURES_PER_IP: u32 = 100;
const LOCK_WINDOW: Duration = Duration::from_secs(15 * 60);
/// Above this many entries expired ones are pruned on every new attempt.
const PRUNE_THRESHOLD: usize = 1024;
/// Hard cap on tracked keys; the oldest entry is evicted beyond it.
const MAX_ENTRIES: usize = 100_000;

/// Counts login attempts per key (e-mail or IP) and locks the key for 15 minutes once `max` attempts failed
/// (in memory; resets when the Hub restarts). Attempts are reserved *before* the password is verified so parallel
/// requests cannot overshoot the limit.
pub struct LoginLimiter {
    max: u32,
    attempts: Mutex<HashMap<String, (u32, Instant)>>,
}

impl Default for LoginLimiter {
    fn default() -> Self {
        LoginLimiter::new(MAX_FAILURES_PER_EMAIL)
    }
}

impl LoginLimiter {
    pub fn new(max: u32) -> Self {
        LoginLimiter { max, attempts: Mutex::new(HashMap::new()) }
    }

    fn map(&self) -> std::sync::MutexGuard<'_, HashMap<String, (u32, Instant)>> {
        self.attempts.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn is_locked(&self, key: &str) -> bool {
        let map = self.map();
        map.get(key).is_some_and(|(count, since)| since.elapsed() < LOCK_WINDOW && *count >= self.max)
    }

    /// Reserves one attempt. Returns `false` (and reserves nothing) when the key is locked.
    pub fn try_reserve(&self, key: &str) -> bool {
        let mut map = self.map();
        if map.len() >= PRUNE_THRESHOLD && !map.contains_key(key) {
            map.retain(|_, (_, since)| since.elapsed() < LOCK_WINDOW);
            if map.len() >= MAX_ENTRIES
                && let Some(oldest) = map.iter().min_by_key(|(_, (_, since))| *since).map(|(k, _)| k.clone())
            {
                map.remove(&oldest);
            }
        }
        let entry = map.entry(key.to_owned()).or_insert((0, Instant::now()));
        if entry.1.elapsed() >= LOCK_WINDOW {
            *entry = (0, Instant::now());
        }
        if entry.0 >= self.max {
            return false;
        }
        entry.0 += 1;
        true
    }

    /// Gives back one reserved attempt (the attempt did not count as a failure).
    pub fn release(&self, key: &str) {
        let mut map = self.map();
        if let Some(entry) = map.get_mut(key) {
            entry.0 = entry.0.saturating_sub(1);
            if entry.0 == 0 {
                map.remove(key);
            }
        }
    }

    /// Records a failure without a prior reservation.
    pub fn fail(&self, key: &str) {
        let _ = self.try_reserve(key);
    }

    pub fn reset(&self, key: &str) {
        self.map().remove(key);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reserves_up_to_the_limit() {
        let l = LoginLimiter::new(3);
        assert!(l.try_reserve("a") && l.try_reserve("a") && l.try_reserve("a"));
        assert!(!l.try_reserve("a"));
        assert!(l.is_locked("a"));
        l.release("a");
        assert!(!l.is_locked("a"));
        l.reset("a");
        assert!(l.try_reserve("a"));
        assert!(!l.is_locked("b"));
    }
}
