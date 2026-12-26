//! Compiles the pieces of a large executable side by side, and keeps the results, so that the next build only compiles the pieces that an edit changed.
use crate::NAME;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, SystemTime};

/// What is kept: nothing that wasn't used for this long, and the newest of the rest up to this many bytes.
const KEEP: (Duration, u64) = (Duration::from_secs(14 * 24 * 60 * 60), 500 << 20);
/// What changes the result of clang besides its version and its arguments.
const SETTINGS: [&str; 7] = ["CPATH", "C_INCLUDE_PATH", "COMPILER_PATH", "DEVELOPER_DIR", "INCLUDE", "MACOSX_DEPLOYMENT_TARGET", "SDKROOT"];

/// The folder for this in the user's own cache. Without one, nothing is kept.
fn folder() -> Option<PathBuf> {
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

/// The version of clang, where it is, and what else the results depend on.
fn tool(program: &str, flags: &[&str]) -> Option<blake3::Hasher> {
    let out = Command::new(program).arg("--version").stderr(Stdio::null()).output().ok().filter(|o| o.status.success())?;
    let mut h = blake3::Hasher::new();
    let mut add = |part: &[u8]| {
        h.update(&(part.len() as u64).to_le_bytes());
        h.update(part);
    };
    add(&out.stdout);
    flags.iter().for_each(|f| add(f.as_bytes()));
    SETTINGS.iter().for_each(|name| add(std::env::var_os(name).unwrap_or_default().as_encoded_bytes()));
    Some(h)
}

/// Compiles each piece with `clang FLAGS FILE.c -o FILE.o`, and calls `link` with the results.
pub fn build(program: &str, flags: &[&str], pieces: &[String], link: impl Fn(&[PathBuf]) -> bool) -> bool {
    let own = std::env::temp_dir().join(format!("{NAME}-{}", std::process::id()));
    if let Err(e) = std::fs::create_dir_all(&own) {
        println!("{}: {e}", own.display());
        return false;
    }
    let kept = folder().and_then(|dir| Some((dir, tool(program, flags)?)));
    let reused = AtomicBool::new(false);
    let ok = match objects(program, flags, pieces, &own, kept.as_ref(), &reused) {
        // If what was kept doesn't fit, such as a file that the disk damaged, this makes all of it again.
        Some(files) => link(&files) || reused.load(Ordering::Relaxed) && objects(program, flags, pieces, &own, None, &reused).is_some_and(|files| link(&files)),
        None => false,
    };
    let _ = std::fs::remove_dir_all(&own);
    if let Some((dir, _)) = kept {
        clean(&dir);
    }
    ok
}

fn objects(program: &str, flags: &[&str], pieces: &[String], own: &Path, kept: Option<&(PathBuf, blake3::Hasher)>, reused: &AtomicBool) -> Option<Vec<PathBuf>> {
    let next = AtomicUsize::new(0);
    let one = |i: usize| -> Option<PathBuf> {
        let code = &pieces[i];
        let place = kept.map(|(dir, tool)| dir.join(format!("{}.o", tool.clone().update(code.as_bytes()).finalize().to_hex())));
        if let Some(p) = &place {
            if let Ok(f) = std::fs::File::options().append(true).open(p) {
                let _ = f.set_modified(SystemTime::now());
                reused.store(true, Ordering::Relaxed);
                return Some(p.clone());
            }
        }
        let (source, object) = (own.join(format!("{i}.c")), own.join(format!("{i}.o")));
        if let Err(e) = std::fs::write(&source, code) {
            println!("{}: {e}", source.display());
            return None;
        }
        match Command::new(program).args(flags).arg(&source).arg("-o").arg(&object).status() {
            Ok(s) if s.success() => {}
            Ok(_) => return None,
            Err(e) => {
                println!("could not start {program}, which this command needs: {e}");
                return None;
            }
        }
        if let Some(p) = place {
            // Another build can look for it at any time, so it appears all at once. If it can't be kept, only the next build is slower.
            let new = p.with_extension(format!("{}-{i}", std::process::id()));
            if std::fs::copy(&object, &new).is_err() || std::fs::rename(&new, &p).is_err() {
                let _ = std::fs::remove_file(&new);
            }
        }
        Some(object)
    };
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get()).min(pieces.len());
    let mut done: Vec<(usize, Option<PathBuf>)> = std::thread::scope(|s| {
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
        let threads: Vec<_> = (0..cores).map(|_| s.spawn(work)).collect();
        threads.into_iter().flat_map(|t| t.join().unwrap()).collect()
    });
    done.sort_unstable();
    let all: Option<Vec<PathBuf>> = done.into_iter().map(|d| d.1).collect();
    all.filter(|a| a.len() == pieces.len())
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
