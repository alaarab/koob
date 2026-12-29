//! Objects for the last live page. A change to numbers alone keeps the work running.
//! Background compilers read and write pipes, so stopping play leaves no files.
use super::SHARED;
use std::io::{Read, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, OnceLock};

struct Piece {
    code: String,
    object: OnceLock<Vec<u8>>,
    optimize: bool,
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
}

impl Piece {
    fn compile(&self, background: Option<&Mutex<Work>>) -> Option<()> {
        let mut cmd = Command::new("clang");
        cmd.args(SHARED).args(["--target=wasm32", "-mbulk-memory", "-nostdlib", "-c", "-", "-o", "-"]);
        // Spend time optimizing only while idle.
        // A caller must not learn anything about a replaceable function
        // from its current definition, even when clang could fold the call.
        if background.is_some() && self.optimize { cmd.arg("-O1"); }
        if background.is_some() {
            #[cfg(unix)]
            {
                use std::os::unix::process::CommandExt;
                #[cfg(target_os = "linux")]
                let parent = std::process::id();
                // Only system calls between fork and exec. On Linux also stop
                // the compiler if play is killed without a chance to cancel.
                unsafe {
                    cmd.pre_exec(move || {
                        libc::setpriority(libc::PRIO_PROCESS, 0, 19);
                        #[cfg(target_os = "linux")]
                        if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) != 0 || libc::getppid() as u32 != parent {
                            return Err(std::io::Error::from_raw_os_error(libc::EINTR));
                        }
                        Ok(())
                    });
                }
            }
            #[cfg(windows)]
            {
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
        let written = input.write_all(self.code.as_bytes());
        drop(input);
        let read = output.read_to_end(&mut bytes);
        let mut child = {
            let mut w = work.lock().unwrap();
            let at = w.running.iter().position(|c| c.id() == id)?;
            w.running.swap_remove(at)
        };
        if child.wait().ok()?.success() && written.is_ok() && read.is_ok() && !bytes.is_empty() {
            let _ = self.object.set(bytes);
            Some(())
        } else { None }
    }
}

impl Groups {
    fn stop(&mut self) {
        let work = std::mem::take(&mut self.work);
        let mut w = work.lock().unwrap();
        w.stopped = true;
        for child in &mut w.running { let _ = child.kill(); }
    }

    pub(crate) fn start(&self) {
        if std::mem::replace(&mut self.work.lock().unwrap().started, true) { return; }
        let missing: Vec<_> = self.pieces.iter().rev().filter(|p| p.object.get().is_none()).cloned().collect();
        for i in 0..2.min(missing.len()) {
            let pieces: Vec<_> = missing.iter().skip(i).step_by(2).cloned().collect();
            let work = self.work.clone();
            let _ = std::thread::Builder::new().spawn(move || {
                // Leave time for the browser to receive the page.
                std::thread::sleep(std::time::Duration::from_millis(50));
                for p in pieces {
                    if work.lock().unwrap().stopped || p.compile(Some(&work)).is_none() { break; }
                }
            });
        }
    }

    pub(super) fn build(&mut self, tool: blake3::Hash, direct: bool, files: Vec<String>, linker: &Path, wasm: &Path) -> bool {
        self.stop();
        let count = files.len();
        let same = self.tool.replace(tool) == Some(tool) && self.pieces.len() == count;
        // Count changes separately from compilation still outstanding. In
        // particular a burst of saves can leave every object unfinished.
        let mut changed = 0;
        let mut whole = !same;
        self.pieces = files.into_iter().enumerate().map(|(i, code)| {
            let runtime = i + 1 == count;
            if let Some(p) = self.pieces.get(i).filter(|p| same && p.code == code) {
                if p.object.get().is_some() { return p.clone(); }
            } else {
                changed += 1;
                whole |= runtime;
            }
            Arc::new(Piece { code, optimize: !runtime && !direct, object: OnceLock::new() })
        }).collect();
        // On the tower game six groups still cost fewer instructions than
        // a whole compile. Seven cost more. Rebuild a changed runtime with
        // the game, since a change of state usually affects both.
        if whole || changed > 6 || count == 0 { return false; }
        let missing: Vec<_> = self.pieces.iter().rev().filter(|p| p.object.get().is_none()).collect();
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
        if direct { cmd.arg("--export=__stack_pointer"); }
        self.pieces.iter().enumerate().all(|(i, p)| {
            let path = dir.join(format!("{i}.o"));
            cmd.arg(&path);
            std::fs::write(path, p.object.get().unwrap()).is_ok()
        }) && cmd.arg("-o").arg(wasm).status().is_ok_and(|s| s.success())
    }
}
