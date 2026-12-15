use std::{
    sync::{OnceLock, RwLock},
    time::{Duration, Instant},
};

/// Sessions one user may hold; a new login past this drops their oldest.
pub const MAX_SESSIONS_PER_USER: usize = 10;

static SESSIONS: OnceLock<RwLock<Sessions>> = OnceLock::new();

pub fn get_sessions() -> &'static RwLock<Sessions> {
    SESSIONS.get_or_init(|| RwLock::new(Sessions::default()))
}

pub struct Session {
    pub username: String,
    pub token: String,
    created_at: Instant,
    last_seen: Instant,
}

impl Session {
    pub fn new(username: String, token: String) -> Self {
        let now = Instant::now();
        Self {
            username,
            token,
            created_at: now,
            last_seen: now,
        }
    }

    fn is_expired(&self, idle: Duration, ttl: Duration) -> bool {
        let now = Instant::now();
        now.duration_since(self.last_seen) > idle || now.duration_since(self.created_at) > ttl
    }
}

// hand-written so `{:?}` never prints the bearer token
impl std::fmt::Debug for Session {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.debug_struct("Session")
            .field("username", &self.username)
            .field("token", &"[redacted]")
            .field("created_at", &self.created_at)
            .field("last_seen", &self.last_seen)
            .finish()
    }
}

#[derive(Default)]
pub struct Sessions {
    inner: std::collections::HashMap<String, Session>,
}

// the map is keyed by token, so list only the (redacted) sessions
impl std::fmt::Debug for Sessions {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.debug_list().entries(self.inner.values()).finish()
    }
}

impl Sessions {
    pub fn insert(&mut self, session: Session) {
        while self
            .inner
            .values()
            .filter(|s| s.username == session.username)
            .count()
            >= MAX_SESSIONS_PER_USER
        {
            let Some(oldest) = self
                .inner
                .values()
                .filter(|s| s.username == session.username)
                .min_by_key(|s| s.created_at)
                .map(|s| s.token.clone())
            else {
                break;
            };
            self.inner.remove(&oldest);
        }
        self.inner.insert(session.token.clone(), session);
    }

    /// The only read path auth should use — touches `last_seen`, evicts if expired.
    pub fn get_valid(&mut self, token: &str, idle: Duration, ttl: Duration) -> Option<&Session> {
        if self.inner.get(token)?.is_expired(idle, ttl) {
            self.inner.remove(token);
            return None;
        }
        let session = self.inner.get_mut(token)?;
        session.last_seen = Instant::now();
        Some(session)
    }

    pub fn remove_by_token(&mut self, token: &str) -> bool {
        self.inner.remove(token).is_some()
    }

    /// Drops the sessions of users no longer in users.json.
    pub fn remove_unknown_users(&mut self, users: &crate::config::Users) {
        self.inner.retain(|_, s| users.find(&s.username).is_some());
    }

    fn retain_valid(&mut self, idle: Duration, ttl: Duration) {
        self.inner.retain(|_, s| !s.is_expired(idle, ttl));
    }
}

pub fn spawn_session_reaper(
    idle: Duration,
    ttl: Duration,
    cancel: tokio_util::sync::CancellationToken,
) {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(300));
        let mut users = crate::config::subscribe_users();
        loop {
            tokio::select! {
                _ = tick.tick() => {
                    if let Ok(mut sessions) = get_sessions().write() {
                        sessions.retain_valid(idle, ttl);
                    }
                }
                Ok(()) = users.changed() => {
                    let snapshot = users.borrow_and_update().clone();
                    if let (Some(users), Ok(mut sessions)) = (snapshot, get_sessions().write()) {
                        sessions.remove_unknown_users(&users);
                    }
                }
                () = cancel.cancelled() => break,
            }
        }
    });
}

#[cfg(test)]
#[path = "session_tests.rs"]
mod tests;
