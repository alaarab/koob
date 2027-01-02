//! `play`: serves a game to the browser on this computer, and sends it each new version. The
//! page keeps the player's input, and plays it again with the new code.
use crate::bots;
use crate::cli::{on_save, Page, Wasm};
use crate::project::Project;
use crate::web::{picture_files, quote, style_files};
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Condvar, Mutex};
use std::time::{Duration, SystemTime};

/// The last good page and its game outlive a failed save.
struct State {
    /// Starts at the time in milliseconds, so a page from an earlier server never has a number of this one.
    version: u64,
    /// Whether the last save compiled.
    built: bool,
    /// A hash of the page with its game. A client says which one it shows, so it gets another one
    /// only if that differs, no matter which saves it missed or which server it comes from.
    id: String,
    page: String,
    game: String,
    results: String,
    problem: String,
}

impl State {
    /// A client that shows something keeps it while the code doesn't compile. A new one gets the last good game.
    fn news(&self, shown: &str) -> String {
        let game = if shown != self.id && (self.built || shown.is_empty()) { &self.game } else { "null" };
        format!(r#"{{"version":{},"id":"{}",{},"game":{game}}}"#, self.version, self.id, self.results)
    }
}

static STATE: Mutex<State> = Mutex::new(State {
    version: 0, built: false, id: String::new(), page: String::new(), game: String::new(), results: String::new(), problem: String::new(),
});
static CHANGED: Condvar = Condvar::new();

const WAITING: &str = "<!DOCTYPE html><meta charset=utf-8><title>Game</title><body style='background:#0b0d12;color:#fff;font:16px/1.5 ui-monospace,monospace;padding:24px;white-space:pre-wrap'>";

pub(crate) fn prepare(p: &mut Project, start: std::time::Instant, cache: &mut Wasm) -> (bool, String, Option<Result<Page, String>>) {
    let mut page = None;
    let (names, inside) = (p.file_names(), p.inside());
    let (ok, text) = p.results_with(start, true, false, bots::WORK / 10, |prog, h| {
        page = Some(Page::new(prog, h, &names, &inside, true, cache));
    });
    (ok, text, page)
}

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
    let mut cache = Wasm::default();
    on_save(p, |d| (picture_files(d), style_files(d)), |p, start| {
        let (ok, text, page) = prepare(p, start, &mut cache);
        println!("{text}");
        // The game comes first when only a test fails, since playing may show why.
        let page = page.unwrap_or_else(|| Err(text.clone()));
        let app = page.as_ref().is_ok_and(|page| page.app);
        let made = page.and_then(|page| page.build(p, "-O0", true, &mut cache));
        let (page, code, problem) = match made {
            Ok((page, x)) => {
                let code = format!(
                    r#"{{"app":{app},"title":{},"width":{},"height":{},"locs":{},"files":{},"pictures":{},"wasm":"{}"}}"#,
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
        s.version = if s.version == 0 { SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(1, |t| t.as_millis() as u64) } else { s.version + 1 };
        s.built = page.is_some();
        if let Some(page) = page {
            // This is the complete output before substituting the changing
            // version and test results. This also covers styles and pictures.
            s.id = blake3::Hasher::new().update(page.as_bytes()).update(code.as_bytes()).finalize().to_hex()[..32].into();
            s.page = page;
            s.game = code;
        }
        s.results = format!(r#""ok":{},"built":{},"text":{}"#, ok && problem.is_empty(), s.built, quote(text.trim_end()));
        s.problem = shown;
        if s.page.is_empty() || s.page.starts_with(WAITING) {
            let text = text.replace('&', "&amp;").replace('<', "&lt;");
            s.page = format!("{WAITING}{text}<script>const look = () => fetch('/next?after={}').then(r => r.json()).then(x => x ? location.reload() : look()).catch(() => setTimeout(look, 500)); look()</script>", s.version);
        }
        CHANGED.notify_all();
        let built = s.built;
        drop(s);
        if built { cache.groups.start(); }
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
        let (after, shown) = n.split_once("&game=").unwrap_or((n, ""));
        let after = after.parse().unwrap_or(0);
        // The page asks again after a while, so a closed page doesn't keep a thread forever.
        s = CHANGED.wait_timeout_while(s, Duration::from_secs(25), |s| s.version == 0 || s.version == after).unwrap().0;
        ("200 OK", "application/json", if s.version != 0 && s.version != after { s.news(shown) } else { "null".into() })
    } else if path == "/" {
        s = CHANGED.wait_timeout_while(s, Duration::from_secs(25), |s| s.version == 0).unwrap().0;
        ("200 OK", "text/html; charset=utf-8", s.page.replace("{{VERSION}}", &s.version.to_string()).replace("const shown = \"{{GAME}}\";", &format!("const shown = \"{}\";", s.id)).replace("{{PROBLEM}}", &s.problem).replace("{{BUILT}}", &s.built.to_string()))
    } else {
        ("404 Not Found", "text/plain", String::new())
    };
    drop(s);
    let head = format!("HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n", body.len());
    let _ = c.write_all(head.as_bytes()).and_then(|_| c.write_all(body.as_bytes()));
}
