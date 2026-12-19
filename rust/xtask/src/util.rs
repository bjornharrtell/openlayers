//! Pure helpers (unit tested).

use std::collections::HashMap;
use std::path::{Component, Path};
use std::time::{Duration, Instant};

/// Content type for a file path, by extension.
pub fn content_type(path: &str) -> &'static str {
    let ext = path.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "html" | "htm" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "wasm" => "application/wasm",
        "json" => "application/json",
        "geojson" => "application/geo+json",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "svg" => "image/svg+xml",
        "txt" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

pub const RELOAD_TAG: &str = "<script src=\"/__reload.js\"></script>";

/// Insert the reload script tag before `</body>` (last one, case-insensitive),
/// or append it when there is no body end.
pub fn inject_reload(html: &str) -> String {
    let lower = html.to_ascii_lowercase();
    match lower.rfind("</body>") {
        Some(i) => format!("{}{}{}", &html[..i], RELOAD_TAG, &html[i..]),
        None => format!("{html}{RELOAD_TAG}"),
    }
}

/// True when a changed path should not trigger a rebuild.
pub fn is_ignored(path: &Path) -> bool {
    path.components().any(|c| match c {
        Component::Normal(n) => {
            let n = n.to_string_lossy();
            n == "target" || n == "pkg" || n == ".git" || n == "node_modules"
        }
        _ => false,
    })
}

/// Version of package `name` in Cargo.lock text.
pub fn lock_version(lock: &str, name: &str) -> Option<String> {
    let mut in_pkg = false;
    for line in lock.lines() {
        let line = line.trim();
        if line == "[[package]]" {
            in_pkg = false;
        } else if line == format!("name = \"{name}\"") {
            in_pkg = true;
        } else if in_pkg {
            if let Some(v) = line.strip_prefix("version = \"") {
                return v.strip_suffix('"').map(str::to_string);
            }
        }
    }
    None
}

/// Version from `wasm-bindgen --version` output ("wasm-bindgen 0.2.130 (...)").
pub fn parse_cli_version(out: &str) -> Option<String> {
    out.split_whitespace().nth(1).map(str::to_string)
}

/// Coalesces bursts of events: fires once `window` has passed since the last one.
pub struct Debounce {
    window: Duration,
    last: Option<Instant>,
}

impl Debounce {
    pub fn new(window: Duration) -> Self {
        Self { window, last: None }
    }
    pub fn push(&mut self, now: Instant) {
        self.last = Some(now);
    }
    /// Time to wait until firing, if an event is pending.
    pub fn remaining(&self, now: Instant) -> Option<Duration> {
        self.last
            .map(|l| (l + self.window).saturating_duration_since(now))
    }
    /// Returns true (and clears) when the window has elapsed.
    pub fn poll(&mut self, now: Instant) -> bool {
        match self.remaining(now) {
            Some(d) if d.is_zero() => {
                self.last = None;
                true
            }
            _ => false,
        }
    }
}

/// Minimal argument parser: boolean flags and `--name value` / `--name=value`.
#[derive(Default, Debug)]
pub struct Args {
    pub flags: Vec<String>,
    pub values: HashMap<String, String>,
}

impl Args {
    pub fn parse(args: &[String], bools: &[&str], vals: &[&str]) -> Result<Args, String> {
        let mut out = Args::default();
        let mut it = args.iter();
        while let Some(a) = it.next() {
            let (name, inline) = match a.split_once('=') {
                Some((n, v)) => (n, Some(v.to_string())),
                None => (a.as_str(), None),
            };
            let name = name.trim_start_matches('-');
            if !a.starts_with("--") {
                return Err(format!("unexpected argument `{a}`"));
            }
            if bools.contains(&name) && inline.is_none() {
                out.flags.push(name.to_string());
            } else if vals.contains(&name) {
                let v = match inline {
                    Some(v) => v,
                    None => it
                        .next()
                        .cloned()
                        .ok_or_else(|| format!("`--{name}` needs a value"))?,
                };
                out.values.insert(name.to_string(), v);
            } else {
                return Err(format!("unknown flag `{a}`"));
            }
        }
        Ok(out)
    }
    pub fn has(&self, f: &str) -> bool {
        self.flags.iter().any(|x| x == f)
    }
    pub fn value(&self, n: &str) -> Option<&str> {
        self.values.get(n).map(String::as_str)
    }
}

/// Percent-decode a URL path and map it to a relative path; None if it escapes.
pub fn safe_rel_path(url_path: &str) -> Option<String> {
    let p = url_path.split(['?', '#']).next().unwrap_or("");
    let b = p.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            let h = std::str::from_utf8(&b[i + 1..i + 3]).ok()?;
            out.push(u8::from_str_radix(h, 16).ok()?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    let s = String::from_utf8(out).ok()?;
    if s.contains('\0') || s.contains('\\') {
        return None;
    }
    let mut parts = Vec::new();
    for seg in s.split('/') {
        match seg {
            "" | "." => {}
            ".." => return None,
            x => parts.push(x),
        }
    }
    Some(parts.join("/"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_types() {
        assert_eq!(content_type("a/b.wasm"), "application/wasm");
        assert!(content_type("x.js").starts_with("text/javascript"));
        assert!(content_type("x.CSS").starts_with("text/css"));
        assert!(content_type("x.html").starts_with("text/html"));
        assert_eq!(content_type("x.json"), "application/json");
        assert_eq!(content_type("x.geojson"), "application/geo+json");
        assert_eq!(content_type("x.png"), "image/png");
        assert_eq!(content_type("x.bin"), "application/octet-stream");
        assert_eq!(content_type("noext"), "application/octet-stream");
    }

    #[test]
    fn injection() {
        let r = inject_reload("<html><body>hi</BODY></html>");
        assert_eq!(r, format!("<html><body>hi{RELOAD_TAG}</BODY></html>"));
        assert!(inject_reload("<p>x").ends_with(RELOAD_TAG));
    }

    #[test]
    fn ignore_rules() {
        assert!(is_ignored(Path::new("/r/target/debug/x.rs")));
        assert!(is_ignored(Path::new("/r/examples/facade/pkg/a.js")));
        assert!(is_ignored(Path::new("/r/.git/HEAD")));
        assert!(!is_ignored(Path::new("/r/crates/ol-core/src/lib.rs")));
        assert!(!is_ignored(Path::new("/r/crates/targets/src/lib.rs")));
    }

    #[test]
    fn lock_parse() {
        let lock = "[[package]]\nname = \"wasm-bindgen-macro\"\nversion = \"0.2.9\"\n\n[[package]]\nname = \"wasm-bindgen\"\nversion = \"0.2.130\"\nsource = \"x\"\n";
        assert_eq!(
            lock_version(lock, "wasm-bindgen").as_deref(),
            Some("0.2.130")
        );
        assert_eq!(lock_version(lock, "nope"), None);
        assert_eq!(
            parse_cli_version("wasm-bindgen 0.2.130 (abc)\n").as_deref(),
            Some("0.2.130")
        );
    }

    #[test]
    fn debounce() {
        let t0 = Instant::now();
        let mut d = Debounce::new(Duration::from_millis(300));
        assert!(!d.poll(t0));
        d.push(t0);
        d.push(t0 + Duration::from_millis(200));
        assert!(!d.poll(t0 + Duration::from_millis(400)));
        assert!(d.poll(t0 + Duration::from_millis(500)));
        assert!(d.remaining(t0).is_none());
        assert!(!d.poll(t0 + Duration::from_secs(5)));
    }

    #[test]
    fn args() {
        let v: Vec<String> = ["--debug", "--out-dir=o", "--port", "9"]
            .map(String::from)
            .to_vec();
        let a = Args::parse(&v, &["debug"], &["out-dir", "port"]).unwrap();
        assert!(a.has("debug"));
        assert_eq!(a.value("out-dir"), Some("o"));
        assert_eq!(a.value("port"), Some("9"));
        assert!(Args::parse(&["--x".into()], &[], &[]).is_err());
    }

    #[test]
    fn rel_paths() {
        assert_eq!(safe_rel_path("/a/b.js?x=1").as_deref(), Some("a/b.js"));
        assert_eq!(safe_rel_path("/").as_deref(), Some(""));
        assert_eq!(safe_rel_path("/a%20b").as_deref(), Some("a b"));
        assert_eq!(safe_rel_path("/../x"), None);
        assert_eq!(safe_rel_path("/%2e%2e/x"), None);
    }
}
