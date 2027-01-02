//! Compiles the pieces of a large executable side by side, and keeps the results, so that the next build only compiles the pieces that an edit changed.
use crate::NAME;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, SystemTime};

/// What is kept: nothing that wasn't used for this long, and the newest of the rest up to this many bytes.
const KEEP: (Duration, u64) = (Duration::from_secs(14 * 24 * 60 * 60), 500 << 20);

/// The folder for this in the user's own cache. Without one, nothing is kept.
fn folder() -> Option<PathBuf> {
    // A wrapper can change flags only when producing an object. Neither
    // preprocessing nor asking for the command line sees those changes.
    if std::env::var_os("CLANG").is_some() { return None; }
    let var = |name: &str| std::env::var_os(name).map(PathBuf::from).filter(|p| p.is_absolute());
    let system = || match std::env::consts::OS {
        "windows" => var("LOCALAPPDATA"),
        "macos" => var("HOME").map(|h| h.join("Library/Caches")),
        _ => var("HOME").map(|h| h.join(".cache")),
    };
    let caches = var("XDG_CACHE_HOME").or_else(system);
    let dir = caches?.join(NAME).join("objects");
    std::fs::create_dir_all(&dir).ok()?;
    Some(dir)
}

/// For how many seconds of work clang may try to make the fastest code. CLANG_SECONDS can name others.
pub fn patience() -> u64 {
    std::env::var("CLANG_SECONDS").ok().and_then(|s| s.parse().ok()).unwrap_or(60)
}
/// Lets a program only compute for that long, and everything it starts. A busy computer doesn't count, as waiting is no work.
/// Windows has nothing so simple, so it has no limit there. This makes the start slower for a program that uses much memory.
fn limit(c: &mut Command) {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        let seconds = patience();
        // Only calls that are allowed between fork and exec.
        unsafe {
            c.pre_exec(move || {
                let mut most: libc::rlimit = std::mem::zeroed();
                if libc::getrlimit(libc::RLIMIT_CPU, &mut most) == 0 {
                    most.rlim_cur = (seconds as libc::rlim_t).min(most.rlim_max);
                    libc::setrlimit(libc::RLIMIT_CPU, &most);
                }
                Ok(())
            });
        }
    }
    #[cfg(not(unix))]
    let _ = c;
}
/// Whether the limit ended it: clang itself, or the process that it started for the work, which it then names.
fn out_of_time(out: &std::process::Output) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        // Linux and macOS have words of their own for this signal, which clang repeats.
        let said = |what: &str| out.stderr.windows(what.len()).any(|w| w.eq_ignore_ascii_case(what.as_bytes()));
        out.status.signal() == Some(libc::SIGXCPU) || !out.status.success() && (said("cpu time limit exceeded") || said("cputime limit exceeded"))
    }
    #[cfg(not(unix))]
    {
        let _ = out;
        false
    }
}
/// How clang ended.
#[derive(PartialEq)]
pub enum Clang {
    Done,
    /// It did it only without writing out the rounds of loops, so more time could make faster code.
    Slower,
    Failed,
}
/// Runs clang. Some small loops in loops keep it busy for days if it writes out every round, so then it has to do without that.
pub fn clang(c: &mut Command) -> std::io::Result<Clang> {
    limit(c);
    c.stdout(Stdio::inherit()).stderr(Stdio::piped());
    let mut out = c.output()?;
    let slow = out_of_time(&out);
    if slow {
        println!("clang did not finish within {} seconds of work. Trying again without writing out the rounds of loops, which can make the program slower. CLANG_SECONDS=600 gives it more", patience());
        // In front, as a program in clang's place may take the last argument for the output.
        let mut again = Command::new(c.get_program());
        again.arg("-fno-unroll-loops").args(c.get_args()).stdout(Stdio::inherit()).stderr(Stdio::piped());
        limit(&mut again);
        out = again.output()?;
    }
    let _ = std::io::stderr().write_all(&out.stderr);
    if out_of_time(&out) {
        println!("clang did not finish within {} seconds of work, twice", patience());
    }
    Ok(match out.status.success() {
        false => Clang::Failed,
        true if slow => Clang::Slower,
        true => Clang::Done,
    })
}

/// The start of each piece's key: everything that its object depends on besides its code. Whatever is added here, each part has its length in
/// front, so that no two lists of parts look the same.
fn start<'a>(parts: impl IntoIterator<Item = &'a [u8]>) -> blake3::Hasher {
    let mut h = blake3::Hasher::new();
    for part in parts {
        h.update(&(part.len() as u64).to_le_bytes());
        h.update(part);
    }
    h
}
/// Asks clang itself what it would do, as settings in the environment, files of its own and a script in its place can all change that. The first
/// answer has its version and all arguments in the end, the second one everything that the system's headers say.
fn tool(program: &str, flags: &[&str], source: PathBuf, code: &str) -> Option<blake3::Hasher> {
    std::fs::write(&source, code).ok()?;
    let ask = |more: &[&str]| {
        let out = Command::new(program).args(flags).args(more).arg(&source).args(["-o", "-"]).stdin(Stdio::null()).output().ok()?;
        out.status.success().then_some(out)
    };
    let (does, headers) = std::thread::scope(|s| {
        let headers = s.spawn(|| ask(&["-E", "-P", "-dD"]));
        (ask(&["-###"]), headers.join().unwrap())
    });
    // Each build has another folder for its files.
    let mut does = String::from_utf8(does?.stderr).ok()?.replace("\\\\", "\\");
    // Include the driver and the compiler it runs.
    let file = |path: &str| std::fs::metadata(path).ok().map(|m| format!("{} {:?}", m.len(), m.modified().ok())).unwrap_or_default();
    let real = does.lines().find_map(|l| l.trim_start().strip_prefix('"')?.split('"').next()).map(file)?;
    let path = if Path::new(program).components().count() == 1 {
        let program = if cfg!(windows) && Path::new(program).extension().is_none() { format!("{program}.exe") } else { program.into() };
        std::env::split_paths(&std::env::var_os("PATH")?).map(|d| d.join(&program)).find(|p| p.is_file())?
    } else { PathBuf::from(program) };
    let path = std::path::absolute(path).ok()?;
    let driver = file(path.to_str()?);
    // Only the temporary source path changes between invocations. Keep compiler
    // and include paths intact, even when they are below the working directory.
    does = does.replace(source.to_str()?, "runtime.c");
    // A compiler wrapper can use the deployment target even when the local clang ignores it.
    let target = std::env::var("MACOSX_DEPLOYMENT_TARGET").unwrap_or_default();
    let parts = [env!("CARGO_PKG_VERSION"), env!("BUILD_ID"), program, path.to_str()?, &driver, &real, &does, &target];
    Some(start(parts.into_iter().map(|p| p.as_bytes()).chain([&headers?.stdout[..]]).chain(flags.iter().map(|f| f.as_bytes()))))
}

// A process that is killed leaves its pieces behind. The system drops its lock,
// even on a computer where the next build sees different process numbers.
const MARKER: &str = ".building-pieces";
fn mark(dir: &Path) -> std::io::Result<std::fs::File> {
    let file = std::fs::File::create_new(dir.join(MARKER))?;
    file.try_lock()?;
    // An empty marker can still belong to a process about to take the lock.
    file.set_len(1)?;
    Ok(file)
}

fn interrupted(temp: &Path) {
    let Ok(entries) = std::fs::read_dir(temp) else { return };
    let prefix = format!("{NAME}-");
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some((pid, stamp)) = name.to_str().and_then(|s| s.strip_prefix(&prefix)).and_then(|s| s.split_once('-')) else { continue };
        if pid.parse::<u32>().is_err() || stamp.parse::<u128>().is_err() || !entry.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        let dir = entry.path();
        let marker = dir.join(MARKER);
        if !marker.symlink_metadata().is_ok_and(|m| m.is_file() && m.len() == 1) {
            continue;
        }
        let Ok(file) = std::fs::File::options().write(true).open(&marker) else { continue };
        if file.try_lock().is_err() {
            continue;
        }
        // Only our own files. A temporary directory can be shared.
        let Ok(files) = std::fs::read_dir(&dir) else { continue };
        for part in files.flatten() {
            let path = part.path();
            let numbered = path.file_stem().and_then(|n| n.to_str()).is_some_and(|n| n.parse::<usize>().is_ok());
            // Clang writes a sibling such as 0-39f7a5d6.o.tmp before the rename.
            let partial = path.file_name().and_then(|n| n.to_str()).and_then(|n| n.strip_suffix(".o.tmp"))
                .and_then(|n| n.split_once('-')).is_some_and(|(index, suffix)| {
                    index.parse::<usize>().is_ok() && !suffix.is_empty() && suffix.bytes().all(|x| x.is_ascii_hexdigit())
                });
            let linking = path.file_name().and_then(|n| n.to_str()).and_then(|n| n.strip_prefix("game.wasm.tmp"))
                .is_some_and(|suffix| suffix.len() == 7 && suffix.bytes().all(|x| x.is_ascii_hexdigit()));
            if part.file_name() == "runtime.c" || part.file_name() == "game.c" || part.file_name() == "game.wasm" || partial || linking || numbered && matches!(path.extension().and_then(|e| e.to_str()), Some("c" | "o")) {
                let _ = std::fs::remove_file(path);
            }
        }
        let _ = std::fs::remove_file(marker);
        drop(file);
        let _ = std::fs::remove_dir(dir);
    }
}

#[test]
fn only_interrupted_builds_are_removed() {
    let temp = std::env::temp_dir().join(format!("{NAME}-check-{}", std::process::id()));
    std::fs::create_dir(&temp).unwrap();
    let build = temp.join(format!("{NAME}-1-2"));
    let other = temp.join(format!("{NAME}-1-3"));
    std::fs::create_dir(&build).unwrap();
    std::fs::create_dir(&other).unwrap();
    std::fs::write(build.join("0.o"), b"piece").unwrap();
    std::fs::write(build.join("0-39f7a5d6.o.tmp"), b"unfinished").unwrap();
    std::fs::write(build.join("game.c"), b"source").unwrap();
    std::fs::write(build.join("game.wasm"), b"page").unwrap();
    std::fs::write(build.join("game.wasm.tmp39f7a5d"), b"unfinished").unwrap();
    let owner = mark(&build).unwrap();
    interrupted(&temp);
    assert!(build.join("0.o").exists());
    assert!(build.join("0-39f7a5d6.o.tmp").exists());
    drop(owner);
    interrupted(&temp);
    assert!(!build.exists() && other.exists());
    std::fs::remove_dir_all(temp).unwrap();
}

pub fn temporary<T>(run: impl FnOnce(&Path) -> T) -> std::io::Result<T> {
    // A folder that nobody else has, also if a temporary folder is shared by systems that count their processes on their own.
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |t| t.as_nanos());
    let temp = std::env::temp_dir();
    static CLEAN: std::sync::Once = std::sync::Once::new();
    CLEAN.call_once(|| interrupted(&temp));
    let own = temp.join(format!("{NAME}-{}-{now}", std::process::id()));
    std::fs::create_dir(&own)?;
    let owner = mark(&own).ok();
    let result = run(&own);
    let _ = std::fs::remove_dir_all(&own);
    drop(owner);
    Ok(result)
}

/// Compiles each piece with `clang FLAGS FILE.c -o FILE.o`, and calls `link` with the results.
pub fn build(own: &Path, program: &str, flags: &[&str], pieces: &[String], link: impl Fn(&[PathBuf]) -> bool) -> bool {
    let dir = folder();
    let ok = objects(program, flags, pieces, own, dir.as_deref()).is_some_and(|files| link(&files));
    if let Some(dir) = dir {
        clean(&dir);
    }
    ok
}

// Bind the bytes to their key too. Another valid object under this name is a miss.
fn checksum(path: &Path, object: &[u8]) -> blake3::Hash {
    start([path.file_name().unwrap().as_encoded_bytes()]).update(object).finalize()
}

fn take(kept: &Path) -> Option<Vec<u8>> {
    let mut all = std::fs::read(kept).ok()?;
    let hash = all.split_off(all.len().checked_sub(blake3::OUT_LEN)?);
    if checksum(kept, &all).as_bytes()[..] != hash[..] {
        return None;
    }
    let _ = std::fs::File::options().append(true).open(kept).and_then(|f| f.set_modified(SystemTime::now()));
    Some(all)
}
/// Another build can look for it at any time, so it appears all at once. If it can't be kept, only the next build is slower.
fn keep(kept: &Path, mut object: Vec<u8>, i: usize) {
    let new = kept.with_extension(format!("{}-{i}", std::process::id()));
    object.extend_from_slice(checksum(kept, &object).as_bytes());
    let Ok(mut file) = std::fs::File::create_new(&new) else { return };
    let written = file.write_all(&object);
    drop(file);
    if written.is_err() || std::fs::rename(&new, kept).is_err() {
        let _ = std::fs::remove_file(&new);
    }
}

fn objects(program: &str, flags: &[&str], pieces: &[String], own: &Path, dir: Option<&Path>) -> Option<Vec<PathBuf>> {
    // A release game has one changing piece. Start it straight away, while
    // the other thread checks clang and looks for the saved runtime.
    let web = pieces.len() == 1;
    let pair;
    let pieces = if let [game] = pieces {
        let (settings, _) = game.split_once(crate::cgen::RUNTIME)?;
        pair = [format!("#define PIECES\n{game}"), format!("{settings}#define PIECE\n{}", crate::cgen::RUNTIME)];
        &pair[..]
    } else { pieces };
    let key = std::sync::OnceLock::new();
    let next = AtomicUsize::new(0);
    let one = |i: usize| -> Option<PathBuf> {
        let code = &pieces[i];
        let place = || dir.filter(|_| !web || i != 0).and_then(|dir| {
            let start = key.get_or_init(|| {
                let source;
                let text = if web { code } else {
                    source = format!("#define PIECE\n{}", crate::cgen::RUNTIME);
                    &source
                };
                tool(program, flags, own.join("runtime.c"), text)
            }).as_ref()?;
            Some(dir.join(format!("{}.o", start.clone().update(code.as_bytes()).finalize().to_hex())))
        });
        let (source, object) = (own.join(format!("{i}.c")), own.join(format!("{i}.o")));
        let write = |path: &Path, what: &[u8]| std::fs::write(path, what).map_err(|e| println!("{}: {e}", path.display())).ok();
        if let Some(old) = place().as_deref().and_then(take) {
            write(&object, &old)?;
            return Some(object);
        }
        write(&source, code.as_bytes())?;
        let end = match clang(Command::new(program).args(flags).arg(&source).arg("-o").arg(&object)) {
            Ok(Clang::Failed) => return None,
            Ok(end) => end,
            Err(e) => {
                println!("could not start {program}, which this command needs: {e}");
                return None;
            }
        };
        // A later build may have more time, so this only keeps the best code.
        if let (Clang::Done, Some(p), Ok(new)) = (end, place(), std::fs::read(&object)) {
            keep(&p, new, i);
        }
        Some(object)
    };
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get()).min(pieces.len());
    let work = || {
        let mut mine = vec![];
        loop {
            let i = next.fetch_add(1, Ordering::Relaxed);
            if i >= pieces.len() {
                return mine;
            }
            let made = one(i);
            if made.is_none() {
                // The others have no use any more.
                next.store(pieces.len(), Ordering::Relaxed);
            }
            mine.push((i, made));
        }
    };
    let mut done: Vec<(usize, Option<PathBuf>)> = std::thread::scope(|s| {
        let threads: Vec<_> = (0..cores).map(|_| s.spawn(work)).collect();
        threads.into_iter().flat_map(|t| t.join().unwrap()).collect()
    });
    done.sort_unstable();
    let all: Option<Vec<PathBuf>> = done.into_iter().map(|d| d.1).collect();
    all.filter(|a| a.len() == pieces.len())
}

#[test]
fn everything_counts_in_a_key() {
    let of = |parts: &[&str]| start(parts.iter().map(|p| p.as_bytes())).finalize();
    // The versions of the language and clang, a setting, flags, path, target and source.
    let all = ["0.1.4", "clang 21", "", "-O3", "/bin/clang", "wasm32", "source"];
    let mut keys = vec![of(&all)];
    for i in 0..all.len() {
        let mut other = all;
        other[i] = "other";
        keys.push(of(&other));
    }
    keys.extend([of(&all[..4]), of(&["0.1.4", "clang 21", "-O3", ""]), of(&["0.1.4", "clang 21-O3", "", ""]), of(&all[..3])]);
    let count = keys.len();
    keys.sort_unstable_by_key(|k| *k.as_bytes());
    keys.dedup();
    assert_eq!(keys.len(), count);
}

/// Removes what is old or too much. Only files that this made are in the folder.
fn clean(dir: &Path) {
    let Ok(files) = std::fs::read_dir(dir) else { return };
    let mut files: Vec<_> = files.flatten().filter_map(|f| {
        let about = f.metadata().ok().filter(|m| m.is_file())?;
        Some((about.modified().ok()?, about.len(), f.path()))
    }).collect();
    files.sort_unstable_by(|a, b| b.cmp(a));
    let mut total = 0;
    for (used, len, path) in files {
        total += len;
        if total > KEEP.1 || used.elapsed().is_ok_and(|t| t > KEEP.0) {
            let _ = std::fs::remove_file(path);
        }
    }
}
