//! Developer tasks for rust/: `cargo xtask <wasm|serve|watch>`; see README.md.

mod serve;
mod tasks;
mod util;

use notify::{RecursiveMode, Watcher};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::atomic::Ordering;
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::{Duration, Instant};
use tasks::{Cancel, Fail};
use util::{is_ignored, Args, Debounce};

const USAGE: &str = "usage: cargo xtask <command>\n  wasm  [--debug|--release] [--out-dir DIR]\n  serve [--dir DIR] [--port N]\n  watch [--serve] [--test] [--check] [--debug|--release] [--dir DIR] [--port N] [--out-dir DIR]";
const DEFAULT_OUT: &str = "examples/facade/pkg";

fn main() -> ExitCode {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let r = match argv.first().map(String::as_str) {
        Some("wasm") => cmd_wasm(&argv[1..]),
        Some("serve") => cmd_serve(&argv[1..]),
        Some("watch") => cmd_watch(&argv[1..]),
        _ => Err(USAGE.to_string()),
    };
    match r {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn port(a: &Args) -> Result<u16, String> {
    a.value("port")
        .unwrap_or("8000")
        .parse()
        .map_err(|_| "bad --port".to_string())
}

fn fail(f: Fail) -> String {
    match f {
        Fail::Cancelled => "cancelled".into(),
        Fail::Msg(m) => m,
    }
}

fn cmd_wasm(args: &[String]) -> Result<(), String> {
    let a = Args::parse(args, &["debug", "release"], &["out-dir"])?;
    let out = PathBuf::from(a.value("out-dir").unwrap_or(DEFAULT_OUT));
    tasks::wasm(&tasks::root(), !a.has("debug"), &out, &Cancel::new(false)).map_err(fail)
}

fn serve_dir(a: &Args, root: &std::path::Path) -> PathBuf {
    root.join(a.value("dir").unwrap_or("examples/facade"))
}

fn cmd_serve(args: &[String]) -> Result<(), String> {
    let a = Args::parse(args, &[], &["dir", "port"])?;
    let p = port(&a)?;
    let l = serve::bind(p)?;
    println!(
        "serving {} at http://localhost:{p}/",
        serve_dir(&a, &tasks::root()).display()
    );
    serve::run(l, serve_dir(&a, &tasks::root()), None);
    Ok(())
}

struct Opts {
    check: bool,
    test: bool,
    release: bool,
    out: PathBuf,
}

/// One rebuild cycle; Ok(()) means success.
fn rebuild(root: &std::path::Path, o: &Opts, cancel: &Cancel) -> Result<(), Fail> {
    if o.test {
        let mut c = tasks::cargo();
        c.current_dir(root).args(["test", "--workspace"]);
        tasks::run(c, cancel, false)?;
    }
    if o.check {
        let mut c = tasks::cargo();
        c.current_dir(root)
            .args(["check", "--workspace", "--target", "wasm32-unknown-unknown"]);
        tasks::run(c, cancel, false)?;
        return Ok(());
    }
    tasks::wasm(root, o.release, &o.out, cancel)
}

fn cmd_watch(args: &[String]) -> Result<(), String> {
    let a = Args::parse(
        args,
        &["serve", "test", "check", "debug", "release"],
        &["dir", "port", "out-dir"],
    )?;
    let root = tasks::root();
    let o = Arc::new(Opts {
        check: a.has("check"),
        test: a.has("test"),
        release: a.has("release"),
        out: PathBuf::from(a.value("out-dir").unwrap_or(DEFAULT_OUT)),
    });
    let reloader = if a.has("serve") {
        let p = port(&a)?;
        let l = serve::bind(p)?;
        let r = serve::Reloader::default();
        let (dir, rr) = (serve_dir(&a, &root), r.clone());
        println!("serving {} at http://localhost:{p}/", dir.display());
        thread::spawn(move || serve::run(l, dir, Some(rr)));
        Some(r)
    } else {
        None
    };

    let (tx, rx) = mpsc::channel();
    let mut w = notify::recommended_watcher(move |e: notify::Result<notify::Event>| {
        if let Ok(e) = e {
            if !matches!(e.kind, notify::EventKind::Access(_))
                && e.paths.iter().any(|p| !is_ignored(p))
            {
                let _ = tx.send(());
            }
        }
    })
    .map_err(|e| e.to_string())?;
    for d in ["crates", "examples"] {
        let p = root.join(d);
        if p.exists() {
            w.watch(&p, RecursiveMode::Recursive)
                .map_err(|e| format!("watch {}: {e}", p.display()))?;
        }
    }
    for f in ["Cargo.toml", "Cargo.lock"] {
        w.watch(&root.join(f), RecursiveMode::NonRecursive)
            .map_err(|e| e.to_string())?;
    }
    println!("watching crates/, examples/, Cargo.toml, Cargo.lock (Ctrl-C to stop)");

    let mut deb = Debounce::new(Duration::from_millis(300));
    deb.push(Instant::now()); // initial build
    let mut job: Option<(Arc<Cancel>, thread::JoinHandle<()>)> = None;
    loop {
        let ev = match deb.remaining(Instant::now()) {
            Some(d) => rx.recv_timeout(d),
            None => rx.recv().map_err(|_| mpsc::RecvTimeoutError::Disconnected),
        };
        match ev {
            Ok(()) => {
                if let Some((c, h)) = job.take() {
                    c.store(true, Ordering::SeqCst);
                    let _ = h.join();
                    println!("change detected, restarting build");
                }
                deb.push(Instant::now());
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if deb.poll(Instant::now()) {
                    let c = Arc::new(Cancel::new(false));
                    let (c2, o2, r2, root2) =
                        (c.clone(), o.clone(), reloader.clone(), root.clone());
                    job = Some((
                        c,
                        thread::spawn(move || {
                            let t = Instant::now();
                            match rebuild(&root2, &o2, &c2) {
                                Ok(()) => {
                                    println!("build ok in {:.1}s", t.elapsed().as_secs_f32());
                                    if let Some(r) = r2 {
                                        r.notify();
                                    }
                                }
                                Err(Fail::Cancelled) => {}
                                Err(Fail::Msg(m)) => eprintln!("build failed: {m}"),
                            }
                        }),
                    ));
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => return Err("watcher stopped".into()),
        }
    }
}
