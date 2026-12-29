//! Objects for the last live page. A change to numbers alone keeps the work running.
//! Use pipes when possible. Some linkers need files even for a background build.
use super::SHARED;
use std::io::{Read, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, OnceLock};

struct Piece {
    code: String,
    object: OnceLock<Vec<u8>>,
    // A fallback can need this group before the optimized copy is ready.
    quick: OnceLock<Vec<u8>>,
    optimize: bool,
    direct: bool,
}

#[derive(Default)]
struct Work {
    started: bool,
    stopped: bool,
    running: Vec<Child>,
}

#[derive(Default)]
pub(crate) struct Groups {
    tool: Option<blake3::Hash>,
    pieces: Vec<Arc<Piece>>,
    work: Arc<Mutex<Work>>,
    finish: Option<Box<dyn FnOnce(Vec<u8>) + Send>>,
    linker: Option<std::path::PathBuf>,
}

impl Piece {
    fn available(&self) -> Option<&Vec<u8>> {
        self.object.get().or_else(|| self.quick.get())
    }

    fn compile(&self, background: Option<&Mutex<Work>>) -> Option<()> {
        let mut cmd = Command::new("clang");
        cmd.args(SHARED).args(["--target=wasm32", "-mbulk-memory", "-nostdlib", "-c", "-", "-o", "-"]);
        if self.direct { cmd.arg("-mmutable-globals"); }
        if background.is_some() && self.optimize { cmd.arg("-O1"); }
        let bytes = run(cmd, self.code.as_bytes(), background, None)?;
        let target = if self.optimize && background.is_none() { &self.quick } else { &self.object };
        let _ = target.set(bytes);
        Some(())
    }
}

fn run(mut cmd: Command, data: &[u8], background: Option<&Mutex<Work>>, file: Option<&Path>) -> Option<Vec<u8>> {
    if background.is_some() {
        // Tests wait for this work on the same footing as other test jobs.
        let idle = std::env::var_os("KOOB_TEST_PRIORITY").is_none();
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            #[cfg(target_os = "linux")]
            let parent = std::process::id();
            // Only system calls between fork and exec. On Linux also stop
            // the compiler if play is killed without a chance to cancel.
            unsafe {
                cmd.pre_exec(move || {
                    if idle { libc::setpriority(libc::PRIO_PROCESS, 0, 19); }
                    #[cfg(target_os = "linux")]
                    if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) != 0 || libc::getppid() as u32 != parent {
                        return Err(std::io::Error::from_raw_os_error(libc::EINTR));
                    }
                    Ok(())
                });
            }
        }
        #[cfg(windows)]
        if idle {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x40); // IDLE_PRIORITY_CLASS
        }
    }
    let mut child = cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let mut input = child.stdin.take()?;
    let mut output = child.stdout.take()?;
    let id = child.id();
    let local = Mutex::new(Work::default());
    let work = background.unwrap_or(&local);
    {
        let mut w = work.lock().unwrap();
        if w.stopped { let _ = child.kill(); }
        w.running.push(child);
    }
    let mut bytes = vec![];
    let written = input.write_all(data);
    drop(input);
    let read = output.read_to_end(&mut bytes);
    let mut child = {
        let mut w = work.lock().unwrap();
        let at = w.running.iter().position(|c| c.id() == id)?;
        w.running.swap_remove(at)
    };
    if !child.wait().ok()?.success() || written.is_err() || read.is_err() { return None; }
    if let Some(path) = file { bytes = std::fs::read(path).ok()?; }
    (!bytes.is_empty()).then_some(bytes)
}

// Send the objects as one ar archive. With --whole-archive there is no
// need for a symbol index, or files to clean up if play is killed.
fn pipe(linker: &Path, pieces: &[Arc<Piece>], work: &Mutex<Work>) -> Option<Vec<u8>> {
    let mut archive = b"!<arch>\n".to_vec();
    for (i, piece) in pieces.iter().enumerate() {
        let bytes = piece.object.get()?;
        writeln!(archive, "{:<16}{:<12}{:<6}{:<6}{:<8}{:<10}`", format!("{i}.o/"), 0, 0, 0, 644, bytes.len()).ok()?;
        archive.extend(bytes);
        if bytes.len() % 2 != 0 { archive.push(b'\n'); }
    }
    let mut cmd = super::wasm_linker(linker);
    cmd.args(["--export=__stack_pointer", "--whole-archive", "/dev/stdin", "-o", "-"]);
    run(cmd, &archive, Some(work), None)
}

pub(super) fn trace(message: &str) {
    if std::env::var_os("KOOB_LIVE_ROUTE").is_some() { eprintln!("base: {message}"); }
}

fn link(linker: &Path, pieces: &[Arc<Piece>], work: &Mutex<Work>) -> Option<Vec<u8>> {
    if pieces.iter().any(|p| p.object.get().is_none()) {
        trace("background compilation failed");
        return None;
    }
    if cfg!(unix) && std::env::var_os("KOOB_LIVE_FILES").is_none() {
        if let Some(bytes) = pipe(linker, pieces, work).filter(|b| wasmparser::validate(b).is_ok()) {
            return Some(bytes);
        }
        if work.lock().unwrap().stopped { return None; }
        trace("pipe link failed, retrying with files");
    }
    trace("linking through files");
    let bytes = crate::objects::temporary(|dir| {
        let mut cmd = super::wasm_linker(linker);
        cmd.arg("--export=__stack_pointer");
        for (i, piece) in pieces.iter().enumerate() {
            let path = dir.join(format!("{i}.o"));
            std::fs::write(&path, piece.object.get()?).ok()?;
            cmd.arg(path);
        }
        let wasm = dir.join("game.wasm");
        cmd.arg("-o").arg(&wasm);
        run(cmd, &[], Some(work), Some(&wasm))
    }).ok().flatten().filter(|b| wasmparser::validate(b).is_ok());
    if bytes.is_none() { trace("file link failed"); }
    bytes
}

impl Groups {
    fn stop(&mut self) {
        let work = std::mem::take(&mut self.work);
        let mut w = work.lock().unwrap();
        w.stopped = true;
        for child in &mut w.running { let _ = child.kill(); }
    }

    pub(super) fn on_link(&mut self, finish: impl FnOnce(Vec<u8>) + Send + 'static) {
        self.finish = Some(Box::new(finish));
    }

    pub(crate) fn start(&mut self) {
        if std::mem::replace(&mut self.work.lock().unwrap().started, true) { return; }
        let missing: Vec<_> = self.pieces.iter().rev().filter(|p| {
            p.object.get().is_none() && (self.linker.is_some() || p.quick.get().is_none())
        }).cloned().collect();
        let finish = self.finish.take();
        if missing.is_empty() { return; }
        let work = self.work.clone();
        let pieces = self.pieces.clone();
        let linker = self.linker.take();
        let _ = std::thread::Builder::new().spawn(move || {
            // A direct edit can use the optimized game only once every
            // piece is ready. Start those jobs as soon as the page is out.
            let workers = if linker.is_some() {
                std::thread::available_parallelism().map_or(1, |n| n.get()).min(4)
            } else {
                std::thread::sleep(std::time::Duration::from_millis(50));
                2
            };
            let count = workers.min(missing.len());
            let next = Mutex::new(missing.into_iter());
            let compile = || loop {
                let Some(p) = next.lock().unwrap().next() else { return };
                if work.lock().unwrap().stopped || p.compile(Some(&work)).is_none() { return; }
            };
            std::thread::scope(|s| {
                for _ in 1..count {
                    let _ = std::thread::Builder::new().spawn_scoped(s, compile);
                }
                compile();
            });
            let (Some(path), Some(finish)) = (linker, finish) else { return };
            if work.lock().unwrap().stopped { return; }
            let Some(bytes) = link(&path, &pieces, &work) else { return };
            finish(bytes);
        });
    }

    pub(super) fn build(&mut self, tool: blake3::Hash, direct: bool, files: Vec<String>, linker: &Path, wasm: &Path) -> bool {
        self.stop();
        self.finish = None;
        self.linker = direct.then(|| linker.to_owned());
        let count = files.len();
        let same = self.tool.replace(tool) == Some(tool) && self.pieces.len() == count;
        // Count changes separately from compilation still outstanding. In
        // particular a burst of saves can leave every object unfinished.
        let mut changed = 0;
        let mut whole = !same;
        self.pieces = files.into_iter().enumerate().map(|(i, code)| {
            let runtime = i + 1 == count;
            if let Some(p) = self.pieces.get(i).filter(|p| same && p.code == code) {
                if p.available().is_some() { return p.clone(); }
            } else {
                changed += 1;
                whole |= runtime;
            }
            Arc::new(Piece { code, direct, optimize: !runtime, quick: OnceLock::new(), object: OnceLock::new() })
        }).collect();
        // On one core the tower game breaks even at four of seven groups
        // for a direct build, six of twelve otherwise. A changed runtime
        // usually means the state changed too, so rebuild the whole game.
        let limit = if direct { 4 } else { 6 };
        if whole || changed > limit || count == 0 { return false; }
        let missing: Vec<_> = self.pieces.iter().rev().filter(|p| p.available().is_none()).collect();
        let workers = std::thread::available_parallelism().map_or(1, |n| n.get()).min(4).min(missing.len());
        let queue = Mutex::new(missing.into_iter());
        let ready = std::thread::scope(|s| {
            let jobs: Vec<_> = (0..workers).map(|_| s.spawn(|| {
                loop {
                    let Some(piece) = queue.lock().unwrap().next() else { return true };
                    if piece.compile(None).is_none() { return false; }
                }
            })).collect();
            jobs.into_iter().all(|j| j.join().unwrap())
        });
        if !ready { return false; }
        let dir = wasm.parent().unwrap();
        let mut cmd = super::wasm_linker(linker);
        if direct { cmd.arg("--export=__stack_pointer").stderr(Stdio::null()); }
        self.pieces.iter().enumerate().all(|(i, p)| {
            let path = dir.join(format!("{i}.o"));
            cmd.arg(&path);
            std::fs::write(path, p.available().unwrap()).is_ok()
        }) && cmd.arg("-o").arg(wasm).status().is_ok_and(|s| s.success())
    }
}
