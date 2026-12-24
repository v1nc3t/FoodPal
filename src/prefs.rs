//! Appearance preferences, per person. They live in the database, so every page renders with them
//! on the server (no flash of the wrong theme). Someone who never changed one gets the shared value from before
//! accounts existed, else the default.

use crate::db;
use rusqlite::{Connection, Result};

pub const THEMES: [(&str, &str); 3] = [("system", "System"), ("light", "Light"), ("dark", "Dark")];
pub const SIZES: [(&str, &str); 4] = [
    ("small", "Small"),
    ("default", "Default"),
    ("large", "Large"),
    ("xl", "Extra large"),
];
pub const DENSITIES: [(&str, &str); 2] = [("comfortable", "Comfortable"), ("compact", "Compact")];
pub const VIEWS: [(&str, &str); 2] = [("list", "List"), ("grid", "Grid")];

const THEME_KEY: &str = "theme";
const SIZE_KEY: &str = "text_size";
const DENSITY_KEY: &str = "density";
const VIEW_KEY: &str = "default_view";
const MOTION_KEY: &str = "reduce_motion";

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Appearance {
    pub theme: &'static str,
    pub size: &'static str,
    pub density: &'static str,
    pub view: &'static str,
    pub reduce_motion: bool,
}

impl Default for Appearance {
    fn default() -> Self {
        Appearance {
            theme: "system",
            size: "default",
            density: "comfortable",
            view: "list",
            reduce_motion: false,
        }
    }
}

/// The allowed key equal to `value`, if any.
pub fn pick(options: &[(&'static str, &str)], value: &str) -> Option<&'static str> {
    options.iter().find(|(k, _)| *k == value).map(|(k, _)| *k)
}

/// The theme after `current` when cycling System, Light, Dark.
pub fn next_theme(current: &str) -> &'static str {
    let i = THEMES.iter().position(|(k, _)| *k == current).unwrap_or(0);
    THEMES[(i + 1) % THEMES.len()].0
}

/// Stored values that are missing or no longer allowed fall back to the default. `account` None: the shared values
/// (the sign-in page, before anyone is signed in).
pub fn load(c: &Connection, account: Option<i64>) -> Result<Appearance> {
    let d = Appearance::default();
    let get = |key: &str,
               options: &[(&'static str, &str)],
               default: &'static str|
     -> Result<&'static str> {
        Ok(db::account_setting(c, account, key)?
            .and_then(|v| pick(options, &v))
            .unwrap_or(default))
    };
    Ok(Appearance {
        theme: get(THEME_KEY, &THEMES, d.theme)?,
        size: get(SIZE_KEY, &SIZES, d.size)?,
        density: get(DENSITY_KEY, &DENSITIES, d.density)?,
        view: get(VIEW_KEY, &VIEWS, d.view)?,
        reduce_motion: db::account_setting(c, account, MOTION_KEY)?.as_deref() == Some("1"),
    })
}

/// A partial update: only the fields that were sent.
#[derive(Debug, Default, PartialEq)]
pub struct Update {
    pub theme: Option<&'static str>,
    pub size: Option<&'static str>,
    pub density: Option<&'static str>,
    pub view: Option<&'static str>,
    pub reduce_motion: Option<bool>,
}

/// Reads an update from form fields. Unrelated fields (`back`, ...) are ignored; if a field repeats the
/// last value wins (the no-JS switch sends a hidden `0` before its checkbox). A value outside its
/// allowlist rejects the whole update, so nothing invalid is ever stored.
pub fn parse_update(fields: &[(String, String)]) -> std::result::Result<Update, String> {
    let last = |name: &str| {
        fields
            .iter()
            .rev()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    };
    let choice = |name: &str,
                  label: &str,
                  options: &[(&'static str, &str)]|
     -> std::result::Result<Option<&'static str>, String> {
        match last(name) {
            None => Ok(None),
            Some(v) => pick(options, v).map(Some).ok_or_else(|| {
                format!(
                    "Unknown {label} \"{}\".",
                    v.chars().take(40).collect::<String>()
                )
            }),
        }
    };
    let reduce_motion = match last("reduce_motion") {
        None => None,
        Some("1") => Some(true),
        Some("0") => Some(false),
        Some(_) => return Err("Reduce motion must be on or off.".into()),
    };
    Ok(Update {
        theme: choice("theme", "theme", &THEMES)?,
        size: choice("text_size", "text size", &SIZES)?,
        density: choice("density", "density", &DENSITIES)?,
        view: choice("view", "view", &VIEWS)?,
        reduce_motion,
    })
}

pub fn save(c: &Connection, account: i64, u: &Update) -> Result<()> {
    let tx = c.unchecked_transaction()?;
    for (key, value) in [
        (THEME_KEY, u.theme),
        (SIZE_KEY, u.size),
        (DENSITY_KEY, u.density),
        (VIEW_KEY, u.view),
    ] {
        if let Some(v) = value {
            db::set_account_setting(&tx, account, key, v)?;
        }
    }
    if let Some(on) = u.reduce_motion {
        db::set_account_setting(&tx, account, MOTION_KEY, if on { "1" } else { "0" })?;
    }
    tx.commit()
}

/// `back` is only followed if it is a path on this site: it starts with one `/` and has no backslash
/// (browsers treat `/\evil.com` like `//evil.com`). Only printable ASCII: control characters would break the Location
/// header, and FoodPal's own paths are percent-encoded, so anything else comes from a crafted link.
pub fn local_path(back: &str) -> Option<&str> {
    let ok = back.starts_with('/')
        && !back.starts_with("//")
        && !back.contains('\\')
        && back.bytes().all(|b| (0x21..0x7f).contains(&b));
    ok.then_some(back)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pairs(v: &[(&str, &str)]) -> Vec<(String, String)> {
        v.iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    /// Account 1 exists.
    const ME: i64 = 1;

    fn mem() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        db::init(&c).unwrap();
        assert_eq!(crate::auth::create_account(&c, "me", "h", true).unwrap(), ME);
        c
    }

    #[test]
    fn defaults_and_round_trip() {
        let c = mem();
        assert_eq!(load(&c, Some(ME)).unwrap(), Appearance::default());
        let u = parse_update(&pairs(&[
            ("theme", "dark"),
            ("text_size", "xl"),
            ("density", "compact"),
            ("view", "grid"),
            ("reduce_motion", "1"),
        ]))
        .unwrap();
        save(&c, ME, &u).unwrap();
        assert_eq!(
            load(&c, Some(ME)).unwrap(),
            Appearance {
                theme: "dark",
                size: "xl",
                density: "compact",
                view: "grid",
                reduce_motion: true
            }
        );
    }

    #[test]
    fn partial_updates_only_touch_sent_fields() {
        let c = mem();
        save(&c, ME, &parse_update(&pairs(&[("theme", "light"), ("view", "grid")])).unwrap(),
        )
        .unwrap();
        save(&c, ME, &parse_update(&pairs(&[
                ("text_size", "large"),
                ("back", "/settings"),
                ("whatever", "x"),
            ]))
            .unwrap(),
        )
        .unwrap();
        let a = load(&c, Some(ME)).unwrap();
        assert_eq!(
            (a.theme, a.size, a.view, a.density, a.reduce_motion),
            ("light", "large", "grid", "comfortable", false)
        );
        assert_eq!(parse_update(&[]).unwrap(), Update::default());
    }

    #[test]
    fn unknown_values_are_rejected_and_never_stored() {
        for (k, v) in [
            ("theme", "purple"),
            ("theme", ""),
            ("theme", "Dark"),
            ("text_size", "huge"),
            ("text_size", "18"),
            ("density", "tiny"),
            ("view", "table"),
            ("reduce_motion", "yes"),
            ("reduce_motion", ""),
        ] {
            assert!(parse_update(&pairs(&[(k, v)])).is_err(), "{k}={v}");
        }
        // One bad value rejects the whole update, valid fields included.
        assert!(parse_update(&pairs(&[("theme", "dark"), ("density", "tiny")])).is_err());
        // The error never echoes unbounded input.
        assert!(
            parse_update(&pairs(&[("theme", &"x".repeat(500))]))
                .unwrap_err()
                .len()
                < 100
        );
    }

    #[test]
    fn repeated_fields_use_the_last_value() {
        let u = parse_update(&pairs(&[("reduce_motion", "0"), ("reduce_motion", "1")])).unwrap();
        assert_eq!(u.reduce_motion, Some(true));
        let u = parse_update(&pairs(&[("reduce_motion", "0")])).unwrap();
        assert_eq!(u.reduce_motion, Some(false));
    }

    #[test]
    fn bad_stored_values_fall_back_to_defaults() {
        let c = mem();
        db::set_setting(&c, "theme", "neon").unwrap();
        db::set_setting(&c, "text_size", "xl").unwrap();
        db::set_setting(&c, "reduce_motion", "maybe").unwrap();
        let a = load(&c, Some(ME)).unwrap();
        assert_eq!((a.theme, a.size, a.reduce_motion), ("system", "xl", false));
    }

    #[test]
    fn each_person_has_their_own_appearance() {
        let c = mem();
        let other = crate::auth::create_account(&c, "other", "h", false).unwrap();
        db::set_setting(&c, "theme", "dark").unwrap(); // shared, from before accounts
        assert_eq!(load(&c, Some(other)).unwrap().theme, "dark", "the shared value is everyone's start");
        save(&c, ME, &parse_update(&pairs(&[("theme", "light"), ("density", "compact")])).unwrap()).unwrap();
        assert_eq!((load(&c, Some(ME)).unwrap().theme, load(&c, Some(ME)).unwrap().density), ("light", "compact"));
        let o = load(&c, Some(other)).unwrap();
        assert_eq!((o.theme, o.density), ("dark", "comfortable"), "one person's change is not another's");
        assert_eq!(load(&c, None).unwrap().theme, "dark");
    }

    #[test]
    fn theme_cycle() {
        assert_eq!(next_theme("system"), "light");
        assert_eq!(next_theme("light"), "dark");
        assert_eq!(next_theme("dark"), "system");
        assert_eq!(next_theme("bogus"), "light");
    }

    #[test]
    fn back_must_be_a_local_path() {
        for ok in [
            "/",
            "/?folder=1",
            "/recipes/3?servings=4",
            "/ingredients?q=a%20b",
            "/settings#appearance",
        ] {
            assert_eq!(local_path(ok), Some(ok), "{ok}");
        }
        for bad in [
            "",
            "//evil.com",
            "//evil.com/x",
            "https://evil.com",
            "http://evil.com/",
            "evil.com",
            "javascript:alert(1)",
            "/\\evil.com",
            "\\\\evil.com",
            "/x\r\nSet-Cookie: a=b",
            "/x\ny",
            "/a\0b",
            " /x",
            "/\u{e9}",
            "/a b",
            "/x\u{7f}",
        ] {
            assert_eq!(local_path(bad), None, "{bad:?}");
        }
    }
}
