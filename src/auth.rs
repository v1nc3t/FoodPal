//! Accounts and sign-in. Every page needs a signed-in account; everyone signed in shares the same recipes.
//! Passwords are kept as Argon2id hashes. Sessions are rows in the database that hold only a hash of their token,
//! so a restart signs nobody out and a copy of the database gives no way in. While there are no accounts,
//! FoodPal prints a one-time setup code and `/setup` creates the first admin with it.

use argon2::{Argon2, Params, PasswordHasher, PasswordVerifier};
use blake2::{Blake2b256, Digest};
use rusqlite::{Connection, OptionalExtension, Result, Row, params};
use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard};
use std::time::{Duration, Instant};

pub const COOKIE: &str = "foodpal_session";
const SESSION_SECS: i64 = 30 * 24 * 60 * 60;

pub const USERNAME_MAX: usize = 32;
pub const PASSWORD_MIN: usize = 8;
pub const PASSWORD_MAX: usize = 128;

/// A signed-in person. The gate puts it on every request that gets past it.
#[derive(Clone, Debug, PartialEq)]
pub struct Account {
    pub id: i64,
    pub username: String,
    /// Admins can add and remove people and download backups.
    pub admin: bool,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    // A poisoned lock only means a thread panicked while holding it; the data is still usable.
    m.lock().unwrap_or_else(|e| e.into_inner())
}

// ---------- passwords ----------

/// One hash at a time: each one takes about 19 MiB of memory, so a burst of sign-ins cannot exhaust it.
static HASHING: Mutex<()> = Mutex::new(());

fn argon2() -> Argon2<'static> {
    // Tests use the smallest cost so they stay fast. A stored hash carries its own parameters, so either verifies.
    if cfg!(test) {
        Argon2::from(Params::new(Params::MIN_M_COST, 1, 1, None).expect("valid Argon2 parameters"))
    } else {
        Argon2::default() // Argon2id, 19 MiB, 2 passes: the OWASP recommendation
    }
}

/// An Argon2id hash of `password` with a new random salt, as a PHC string ("$argon2id$v=19$...").
pub fn hash_password(password: &str) -> std::result::Result<String, String> {
    let _one_at_a_time = lock(&HASHING);
    argon2()
        .hash_password(password.as_bytes())
        .map(|h| h.to_string())
        .map_err(|e| format!("could not hash the password: {e}"))
}

/// True if `password` matches `hash`. A hash that cannot be read never matches.
pub fn verify_password(password: &str, hash: &str) -> bool {
    let _one_at_a_time = lock(&HASHING);
    argon2().verify_password(password.as_bytes(), hash).is_ok()
}

/// Checked when a username does not exist, so that answer takes as long as a wrong password.
static DUMMY_HASH: LazyLock<String> = LazyLock::new(|| hash_password("no account has this").unwrap_or_default());

/// Requests take turns before they start a hash, waiting without holding a thread. Otherwise every waiting request
/// would park a thread of the blocking pool, and each thread keeps its own 19 MiB once it has hashed (glibc arenas):
/// a burst of 15 sign-ins grew the server by 270 MB.
static HASH_TURN: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);

/// Requests waiting for the hash turn. The sign-in limits count per name and per address, not in all, so without a cap
/// a flood from many addresses would queue without end.
static WAITING: AtomicUsize = AtomicUsize::new(0);
const MAX_WAITING: usize = 16;

/// Too many requests already wait for a hash.
#[derive(Debug)]
pub struct Busy;

impl std::fmt::Display for Busy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("FoodPal is busy. Try again in a moment.")
    }
}

/// A place in a queue; dropping it gives the place back, also when its request is dropped while it waits.
struct Waiting<'a>(&'a AtomicUsize);

impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

/// A place in `queue`, unless `max` requests already wait there.
fn join(queue: &AtomicUsize, max: usize) -> Option<Waiting<'_>> {
    let before = queue.fetch_add(1, Ordering::Relaxed);
    let place = Waiting(queue);
    (before < max).then_some(place)
}

/// The turn to hash. The caller moves it into the blocking task, so a request dropped while its hash runs still
/// holds the turn until the hash is done.
async fn hash_turn() -> std::result::Result<tokio::sync::SemaphorePermit<'static>, Busy> {
    let _place = join(&WAITING, MAX_WAITING).ok_or(Busy)?;
    HASH_TURN.acquire().await.map_err(|_| Busy)
}

/// `hash_password` off the async threads (it takes tens of milliseconds of CPU).
pub async fn hash_blocking(password: String) -> std::result::Result<String, String> {
    let turn = hash_turn().await.map_err(|e| e.to_string())?;
    tokio::task::spawn_blocking(move || {
        let _turn = turn;
        hash_password(&password)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// `verify_password` off the async threads. No hash (no such account) is checked against a dummy and is always false.
pub async fn verify_blocking(password: String, hash: Option<String>) -> std::result::Result<bool, Busy> {
    let turn = hash_turn().await?;
    Ok(tokio::task::spawn_blocking(move || {
        let _turn = turn;
        match hash {
            Some(h) => verify_password(&password, &h),
            None => {
                verify_password(&password, &DUMMY_HASH);
                false
            }
        }
    })
    .await
    .unwrap_or(false))
}

/// A username as stored: 1 to 32 ASCII letters, digits, dots, dashes or underscores, without surrounding spaces.
/// Names are unique ignoring case.
pub fn clean_username(raw: &str) -> std::result::Result<&str, &'static str> {
    let name = raw.trim();
    let ok = (1..=USERNAME_MAX).contains(&name.len())
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b));
    if ok { Ok(name) } else { Err("Use 1 to 32 letters, digits, dots, dashes or underscores for the username.") }
}

/// A new password must be 8 to 128 characters long; `confirm` must repeat it.
pub fn check_new_password(password: &str, confirm: &str) -> std::result::Result<(), &'static str> {
    let n = password.chars().count();
    if n < PASSWORD_MIN {
        Err("Use at least 8 characters for the password.")
    } else if n > PASSWORD_MAX {
        Err("Use at most 128 characters for the password.")
    } else if password != confirm {
        Err("The two passwords are not the same.")
    } else {
        Ok(())
    }
}

// ---------- random codes ----------

/// 32 characters without 0/O and 1/I, so a code read from a screen is typed right. 256 is a multiple of 32, so `byte % 32`
/// picks each one equally often.
const CODE_ALPHABET: &[u8; 32] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";

/// `n` random characters (5 bits each) in groups of four: "ABCD-EFGH-JKLM".
pub fn random_code(n: usize) -> std::result::Result<String, getrandom::Error> {
    let mut bytes = vec![0u8; n];
    getrandom::fill(&mut bytes)?;
    let chars: Vec<u8> = bytes.iter().map(|b| CODE_ALPHABET[usize::from(b % 32)]).collect();
    Ok(chars
        .chunks(4)
        .map(|c| String::from_utf8_lossy(c).into_owned())
        .collect::<Vec<_>>()
        .join("-"))
}

/// A new session token: 64 hex digits from 32 random bytes.
pub fn new_token() -> std::result::Result<String, getrandom::Error> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes)?;
    Ok(hex(&bytes))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// What the database keeps instead of the token.
fn token_hash(token: &str) -> String {
    hex(&Blake2b256::digest(token.as_bytes()))
}

/// Equality that does not stop at the first difference, so the time it takes says nothing about how much of a guess was right.
/// The length is not hidden (the loop runs to the longer of the two), which is fine for a code.
pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    let mut diff = a.len() ^ b.len();
    for i in 0..a.len().max(b.len()) {
        let (x, y) = (a.get(i).copied().unwrap_or(0), b.get(i).copied().unwrap_or(0));
        diff |= usize::from(std::hint::black_box(x ^ y));
    }
    diff == 0
}

// ---------- accounts ----------

fn account_row(r: &Row) -> Result<Account> {
    Ok(Account { id: r.get(0)?, username: r.get(1)?, admin: r.get(2)? })
}

pub fn account_count(c: &Connection) -> Result<i64> {
    c.query_row("SELECT COUNT(*) FROM account", [], |r| r.get(0))
}

/// Everyone, by name.
pub fn accounts(c: &Connection) -> Result<Vec<Account>> {
    c.prepare("SELECT id, username, admin FROM account ORDER BY username COLLATE NOCASE")?
        .query_map([], account_row)?
        .collect()
}

pub fn account(c: &Connection, id: i64) -> Result<Option<Account>> {
    c.query_row("SELECT id, username, admin FROM account WHERE id = ?1", [id], account_row).optional()
}

/// The account named `username` (ignoring case) and its password hash, for signing in.
pub fn login_record(c: &Connection, username: &str) -> Result<Option<(Account, String)>> {
    c.query_row(
        "SELECT id, username, admin, password_hash FROM account WHERE username = ?1",
        [username],
        |r| Ok((account_row(r)?, r.get(3)?)),
    )
    .optional()
}

pub fn password_hash(c: &Connection, id: i64) -> Result<Option<String>> {
    c.query_row("SELECT password_hash FROM account WHERE id = ?1", [id], |r| r.get(0)).optional()
}

/// A name that is taken (ignoring case) is a constraint error.
pub fn create_account(c: &Connection, username: &str, hash: &str, admin: bool) -> Result<i64> {
    c.execute(
        "INSERT INTO account (username, password_hash, admin) VALUES (?1, ?2, ?3)",
        params![username, hash, admin],
    )?;
    Ok(c.last_insert_rowid())
}

/// Creates the first account, an admin, only if there is no account yet (in one statement, so two setups cannot both win).
pub fn create_first_admin(c: &Connection, username: &str, hash: &str) -> Result<Option<i64>> {
    let n = c.execute(
        "INSERT INTO account (username, password_hash, admin) SELECT ?1, ?2, 1 WHERE NOT EXISTS (SELECT 1 FROM account)",
        params![username, hash],
    )?;
    Ok((n == 1).then(|| c.last_insert_rowid()))
}

/// Sets a new password hash and ends all the account's sessions. With `was`, only if the stored hash is still that
/// one, so a change checked against the old password cannot undo a reset made meanwhile.
/// Returns false if nothing changed: no such account, or its hash is no longer `was`.
pub fn set_password(c: &Connection, id: i64, hash: &str, was: Option<&str>) -> Result<bool> {
    let tx = c.unchecked_transaction()?;
    let changed = tx.execute(
        "UPDATE account SET password_hash = ?1 WHERE id = ?2 AND (?3 IS NULL OR password_hash = ?3)",
        params![hash, id, was],
    )? > 0;
    if changed {
        tx.execute("DELETE FROM session WHERE account_id = ?1", [id])?;
    }
    tx.commit()?;
    Ok(changed)
}

#[derive(Debug, PartialEq)]
pub enum Removed {
    Yes,
    NoSuchAccount,
    LastAdmin,
}

/// Removes an account with its sessions and settings. The last admin is never removed, so someone can always manage people.
pub fn delete_account(c: &Connection, id: i64) -> Result<Removed> {
    let tx = c.unchecked_transaction()?;
    let Some(a) = account(&tx, id)? else { return Ok(Removed::NoSuchAccount) };
    let admins: i64 = tx.query_row("SELECT COUNT(*) FROM account WHERE admin = 1", [], |r| r.get(0))?;
    if a.admin && admins <= 1 {
        return Ok(Removed::LastAdmin);
    }
    tx.execute("DELETE FROM account WHERE id = ?1", [id])?; // sessions and settings go with it (ON DELETE CASCADE)
    tx.commit()?;
    Ok(Removed::Yes)
}

// ---------- sessions ----------

/// Starts a 30-day session for the account if its password hash is still `hash`, the one the password was checked
/// against: a reset that lands during the check wins. The cookie carries `token`, the database only its hash.
/// Returns false if no session started.
pub fn start_session(c: &Connection, account_id: i64, token: &str, hash: &str) -> Result<bool> {
    c.execute("DELETE FROM session WHERE expires <= unixepoch()", [])?; // expired ones would pile up otherwise
    let n = c.execute(
        "INSERT INTO session (token_hash, account_id, expires)
         SELECT ?1, id, unixepoch() + ?3 FROM account WHERE id = ?2 AND password_hash = ?4",
        params![token_hash(token), account_id, SESSION_SECS, hash],
    )?;
    Ok(n == 1)
}

/// The account a session token belongs to, if the session exists and has not expired.
pub fn session_account(c: &Connection, token: &str) -> Result<Option<Account>> {
    if token.len() != 64 || !token.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Ok(None); // not one of ours; no need to ask the database
    }
    c.query_row(
        "SELECT a.id, a.username, a.admin FROM session s JOIN account a ON a.id = s.account_id
         WHERE s.token_hash = ?1 AND s.expires > unixepoch()",
        [token_hash(token)],
        account_row,
    )
    .optional()
}

pub fn end_session(c: &Connection, token: &str) -> Result<()> {
    c.execute("DELETE FROM session WHERE token_hash = ?1", [token_hash(token)])?;
    Ok(())
}

// ---------- cookies ----------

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
        "{COOKIE}={token}; HttpOnly; SameSite=Lax; Path=/; Max-Age={SESSION_SECS}{}",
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

// ---------- setup and attempt limits ----------

const WINDOW: Duration = Duration::from_secs(15 * 60);
/// Tries in 15 minutes: per username from one address, per username from anywhere, per address. A successful sign-in
/// resets the first. So a stranger cannot lock someone out with a handful of wrong passwords, and many addresses
/// together still get only 50 guesses at one account.
const TRIES_PER_NAME_AND_ADDRESS: u32 = 5;
const TRIES_PER_NAME: u32 = 50;
const TRIES_PER_ADDRESS: u32 = 20;

/// The reverse proxies whose `X-Forwarded-For` header FoodPal believes (`FOODPAL_TRUSTED_PROXIES`): addresses or
/// networks such as `172.16.0.0/12, 10.0.0.1`. Without them, every visitor behind a proxy has the proxy's address and
/// shares its 20 tries; any other sender could write anything in that header, so it counts only from these.
#[derive(Debug, Default)]
pub struct TrustedProxies(Vec<(IpAddr, u8)>);

impl TrustedProxies {
    pub fn parse(list: &str) -> std::result::Result<TrustedProxies, String> {
        let bad = |item: &str| format!("FOODPAL_TRUSTED_PROXIES: \"{item}\" is not an address or a network like 172.16.0.0/12");
        let mut nets = Vec::new();
        for item in list.split([',', ' ']).map(str::trim).filter(|s| !s.is_empty()) {
            let (addr, bits) = item.split_once('/').map_or((item, None), |(a, b)| (a, Some(b)));
            let ip = canonical(addr.parse::<IpAddr>().map_err(|_| bad(item))?);
            let max = if ip.is_ipv4() { 32 } else { 128 };
            let bits = match bits {
                None => max,
                Some(b) => b.parse::<u8>().ok().filter(|b| *b <= max).ok_or_else(|| bad(item))?,
            };
            nets.push((ip, bits));
        }
        Ok(TrustedProxies(nets))
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    fn contains(&self, ip: IpAddr) -> bool {
        let ip = canonical(ip);
        self.0.iter().any(|&(net, bits)| match (net, ip) {
            (IpAddr::V4(n), IpAddr::V4(a)) => bits == 0 || (u32::from(n) ^ u32::from(a)) >> (32 - u32::from(bits)) == 0,
            (IpAddr::V6(n), IpAddr::V6(a)) => bits == 0 || (u128::from(n) ^ u128::from(a)) >> (128 - u32::from(bits)) == 0,
            _ => false,
        })
    }

    /// The visitor's address: the connection's, or, when that is a trusted proxy, the address that proxy saw, the
    /// last entry of its `X-Forwarded-For`. An entry that is itself a trusted proxy (a tunnel in front of the proxy)
    /// is skipped for the one before it, which that proxy added. `right_to_left` holds the entries, last first.
    /// A missing or unreadable entry keeps the last address a trusted proxy vouched for.
    pub fn client_ip<'a>(&self, peer: IpAddr, right_to_left: impl IntoIterator<Item = &'a [u8]>) -> IpAddr {
        let mut ip = canonical(peer);
        for entry in right_to_left {
            if !self.contains(ip) {
                break;
            }
            match std::str::from_utf8(entry).ok().and_then(|s| s.trim().parse::<IpAddr>().ok()) {
                Some(next) => ip = canonical(next),
                None => break,
            }
        }
        ip
    }
}

/// `::ffff:10.0.0.1` is the IPv4 address 10.0.0.1.
fn canonical(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or(ip, IpAddr::V4),
        v4 => v4,
    }
}

/// The counter for the address an attempt came from. IPv6 addresses count per /64, the block one home or server
/// usually gets.
pub fn address_key(ip: IpAddr) -> (String, u32) {
    let ip = match ip {
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => v4.to_string(),
            None => {
                let s = v6.segments();
                format!("{:x}:{:x}:{:x}:{:x}::/64", s[0], s[1], s[2], s[3])
            }
        },
        v4 => v4.to_string(),
    };
    (format!("ip:{ip}"), TRIES_PER_ADDRESS)
}

/// The counters a sign-in attempt is charged to; the first is the one a success resets.
pub fn attempt_keys(username: &str, ip: IpAddr) -> [(String, u32); 3] {
    let name: String = username.trim().to_lowercase().chars().take(64).collect();
    let address = address_key(ip);
    // The name comes last, after a fixed part, so no name can spell the key of another name or address.
    [
        (format!("{}/name:{name}", address.0), TRIES_PER_NAME_AND_ADDRESS),
        (format!("name:{name}"), TRIES_PER_NAME),
        address,
    ]
}

/// The counter for wrong current passwords when a signed-in person changes theirs. It is not a sign-in counter, so
/// strangers who use up the sign-in tries of a username cannot stop that person from changing their password.
pub fn password_change_key(account_id: i64) -> (String, u32) {
    (format!("password:{account_id}"), TRIES_PER_NAME_AND_ADDRESS)
}

pub struct Auth {
    /// Some while there is no account: the code `/setup` asks for.
    setup_code: Mutex<Option<String>>,
    /// Attempts per key in the current window: (count, window start).
    tries: Mutex<HashMap<String, (u32, Instant)>>,
}

impl Auth {
    /// `needs_setup`: there is no account yet, so make a setup code.
    pub fn new(needs_setup: bool) -> std::result::Result<Auth, getrandom::Error> {
        Ok(Auth {
            setup_code: Mutex::new(if needs_setup { Some(random_code(12)?) } else { None }),
            tries: Mutex::new(HashMap::new()),
        })
    }

    pub fn setup_code(&self) -> Option<String> {
        lock(&self.setup_code).clone()
    }

    pub fn setup_pending(&self) -> bool {
        lock(&self.setup_code).is_some()
    }

    /// Case, spaces and dashes do not matter.
    pub fn setup_code_ok(&self, given: &str) -> bool {
        let norm = |s: &str| -> Vec<u8> {
            s.bytes().filter(|b| !b.is_ascii_whitespace() && *b != b'-').map(|b| b.to_ascii_uppercase()).collect()
        };
        lock(&self.setup_code)
            .as_deref()
            .is_some_and(|code| constant_time_eq(&norm(code), &norm(given)))
    }

    pub fn setup_done(&self) {
        *lock(&self.setup_code) = None;
    }

    /// Counts an attempt against every key, unless one of them has no tries left: then nothing is counted and the
    /// answer is how long until it has. Checking and counting happen under one lock, so parallel requests cannot
    /// all slip through before the first one is counted.
    pub fn try_attempt(&self, keys: &[(String, u32)]) -> std::result::Result<(), Duration> {
        let mut tries = lock(&self.tries);
        tries.retain(|_, (_, since)| since.elapsed() < WINDOW);
        let wait = keys
            .iter()
            .filter_map(|(k, max)| tries.get(k).filter(|(n, _)| n >= max))
            .map(|(_, since)| WINDOW.saturating_sub(since.elapsed()))
            .max();
        if let Some(wait) = wait {
            return Err(wait);
        }
        for (k, _) in keys {
            tries.entry(k.clone()).or_insert((0, Instant::now())).0 += 1;
        }
        Ok(())
    }

    /// Forgets the attempts on `key` (after a successful sign-in, for its username).
    pub fn forget(&self, key: &str) {
        lock(&self.tries).remove(key);
    }
}

/// "1 minute", "14 minutes": a wait rounded up to whole minutes.
pub fn minutes(wait: Duration) -> String {
    let n = wait.as_secs().div_ceil(60).max(1);
    if n == 1 { "1 minute".into() } else { format!("{n} minutes") }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;
    use std::net::{Ipv4Addr, Ipv6Addr};

    fn mem() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        db::init(&c).unwrap();
        c
    }

    #[test]
    fn constant_time_comparison_is_plain_equality() {
        assert!(constant_time_eq(b"", b""));
        assert!(constant_time_eq(b"correct horse", b"correct horse"));
        for wrong in [&b"correct horsf"[..], b"Correct horse", b"correct hors", b"correct horse!", b"", b"\0"] {
            assert!(!constant_time_eq(b"correct horse", wrong), "{wrong:?}");
        }
        assert!(!constant_time_eq(b"", b"x"));
        assert!(!constant_time_eq(b"a", b"a\0"), "a trailing NUL is a difference");
    }

    #[test]
    fn passwords_hash_and_verify() {
        let h = hash_password("s3cret pass").unwrap();
        assert!(h.starts_with("$argon2id$"), "{h}");
        assert_ne!(h, hash_password("s3cret pass").unwrap(), "every hash has its own salt");
        assert!(verify_password("s3cret pass", &h));
        for wrong in ["s3cret pas", "S3cret pass", "s3cret pass ", ""] {
            assert!(!verify_password(wrong, &h), "{wrong:?}");
        }
        assert!(!verify_password("x", "not a hash"));
        assert!(!verify_password("", ""));
    }

    #[test]
    fn usernames_and_new_passwords_are_checked() {
        assert_eq!(clean_username("  ann.b_2-x "), Ok("ann.b_2-x"));
        assert_eq!(clean_username(&"a".repeat(32)), Ok(&*"a".repeat(32)));
        for bad in ["", "   ", &"a".repeat(33), "ann b", "ann'--", "<b>", "ann\0", "änn", "a/b", "a;b", "a\nb"] {
            assert!(clean_username(bad).is_err(), "{bad:?}");
        }
        assert!(check_new_password("12345678", "12345678").is_ok());
        assert!(check_new_password(&"é".repeat(128), &"é".repeat(128)).is_ok(), "characters are counted, not bytes");
        assert!(check_new_password("1234567", "1234567").is_err());
        assert!(check_new_password(&"x".repeat(129), &"x".repeat(129)).is_err());
        assert!(check_new_password("12345678", "12345679").is_err());
    }

    #[test]
    fn codes_and_tokens() {
        let code = random_code(12).unwrap();
        assert_eq!(code.len(), 14);
        assert_eq!(code.matches('-').count(), 2);
        assert!(code.bytes().all(|b| b == b'-' || CODE_ALPHABET.contains(&b)));
        assert_ne!(code, random_code(12).unwrap());
        assert_eq!(random_code(16).unwrap().len(), 19);
        let t = new_token().unwrap();
        assert_eq!(t.len(), 64);
        assert!(t.bytes().all(|b| b.is_ascii_hexdigit()));
        assert_eq!(token_hash(&t).len(), 64);
        assert_ne!(token_hash(&t), t);
    }

    #[test]
    fn accounts_and_sessions() {
        let c = mem();
        assert_eq!(account_count(&c).unwrap(), 0);
        let ann = create_first_admin(&c, "Ann", "hash-a").unwrap().unwrap();
        assert_eq!(create_first_admin(&c, "Eve", "hash-e").unwrap(), None, "only while there is no account");
        let bob = create_account(&c, "bob", "hash-b", false).unwrap();
        assert!(db::is_constraint(&create_account(&c, "ANN", "x", false).unwrap_err()), "names are unique ignoring case");
        let (a, hash) = login_record(&c, "ann").unwrap().unwrap();
        assert_eq!((a.id, a.username.as_str(), a.admin, hash.as_str()), (ann, "Ann", true, "hash-a"));
        assert_eq!(login_record(&c, "nobody").unwrap(), None);
        assert_eq!(accounts(&c).unwrap().iter().map(|a| a.username.as_str()).collect::<Vec<_>>(), ["Ann", "bob"]);

        let (t1, t2, t3) = (new_token().unwrap(), new_token().unwrap(), new_token().unwrap());
        assert!(start_session(&c, ann, &t1, "hash-a").unwrap());
        assert!(start_session(&c, ann, &t2, "hash-a").unwrap());
        assert!(start_session(&c, bob, &t3, "hash-b").unwrap());
        let late = new_token().unwrap();
        assert!(!start_session(&c, ann, &late, "hash-old").unwrap(), "the password changed during the check");
        assert!(!start_session(&c, 999, &late, "hash-a").unwrap());
        assert!(session_account(&c, &late).unwrap().is_none());
        assert_eq!(session_account(&c, &t1).unwrap().unwrap().id, ann);
        assert_eq!(session_account(&c, &t3).unwrap().unwrap().username, "bob");
        for bad in ["", "abc", &t1.to_uppercase(), &"0".repeat(64), &format!("{t1}0")] {
            assert_eq!(session_account(&c, bad).unwrap(), None, "{bad:?}");
        }
        let stored: String = c.query_row("SELECT group_concat(token_hash) FROM session", [], |r| r.get(0)).unwrap();
        assert!(!stored.contains(&t1), "the database never holds a token");

        // A new password ends every session of that account, and only of that account.
        assert!(!set_password(&c, ann, "hash-x", Some("hash-old")).unwrap(), "reset meanwhile: no change");
        assert!(session_account(&c, &t2).unwrap().is_some(), "and no one signed out");
        end_session(&c, &t2).unwrap();
        assert!(session_account(&c, &t2).unwrap().is_none());
        assert!(set_password(&c, ann, "hash-a2", Some("hash-a")).unwrap());
        assert!(session_account(&c, &t1).unwrap().is_none());
        assert!(session_account(&c, &t3).unwrap().is_some());
        assert_eq!(password_hash(&c, ann).unwrap().as_deref(), Some("hash-a2"));
        assert!(!set_password(&c, 999, "x", None).unwrap());

        // Expired sessions are refused and swept away by the next sign-in.
        c.execute("UPDATE session SET expires = unixepoch() - 1", []).unwrap();
        assert!(session_account(&c, &t3).unwrap().is_none());
        assert!(start_session(&c, bob, &t2, "hash-b").unwrap());
        assert_eq!(c.query_row("SELECT COUNT(*) FROM session", [], |r| r.get::<_, i64>(0)).unwrap(), 1);

        // The last admin stays; removing someone ends their sessions.
        assert_eq!(delete_account(&c, ann).unwrap(), Removed::LastAdmin);
        assert_eq!(delete_account(&c, bob).unwrap(), Removed::Yes);
        assert!(session_account(&c, &t2).unwrap().is_none());
        assert_eq!(delete_account(&c, bob).unwrap(), Removed::NoSuchAccount);
        let cleo = create_account(&c, "cleo", "h", true).unwrap();
        assert_eq!(delete_account(&c, ann).unwrap(), Removed::Yes, "another admin is left");
        assert_eq!(delete_account(&c, cleo).unwrap(), Removed::LastAdmin);
    }

    #[test]
    fn setup_code_check() {
        let auth = Auth::new(true).unwrap();
        let code = auth.setup_code().unwrap();
        assert!(auth.setup_pending());
        assert!(auth.setup_code_ok(&code));
        assert!(auth.setup_code_ok(&format!(" {} ", code.to_lowercase().replace('-', " "))));
        assert!(!auth.setup_code_ok(""));
        assert!(!auth.setup_code_ok(&code[..13]));
        auth.setup_done();
        assert!(!auth.setup_pending() && !auth.setup_code_ok(&code));
        let done = Auth::new(false).unwrap();
        assert!(!done.setup_pending() && !done.setup_code_ok(""));
    }

    #[test]
    fn attempts_are_limited_per_name_and_address() {
        let auth = Auth::new(false).unwrap();
        let home = IpAddr::V4(Ipv4Addr::new(192, 168, 1, 5));
        for _ in 0..TRIES_PER_NAME_AND_ADDRESS {
            assert!(auth.try_attempt(&attempt_keys("ann", home)).is_ok());
        }
        let wait = auth.try_attempt(&attempt_keys(" ANN ", home)).unwrap_err();
        assert!(wait > Duration::from_secs(14 * 60) && wait <= WINDOW);
        // Another name from the same address still has tries, until the address has used its own.
        for _ in TRIES_PER_NAME_AND_ADDRESS..TRIES_PER_ADDRESS {
            assert!(auth.try_attempt(&attempt_keys(&format!("x{}", rand_name()), home)).is_ok());
        }
        assert!(auth.try_attempt(&attempt_keys("bob", home)).is_err());
        // A successful sign-in clears its name, not the address.
        auth.forget(&attempt_keys("ann", home)[0].0);
        assert!(auth.try_attempt(&attempt_keys("ann", IpAddr::V4(Ipv4Addr::LOCALHOST))).is_ok());
        assert!(auth.try_attempt(&attempt_keys("ann", home)).is_err());
        // Wrong passwords for Ann from elsewhere do not lock her out at home, but one account gets 50 tries in all.
        let auth = Auth::new(false).unwrap();
        for i in 0..TRIES_PER_NAME {
            let ip = IpAddr::V4(Ipv4Addr::new(10, 0, (i / 4) as u8, (i % 4) as u8));
            assert!(auth.try_attempt(&attempt_keys("carl", ip)).is_ok(), "try {i}");
        }
        assert!(auth.try_attempt(&attempt_keys("carl", home)).is_err());
        assert!(auth.try_attempt(&attempt_keys("dora", home)).is_ok());
        // IPv6 addresses count per /64.
        let a: IpAddr = "2001:db8:1:2::1".parse::<Ipv6Addr>().unwrap().into();
        let b: IpAddr = "2001:db8:1:2:ffff::9".parse::<Ipv6Addr>().unwrap().into();
        assert_eq!(address_key(a).0, address_key(b).0);
        assert_eq!(attempt_keys("x", a)[0].0, attempt_keys("x", b)[0].0);
        // No name spells another person's key, from another address.
        let ann = attempt_keys("ann", home);
        let elsewhere = IpAddr::V4(Ipv4Addr::new(198, 51, 100, 9));
        for crafted in [format!("ann@{}", ann[2].0), format!("{}/name:ann", ann[2].0), ann[2].0.clone(), "name:ann".into()] {
            for (key, _) in attempt_keys(&crafted, elsewhere) {
                assert!(ann.iter().all(|(k, _)| *k != key), "{crafted} gives {key}");
            }
        }
        assert!(ann.iter().all(|(k, _)| *k != password_change_key(1).0), "password changes have their own counter");
        assert_eq!(address_key("::ffff:10.0.0.1".parse::<IpAddr>().unwrap()).0, "ip:10.0.0.1");
        assert_eq!(minutes(Duration::from_secs(61)), "2 minutes");
        assert_eq!(minutes(Duration::from_secs(3)), "1 minute");
    }

    /// Header entries, last first, as the server reads them.
    fn entries(h: Option<&str>) -> Vec<&[u8]> {
        h.map_or(vec![], |h| h.as_bytes().rsplit(|&b| b == b',').collect())
    }

    #[test]
    fn the_visitor_address_comes_from_trusted_proxies_only() {
        let ip = |s: &str| s.parse::<IpAddr>().unwrap();
        let proxies = TrustedProxies::parse("172.16.0.0/12, 10.0.0.1 fd00::/8").unwrap();
        let proxies = TrustedProxiesForTest(&proxies);
        // From a trusted proxy: the last address in X-Forwarded-For, the one the proxy saw.
        assert_eq!(proxies.client_ip(ip("172.20.0.5"), Some("6.6.6.6, 203.0.113.7")), ip("203.0.113.7"));
        assert_eq!(proxies.client_ip(ip("10.0.0.1"), Some(" 2001:db8::1 ")), ip("2001:db8::1"));
        assert_eq!(proxies.client_ip(ip("::ffff:172.31.255.1"), Some("::ffff:198.51.100.2")), ip("198.51.100.2"));
        assert_eq!(proxies.client_ip(ip("fd12::3"), Some("198.51.100.2")), ip("198.51.100.2"));
        // A missing or broken header keeps the proxy's address.
        assert_eq!(proxies.client_ip(ip("172.20.0.5"), None), ip("172.20.0.5"));
        assert_eq!(proxies.client_ip(ip("172.20.0.5"), Some("203.0.113.7, nonsense")), ip("172.20.0.5"));
        // Anyone else cannot choose their address.
        assert_eq!(proxies.client_ip(ip("172.32.0.1"), Some("203.0.113.7")), ip("172.32.0.1"));
        assert_eq!(proxies.client_ip(ip("10.0.0.2"), Some("203.0.113.7")), ip("10.0.0.2"));
        assert_eq!(TrustedProxies::default().client_ip(ip("172.20.0.5"), entries(Some("203.0.113.7"))), ip("172.20.0.5"));
        // /0 trusts everyone.
        assert_eq!(TrustedProxies::parse("0.0.0.0/0").unwrap().client_ip(ip("8.8.8.8"), entries(Some("1.1.1.1"))), ip("1.1.1.1"));
        assert!(TrustedProxies::parse("").unwrap().is_empty());
        for bad in ["172.16.0.0/33", "fd00::/129", "proxy", "10.0.0.1/", "10.0.0.1/x"] {
            assert!(TrustedProxies::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_hash_queue_refuses_past_its_size_and_gives_places_back() {
        let queue = AtomicUsize::new(0);
        let places: Vec<_> = (0..3).map(|_| join(&queue, 3)).collect();
        assert!(places.iter().all(Option::is_some));
        assert!(join(&queue, 3).is_none(), "full");
        assert_eq!(queue.load(Ordering::Relaxed), 3, "a refused request keeps no place");
        drop(places);
        assert_eq!(queue.load(Ordering::Relaxed), 0);
        assert!(join(&queue, 3).is_some());
    }

    /// `client_ip` with the header as one string, as the tests write it.
    struct TrustedProxiesForTest<'a>(&'a TrustedProxies);

    impl TrustedProxiesForTest<'_> {
        fn client_ip(&self, peer: IpAddr, h: Option<&str>) -> IpAddr {
            self.0.client_ip(peer, entries(h))
        }
    }

    #[test]
    fn a_chain_of_trusted_proxies_is_followed_to_the_visitor() {
        let ip = |s: &str| s.parse::<IpAddr>().unwrap();
        let proxies = TrustedProxies::parse("172.16.0.0/12").unwrap();
        let p = TrustedProxiesForTest(&proxies);
        // Cloudflare adds the visitor, the tunnel container reaches the proxy, the proxy adds the tunnel's address.
        assert_eq!(p.client_ip(ip("172.18.0.3"), Some("203.0.113.7, 172.18.0.2")), ip("203.0.113.7"));
        // What the visitor wrote in front of that is never reached.
        assert_eq!(p.client_ip(ip("172.18.0.3"), Some("172.20.0.9, 203.0.113.7, 172.18.0.2")), ip("203.0.113.7"));
        assert_eq!(p.client_ip(ip("172.18.0.3"), Some("\u{fffd}x, 203.0.113.7")), ip("203.0.113.7"));
        let odd = [b"\xff\xfe".as_slice(), b" 203.0.113.7"];
        assert_eq!(proxies.client_ip(ip("172.18.0.3"), odd.iter().rev().copied()), ip("203.0.113.7"), "bytes that are not text");
        // Only proxies all the way: the last one named.
        assert_eq!(p.client_ip(ip("172.18.0.3"), Some("172.18.0.2")), ip("172.18.0.2"));
        // An unreadable entry stops at the last address a proxy vouched for.
        assert_eq!(p.client_ip(ip("172.18.0.3"), Some("203.0.113.7, junk, 172.18.0.2")), ip("172.18.0.2"));
    }

    fn rand_name() -> String {
        new_token().unwrap()[..8].to_string()
    }

    #[test]
    fn session_token_is_read_from_the_cookie_header() {
        assert_eq!(token_from_cookies("foodpal_session=abc"), Some("abc"));
        assert_eq!(token_from_cookies("theme=x; foodpal_session=abc; other=1"), Some("abc"));
        assert_eq!(token_from_cookies("  foodpal_session = abc "), None, "the name must match exactly");
        assert_eq!(token_from_cookies("foodpal_session="), None);
        assert_eq!(token_from_cookies("xfoodpal_session=abc"), None);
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
