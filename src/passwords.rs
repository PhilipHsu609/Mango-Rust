//! Password hashing, and protection against guessing passwords.

use std::collections::hash_map::RandomState;
use std::collections::HashMap;
use std::hash::BuildHasher;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use tokio::sync::{Semaphore, SemaphorePermit};

use crate::error::{Error, Result};

/// Wrong passwords in a row before a username has to wait.
const FREE_ATTEMPTS: u32 = 5;
/// The wait after that; each further wrong password doubles it.
const FIRST_WAIT: Duration = Duration::from_secs(30);
const LONGEST_WAIT: Duration = Duration::from_secs(300);
/// Wrong passwords are forgotten when none followed for this long.
const MEMORY: Duration = Duration::from_secs(3600);
/// How long a request may queue for a hashing slot.
const QUEUE_WAIT: Duration = Duration::from_secs(10);

/// Compared for unknown usernames, so that they take as long as known ones.
const NO_USER_HASH: &str = "$2b$12$/USW5keyCA1CxGFMdf6r7Ogfhs89f4pz5/YL4I4UqngGnKspcdAbK";

struct Failures {
    count: u32,
    last: Instant,
}

impl Failures {
    fn wait(&self) -> Duration {
        match self.count.checked_sub(FREE_ATTEMPTS) {
            Some(extra) => (FIRST_WAIT * 2u32.pow(extra.min(10))).min(LONGEST_WAIT),
            None => Duration::ZERO,
        }
    }
}

/// Checks and hashes passwords. Failures count per username only: behind a
/// proxy or container network, addresses cannot tell clients apart reliably.
/// Whoever is logged in stays logged in while their username has to wait.
pub struct Passwords {
    /// By hash of the username, so that long names take no memory.
    failures: Mutex<HashMap<u64, Failures>>,
    hasher: RandomState,
    /// bcrypt is slow on purpose: leave processor time for everything else.
    slots: Semaphore,
}

impl Default for Passwords {
    fn default() -> Self {
        let processors = std::thread::available_parallelism().map_or(1, usize::from);
        Self {
            failures: Mutex::default(),
            hasher: RandomState::new(),
            slots: Semaphore::new((processors / 2).max(1)),
        }
    }
}

impl Passwords {
    pub async fn hash(&self, password: &str) -> Result<String> {
        let _slot = self.slot().await?;
        let password = password.to_owned();
        run(move || bcrypt::hash(password, bcrypt::DEFAULT_COST)).await
    }

    /// Whether the password is right. `hash` is `None` for an unknown username,
    /// which behaves exactly like a wrong password.
    pub async fn verify(
        &self,
        username: &str,
        password: &str,
        hash: Option<String>,
    ) -> Result<bool> {
        self.check_wait(username)?;
        let _slot = self.slot().await?;
        // Attempts sent at the same time may have failed while this one queued.
        self.check_wait(username)?;

        let known = hash.is_some();
        let password = password.to_owned();
        let hash = hash.unwrap_or_else(|| NO_USER_HASH.to_owned());
        let matches = run(move || bcrypt::verify(password, &hash)).await? && known;
        self.record(username, matches);
        Ok(matches)
    }

    async fn slot(&self) -> Result<SemaphorePermit<'_>> {
        match tokio::time::timeout(QUEUE_WAIT, self.slots.acquire()).await {
            Ok(Ok(slot)) => Ok(slot),
            _ => Err(Error::TooManyAttempts(QUEUE_WAIT.as_secs())),
        }
    }

    fn check_wait(&self, username: &str) -> Result<()> {
        let key = self.hasher.hash_one(username);
        let left = self
            .failures()
            .get(&key)
            .map_or(Duration::ZERO, |failures| {
                failures.wait().saturating_sub(failures.last.elapsed())
            });
        if left.is_zero() {
            return Ok(());
        }
        Err(Error::TooManyAttempts(left.as_secs() + 1))
    }

    fn record(&self, username: &str, matches: bool) {
        let key = self.hasher.hash_one(username);
        let now = Instant::now();
        let mut failures = self.failures();
        failures.retain(|_, failures| now.duration_since(failures.last) < MEMORY);
        if matches {
            failures.remove(&key);
        } else {
            let entry = failures.entry(key).or_insert(Failures {
                count: 0,
                last: now,
            });
            entry.count = entry.count.saturating_add(1);
            entry.last = now;
        }
    }

    fn failures(&self) -> MutexGuard<'_, HashMap<u64, Failures>> {
        self.failures.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Run bcrypt without holding up the threads that answer requests.
async fn run<T: Send + 'static>(
    work: impl FnOnce() -> bcrypt::BcryptResult<T> + Send + 'static,
) -> Result<T> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|error| Error::Internal(format!("Task join error: {error}")))?
        .map_err(|error| Error::Internal(format!("Password hashing failed: {error}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quick_hash(password: &str) -> Option<String> {
        Some(bcrypt::hash(password, 4).unwrap())
    }

    #[tokio::test]
    async fn repeated_wrong_passwords_make_the_right_one_wait() {
        let passwords = Passwords::default();
        for _ in 0..FREE_ATTEMPTS {
            assert!(!passwords
                .verify("ann", "wrong", quick_hash("right"))
                .await
                .unwrap());
        }
        let blocked = passwords.verify("ann", "right", quick_hash("right")).await;
        assert!(matches!(blocked, Err(Error::TooManyAttempts(1..=30))));
        // Other users are not affected.
        assert!(passwords
            .verify("bob", "right", quick_hash("right"))
            .await
            .unwrap());
    }

    #[tokio::test]
    async fn attempts_sent_at_once_do_not_get_around_the_limit() {
        let passwords = std::sync::Arc::new(Passwords::default());
        let mut attempts = tokio::task::JoinSet::new();
        for _ in 0..100 {
            let passwords = passwords.clone();
            let hash = quick_hash("right");
            attempts.spawn(async move { passwords.verify("ann", "wrong", hash).await.is_ok() });
        }
        let checked = attempts
            .join_all()
            .await
            .into_iter()
            .filter(|ok| *ok)
            .count();
        let slots = passwords.slots.available_permits();
        assert!(
            checked < FREE_ATTEMPTS as usize + slots,
            "{checked} were checked"
        );
    }

    #[tokio::test]
    async fn the_right_password_clears_earlier_mistakes() {
        let passwords = Passwords::default();
        for _ in 0..3 {
            for _ in 1..FREE_ATTEMPTS {
                assert!(!passwords
                    .verify("ann", "wrong", quick_hash("right"))
                    .await
                    .unwrap());
            }
            assert!(passwords
                .verify("ann", "right", quick_hash("right"))
                .await
                .unwrap());
        }
    }

    #[tokio::test]
    async fn unknown_users_are_limited_too_and_never_match() {
        let passwords = Passwords::default();
        passwords.record("nobody", false);
        for _ in 1..FREE_ATTEMPTS {
            passwords.record("nobody", false);
        }
        assert!(passwords.verify("nobody", "", None).await.is_err());
        assert!(!passwords
            .verify("noone", "unknown user", None)
            .await
            .unwrap());
    }

    #[test]
    fn waits_grow_to_a_limit() {
        let wait = |count| {
            Failures {
                count,
                last: Instant::now(),
            }
            .wait()
            .as_secs()
        };
        assert_eq!(
            [4, 5, 6, 7, 8, 9, 10, u32::MAX].map(wait),
            [0, 30, 60, 120, 240, 300, 300, 300]
        );
    }
}
