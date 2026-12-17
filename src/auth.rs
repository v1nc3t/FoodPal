//! Optional password protection: one shared password (`FOODPAL_PASSWORD`) and sign-in sessions kept in memory.
//! Without a password nothing here is active and the app is open to everyone who can reach it.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

pub const COOKIE: &str = "foodpal_session";
const SESSION_DAYS: u64 = 30;
const SESSION_TTL: Duration = Duration::from_secs(SESSION_DAYS * 24 * 60 * 60);

pub struct Auth {
    /// None: protection is off.
    password: Option<String>,
    // shortcut: sessions live in memory, so a restart signs everyone out; a table in the database would keep them.
    sessions: Mutex<HashMap<String, Instant>>,
}

impl Auth {
    pub fn new(password: Option<String>) -> Auth {
        Auth {
            password: password.filter(|p| !p.is_empty()),
            sessions: Mutex::new(HashMap::new()),
        }
    }

    pub fn enabled(&self) -> bool {
        self.password.is_some()
    }

    fn sessions(&self) -> MutexGuard<'_, HashMap<String, Instant>> {
        self.sessions.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// True if protection is on and `given` is the password. Takes the same time wherever the first difference is.
    pub fn password_ok(&self, given: &str) -> bool {
        self.password
            .as_ref()
            .is_some_and(|p| constant_time_eq(p.as_bytes(), given.as_bytes()))
    }

    /// Starts a session and returns its token (64 hex digits from 32 random bytes).
    pub fn sign_in(&self) -> Result<String, getrandom::Error> {
        let mut bytes = [0u8; 32];
        getrandom::fill(&mut bytes)?;
        let token: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        let mut sessions = self.sessions();
        sessions.retain(|_, started| started.elapsed() < SESSION_TTL); // expired ones would pile up otherwise
        sessions.insert(token.clone(), Instant::now());
        Ok(token)
    }

    /// True if `token` belongs to a session that has not expired.
    pub fn signed_in(&self, token: &str) -> bool {
        let mut sessions = self.sessions();
        match sessions.get(token) {
            Some(started) if started.elapsed() < SESSION_TTL => true,
            Some(_) => {
                sessions.remove(token);
                false
            }
            None => false,
        }
    }

    pub fn sign_out(&self, token: &str) {
        self.sessions().remove(token);
    }
}

/// Equality that does not stop at the first difference, so the time it takes says nothing about how much of a guess was right.
/// The length is not hidden (the loop runs to the longer of the two), which is fine for a password.
pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    let mut diff = a.len() ^ b.len();
    for i in 0..a.len().max(b.len()) {
        let (x, y) = (a.get(i).copied().unwrap_or(0), b.get(i).copied().unwrap_or(0));
        diff |= usize::from(std::hint::black_box(x ^ y));
    }
    diff == 0
}

/// The session token from a `Cookie` header.
pub fn token_from_cookies(header: &str) -> Option<&str> {
    header
        .split(';')
        .filter_map(|c| c.trim().split_once('='))
        .find(|(name, _)| *name == COOKIE)
        .map(|(_, token)| token.trim())
        .filter(|t| !t.is_empty())
}

/// The `Set-Cookie` value that starts a session. `secure` adds the Secure flag (when the request came in over HTTPS).
// shortcut: no Secure flag unless a reverse proxy says "X-Forwarded-Proto: https"; the app itself speaks plain HTTP.
pub fn session_cookie(token: &str, secure: bool) -> String {
    format!(
        "{COOKIE}={token}; HttpOnly; SameSite=Lax; Path=/; Max-Age={}{}",
        SESSION_TTL.as_secs(),
        if secure { "; Secure" } else { "" }
    )
}

/// The `Set-Cookie` value that removes the session cookie from the browser.
pub fn clear_cookie(secure: bool) -> String {
    format!(
        "{COOKIE}=; HttpOnly; SameSite=Lax; Path=/; Max-Age=0{}",
        if secure { "; Secure" } else { "" }
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constant_time_comparison_is_plain_equality() {
        assert!(constant_time_eq(b"", b""));
        assert!(constant_time_eq(b"correct horse", b"correct horse"));
        for wrong in [&b"correct horsf"[..], b"Correct horse", b"correct hors", b"correct horse!", b"", b"\0"] {
            assert!(!constant_time_eq(b"correct horse", wrong), "{wrong:?}");
        }
        assert!(!constant_time_eq(b"", b"x"));
        assert!(!constant_time_eq(b"a", b"a\0"), "a trailing NUL is a difference");
        assert!(constant_time_eq("p\u{e4}ss".as_bytes(), "p\u{e4}ss".as_bytes()));
    }

    #[test]
    fn password_check() {
        let on = Auth::new(Some("s3cret".into()));
        assert!(on.enabled());
        assert!(on.password_ok("s3cret"));
        assert!(!on.password_ok("S3cret"));
        assert!(!on.password_ok(""));
        assert!(!on.password_ok("s3cret "));
        // No password, or an empty one, means protection is off and no guess "works".
        for off in [Auth::new(None), Auth::new(Some(String::new()))] {
            assert!(!off.enabled());
            assert!(!off.password_ok(""));
            assert!(!off.password_ok("s3cret"));
        }
    }

    #[test]
    fn sessions_start_and_end() {
        let auth = Auth::new(Some("pw".into()));
        let (a, b) = (auth.sign_in().unwrap(), auth.sign_in().unwrap());
        assert_ne!(a, b);
        assert_eq!(a.len(), 64);
        assert!(a.bytes().all(|c| c.is_ascii_hexdigit()));
        assert!(auth.signed_in(&a) && auth.signed_in(&b));
        assert!(!auth.signed_in(""));
        assert!(!auth.signed_in("0123"));
        assert!(!auth.signed_in(&a.to_uppercase()), "tokens are matched exactly");
        auth.sign_out(&a);
        assert!(!auth.signed_in(&a));
        assert!(auth.signed_in(&b), "other sessions stay");
        auth.sign_out(&a); // signing out twice is fine
    }

    #[test]
    fn expired_sessions_are_refused_and_dropped() {
        let auth = Auth::new(Some("pw".into()));
        let token = auth.sign_in().unwrap();
        let long_ago = Instant::now().checked_sub(SESSION_TTL + Duration::from_secs(1));
        // Only testable where the clock has run longer than 30 days (Instant counts from boot on some systems).
        if let Some(long_ago) = long_ago {
            auth.sessions().insert(token.clone(), long_ago);
            assert!(!auth.signed_in(&token));
            assert!(auth.sessions().is_empty());
        }
    }

    #[test]
    fn session_token_is_read_from_the_cookie_header() {
        assert_eq!(token_from_cookies("foodpal_session=abc"), Some("abc"));
        assert_eq!(token_from_cookies("theme=x; foodpal_session=abc; other=1"), Some("abc"));
        assert_eq!(token_from_cookies("  foodpal_session = abc "), None, "the name must match exactly");
        assert_eq!(token_from_cookies("foodpal_session=abc==; x=1"), Some("abc=="));
        assert_eq!(token_from_cookies("foodpal_session="), None);
        assert_eq!(token_from_cookies("xfoodpal_session=abc"), None);
        assert_eq!(token_from_cookies("a=b"), None);
        assert_eq!(token_from_cookies(""), None);
    }

    #[test]
    fn cookies_have_the_required_attributes() {
        let c = session_cookie("tok", false);
        assert_eq!(c, "foodpal_session=tok; HttpOnly; SameSite=Lax; Path=/; Max-Age=2592000");
        assert!(session_cookie("tok", true).ends_with("; Secure"));
        let gone = clear_cookie(false);
        assert!(gone.starts_with("foodpal_session=;") && gone.contains("Max-Age=0"));
    }
}
