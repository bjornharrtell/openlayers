//! Cancellable child processes and the wasm build pipeline.

use crate::util::{lock_version, parse_cli_version};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

pub type Cancel = AtomicBool;

#[derive(Debug)]
pub enum Fail {
    Cancelled,
    Msg(String),
}

impl From<String> for Fail {
    fn from(s: String) -> Fail {
        Fail::Msg(s)
    }
}

/// Run a command; kill it when `cancel` is set. Stdout is captured when `capture`.
pub fn run(mut cmd: Command, cancel: &Cancel, capture: bool) -> Result<String, Fail> {
    if capture {
        cmd.stdout(Stdio::piped());
    }
    let desc = format!("{:?}", cmd.get_program());
    let mut child = cmd
        .spawn()
        .map_err(|e| Fail::Msg(format!("cannot run {desc}: {e}")))?;
    let reader = child.stdout.take().map(|mut o| {
        thread::spawn(move || {
            let mut s = String::new();
            let _ = o.read_to_string(&mut s);
            s
        })
    });
    let status = loop {
        if cancel.load(Ordering::SeqCst) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(Fail::Cancelled);
        }
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) => thread::sleep(Duration::from_millis(40)),
            Err(e) => return Err(Fail::Msg(format!("{desc}: {e}"))),
        }
    };
    let out = reader
        .map(|r| r.join().unwrap_or_default())
        .unwrap_or_default();
    if status.success() {
        Ok(out)
    } else {
        Err(Fail::Msg(format!("{desc} failed ({status})")))
    }
}

pub fn cargo() -> Command {
    Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
}

/// The rust/ workspace root: nearest ancestor of the cwd holding crates/ol-wasm.
pub fn root() -> PathBuf {
    let cwd = std::env::current_dir().unwrap_or_default();
    for a in cwd.ancestors() {
        if a.join("crates/ol-wasm").is_dir() && a.join("Cargo.toml").is_file() {
            return a.to_path_buf();
        }
    }
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

pub fn have(tool: &str) -> bool {
    Command::new(tool)
        .arg("--version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok()
}

/// Find the .wasm artifact path in cargo `--message-format=json` output.
pub fn find_wasm(json_lines: &str) -> Option<PathBuf> {
    let mut found = None;
    for l in json_lines.lines() {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(l) else {
            continue;
        };
        if v["reason"] != "compiler-artifact"
            || v["target"]["name"] != "ol_wasm" && v["target"]["name"] != "ol-wasm"
        {
            continue;
        }
        for f in v["filenames"].as_array().into_iter().flatten() {
            if let Some(s) = f.as_str().filter(|s| s.ends_with(".wasm")) {
                found = Some(PathBuf::from(s));
            }
        }
    }
    found
}

fn check_bindgen(root: &Path) -> Result<(), String> {
    let lock =
        std::fs::read_to_string(root.join("Cargo.lock")).map_err(|e| format!("Cargo.lock: {e}"))?;
    let want = lock_version(&lock, "wasm-bindgen").ok_or("wasm-bindgen not found in Cargo.lock")?;
    let hint = format!("install it with: cargo install wasm-bindgen-cli --version {want} --locked");
    let out = Command::new("wasm-bindgen")
        .arg("--version")
        .output()
        .map_err(|_| format!("wasm-bindgen CLI not found on PATH; {hint}"))?;
    let got = parse_cli_version(&String::from_utf8_lossy(&out.stdout)).unwrap_or_default();
    if got != want {
        return Err(format!(
            "wasm-bindgen CLI is {got} but Cargo.lock has wasm-bindgen {want}; {hint}"
        ));
    }
    Ok(())
}

fn size(p: &Path) -> u64 {
    std::fs::metadata(p).map(|m| m.len()).unwrap_or(0)
}

fn gzip_size(p: &Path) -> Result<usize, String> {
    let data = std::fs::read(p).map_err(|e| e.to_string())?;
    let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
    e.write_all(&data).map_err(|e| e.to_string())?;
    Ok(e.finish().map_err(|e| e.to_string())?.len())
}

/// Build ol-wasm, run wasm-bindgen, optionally wasm-opt, copy ol.css, print sizes.
pub fn wasm(root: &Path, release: bool, out_dir: &Path, cancel: &Cancel) -> Result<(), Fail> {
    check_bindgen(root)?;
    let mut c = cargo();
    c.current_dir(root).args([
        "build",
        "-p",
        "ol-wasm",
        "--target",
        "wasm32-unknown-unknown",
    ]);
    c.arg("--message-format=json-render-diagnostics");
    if release {
        c.arg("--release");
    }
    let json = run(c, cancel, true)?;
    let wasm = find_wasm(&json)
        .ok_or_else(|| String::from("cargo did not report an ol_wasm .wasm artifact"))?;
    let out_dir = root.join(out_dir);
    let mut b = Command::new("wasm-bindgen");
    b.current_dir(root)
        .args(["--target", "web", "--out-dir"])
        .arg(&out_dir)
        .arg(&wasm);
    run(b, cancel, false)?;
    let css = root.join("crates/ol-controls/ol.css");
    std::fs::copy(&css, out_dir.join("ol.css")).map_err(|e| format!("copy ol.css: {e}"))?;
    let p = out_dir.join("ol_wasm_bg.wasm");
    println!("raw: {} bytes", size(&p));
    if have("wasm-opt") {
        let tmp = out_dir.join("ol_wasm_bg.wasm.opt");
        let mut o = Command::new("wasm-opt");
        o.arg("-Oz").arg(&p).arg("-o").arg(&tmp);
        run(o, cancel, false)?;
        std::fs::rename(&tmp, &p).map_err(|e| e.to_string())?;
        println!("wasm-opt: {} bytes", size(&p));
    }
    println!("gzip: {} bytes", gzip_size(&p)?);
    println!("output: {}", out_dir.display());
    Ok(())
}
