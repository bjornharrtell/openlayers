//! Static file server on 127.0.0.1 with optional live reload (SSE).

use crate::util::{content_type, inject_reload, safe_rel_path};
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread;

const RELOAD_JS: &str = "new EventSource('/__reload').onmessage = () => location.reload();\n";

/// Connected SSE clients; `notify` tells every page to reload.
#[derive(Clone, Default)]
pub struct Reloader(Arc<Mutex<Vec<TcpStream>>>);

impl Reloader {
    pub fn notify(&self) {
        let mut v = self.0.lock().unwrap();
        v.retain_mut(|s| {
            s.write_all(b"data: reload\n\n")
                .and_then(|_| s.flush())
                .is_ok()
        });
    }
    fn add(&self, s: TcpStream) {
        self.0.lock().unwrap().push(s);
    }
}

pub fn bind(port: u16) -> Result<TcpListener, String> {
    TcpListener::bind(("127.0.0.1", port)).map_err(|e| format!("cannot bind 127.0.0.1:{port}: {e}"))
}

/// Serve forever on the calling thread.
pub fn run(listener: TcpListener, dir: PathBuf, reload: Option<Reloader>) {
    for conn in listener.incoming().flatten() {
        let dir = dir.clone();
        let reload = reload.clone();
        thread::spawn(move || {
            let _ = handle(conn, &dir, reload);
        });
    }
}

fn respond(
    s: &mut TcpStream,
    status: &str,
    ctype: &str,
    body: &[u8],
    head: bool,
) -> std::io::Result<()> {
    write!(
        s,
        "HTTP/1.1 {status}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        body.len()
    )?;
    if !head {
        s.write_all(body)?;
    }
    s.flush()
}

fn handle(
    mut s: TcpStream,
    dir: &std::path::Path,
    reload: Option<Reloader>,
) -> std::io::Result<()> {
    let mut r = BufReader::new(s.try_clone()?);
    let mut line = String::new();
    r.read_line(&mut line)?;
    loop {
        let mut h = String::new();
        if r.read_line(&mut h)? == 0 || h.trim().is_empty() {
            break;
        }
    }
    let mut it = line.split_whitespace();
    let (method, target) = (it.next().unwrap_or(""), it.next().unwrap_or("/"));
    let head = method == "HEAD";
    if method != "GET" && !head {
        return respond(
            &mut s,
            "405 Method Not Allowed",
            "text/plain",
            b"method not allowed",
            false,
        );
    }
    let Some(rel) = safe_rel_path(target) else {
        return respond(&mut s, "400 Bad Request", "text/plain", b"bad path", head);
    };
    if let Some(rl) = &reload {
        if rel == "__reload.js" {
            return respond(
                &mut s,
                "200 OK",
                "text/javascript; charset=utf-8",
                RELOAD_JS.as_bytes(),
                head,
            );
        }
        if rel == "__reload" {
            s.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-store\r\nConnection: keep-alive\r\n\r\n: connected\n\n")?;
            s.flush()?;
            rl.add(s);
            return Ok(());
        }
    }
    let mut path = dir.join(&rel);
    if path.is_dir() {
        path.push("index.html");
    }
    match std::fs::read(&path) {
        Ok(mut body) => {
            let ct = content_type(&path.to_string_lossy());
            if reload.is_some() && ct.starts_with("text/html") {
                body = inject_reload(&String::from_utf8_lossy(&body)).into_bytes();
            }
            respond(&mut s, "200 OK", ct, &body, head)
        }
        Err(_) => respond(&mut s, "404 Not Found", "text/plain", b"not found", head),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    fn get(port: u16, path: &str) -> String {
        let mut c = TcpStream::connect(("127.0.0.1", port)).unwrap();
        write!(c, "GET {path} HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
        let mut out = String::new();
        c.read_to_string(&mut out).unwrap();
        out
    }

    #[test]
    fn serves_and_injects() {
        let d = std::env::temp_dir().join(format!("xtask-serve-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("index.html"), "<body>hi</body>").unwrap();
        std::fs::write(d.join("a.wasm"), [0u8, 97, 115, 109]).unwrap();
        let l = bind(0).unwrap();
        let port = l.local_addr().unwrap().port();
        let dd = d.clone();
        thread::spawn(move || run(l, dd, Some(Reloader::default())));
        let h = get(port, "/");
        assert!(h.contains("text/html") && h.contains("/__reload.js") && h.contains("no-store"));
        assert!(get(port, "/a.wasm").contains("Content-Type: application/wasm"));
        assert!(get(port, "/nope").starts_with("HTTP/1.1 404"));
        assert!(get(port, "/../x").starts_with("HTTP/1.1 400"));
        assert!(get(port, "/__reload.js").contains("EventSource"));
        let _ = std::fs::remove_dir_all(d);
    }
}
