//! `play`: serves a game to the browser on this computer, and sends it each new version. The
//! page keeps the player's input, and plays it again with the new code.
use crate::bots;
use crate::cli::{make_page, on_save};
use crate::project::Project;
use crate::web::{picture_files, quote, style_files};
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Condvar, Mutex};
use std::time::Duration;

/// What the page asks for next: a number that grows with each save, the page itself, and a
/// message in JSON.
static STATE: Mutex<(u64, String, String)> = Mutex::new((0, String::new(), String::new()));
static CHANGED: Condvar = Condvar::new();

const WAITING: &str = "<!DOCTYPE html><meta charset=utf-8><title>Game</title><body style='background:#0b0d12;color:#fff;font:16px/1.5 ui-monospace,monospace;padding:24px;white-space:pre-wrap'>";

pub fn play(p: &mut Project) -> Result<(), String> {
    // Only this computer can connect.
    let listener = (8000..8100).find_map(|port| TcpListener::bind(("127.0.0.1", port)).ok());
    let listener = listener.ok_or("no free port between 8000 and 8099")?;
    println!("playing on http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for c in listener.incoming().flatten() {
            std::thread::spawn(move || answer(c));
        }
    });
    on_save(p, |d| (picture_files(d), style_files(d)), |p, start| {
        let (ok, text) = p.results(start, true, false, bots::WORK / 10);
        println!("{text}");
        // The game comes first when only a test fails, since playing may show why.
        let made = make_page(p, "-O0", true);
        let (page, code, problem) = match made {
            Ok((page, x)) => {
                let code = format!(
                    r#"{{"title":{},"width":{},"height":{},"locs":{},"files":{},"pictures":{},"wasm":"{}"}}"#,
                    quote(&x.title), x.width, x.height, x.locs, x.files, x.pictures, x.wasm
                );
                (Some(page), code, String::new())
            }
            Err(e) => (None, "null".into(), e),
        };
        if ok && !problem.is_empty() {
            println!("{problem}");
        }
        println!("in the browser after {:.0} ms", start.elapsed().as_secs_f64() * 1e3);
        let text = if ok && !problem.is_empty() { &problem } else { &text };
        let shown = if ok && problem.is_empty() { "\"\"".into() } else { quote(text.trim_end()) };
        let mut s = STATE.lock().unwrap();
        s.0 += 1;
        match page {
            Some(page) => s.1 = page.replace("{{VERSION}}", &s.0.to_string()).replace("{{PROBLEM}}", &shown),
            None if s.1.is_empty() || s.1.starts_with(WAITING) => {
                let text = text.replace('&', "&amp;").replace('<', "&lt;");
                s.1 = format!("{WAITING}{text}<script>fetch('/next?after={}').then(() => location.reload())</script>", s.0);
            }
            None => {}
        }
        s.2 = format!(r#"{{"version":{},"ok":{},"text":{},"game":{code}}}"#, s.0, ok && problem.is_empty(), quote(text.trim_end()));
        CHANGED.notify_all();
    })
    .map_err(|e| e.to_string())
}

fn answer(mut c: TcpStream) {
    let _ = c.set_read_timeout(Some(Duration::from_secs(5)));
    let mut lines = BufReader::new(&c).lines().map_while(Result::ok);
    let Some(first) = lines.next() else { return };
    let host = lines.take_while(|l| !l.is_empty()).take(100).find_map(|l| {
        let (k, v) = l.split_once(':')?;
        k.eq_ignore_ascii_case("host").then(|| v.trim().to_string())
    });
    // A web site can point its own name at this computer, and must not get to read the code.
    let host = host.unwrap_or_default();
    let known = ["127.0.0.1:", "localhost:"].iter().any(|h| host.starts_with(h));
    let path = first.split(' ').nth(1).unwrap_or("");
    let mut s = STATE.lock().unwrap();
    let (status, kind, body) = if !known {
        ("403 Forbidden", "text/plain", String::new())
    } else if let Some(n) = path.strip_prefix("/next?after=") {
        let after = n.parse().unwrap_or(0);
        // The page asks again after a while, so a closed page doesn't keep a thread forever.
        s = CHANGED.wait_timeout_while(s, Duration::from_secs(25), |s| s.0 <= after).unwrap().0;
        ("200 OK", "application/json", if s.0 > after { s.2.clone() } else { "null".into() })
    } else if path == "/" {
        s = CHANGED.wait_timeout_while(s, Duration::from_secs(25), |s| s.0 == 0).unwrap().0;
        ("200 OK", "text/html; charset=utf-8", s.1.clone())
    } else {
        ("404 Not Found", "text/plain", String::new())
    };
    drop(s);
    let head = format!("HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n", body.len());
    let _ = c.write_all(head.as_bytes()).and_then(|_| c.write_all(body.as_bytes()));
}
