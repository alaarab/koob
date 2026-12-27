//! Compiles the pieces of a large executable side by side, and keeps the results, so that the next build only compiles the pieces that an edit changed.
use crate::NAME;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, SystemTime};

/// What is kept: nothing that wasn't used for this long, and the newest of the rest up to this many bytes.
const KEEP: (Duration, u64) = (Duration::from_secs(14 * 24 * 60 * 60), 500 << 20);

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
fn tool(program: &str, flags: &[&str], own: &Path) -> Option<blake3::Hasher> {
    let source = own.join("runtime.c");
    std::fs::write(&source, format!("#define PIECE\n{}", crate::cgen::RUNTIME)).ok()?;
    let ask = |more: &[&str]| {
        let out = Command::new(program).args(flags).args(more).arg(&source).args(["-o", "-"]).stdin(Stdio::null()).output().ok()?;
        out.status.success().then_some(out)
    };
    let (does, headers) = std::thread::scope(|s| {
        let headers = s.spawn(|| ask(&["-E", "-P", "-dD"]));
        (ask(&["-###"]), headers.join().unwrap())
    });
    // Each build has another folder for its files, and where it was started makes no difference.
    let mut does = String::from_utf8(does?.stderr).ok()?.replace("\\\\", "\\");
    for dir in [Some(own.to_path_buf()), std::env::current_dir().ok()].into_iter().flatten() {
        does = does.replace(dir.to_str()?, "");
    }
    // The program that does the work comes first, in quotes. It can change without a new version.
    let file = |path: &str| std::fs::metadata(path).ok().map(|m| format!("{} {:?}", m.len(), m.modified().ok())).unwrap_or_default();
    let real = does.lines().find_map(|l| l.trim_start().strip_prefix('"')?.split('"').next()).map(file)?;
    // A compiler wrapper can use the deployment target even when the local clang ignores it.
    let target = std::env::var("MACOSX_DEPLOYMENT_TARGET").unwrap_or_default();
    let parts = [env!("BUILD_ID"), program, &file(program), &real, &does, &target];
    Some(start(parts.into_iter().map(|p| p.as_bytes()).chain([&headers?.stdout[..]]).chain(flags.iter().map(|f| f.as_bytes()))))
}

/// Compiles each piece with `clang FLAGS FILE.c -o FILE.o`, and calls `link` with the results.
pub fn build(program: &str, flags: &[&str], pieces: &[String], link: impl Fn(&[PathBuf]) -> bool) -> bool {
    // A folder that nobody else has, also if a temporary folder is shared by systems that count their processes on their own.
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |t| t.as_nanos());
    let own = std::env::temp_dir().join(format!("{NAME}-{}-{now}", std::process::id()));
    if let Err(e) = std::fs::create_dir(&own) {
        println!("{}: {e}", own.display());
        return false;
    }
    let kept = folder().and_then(|dir| Some((dir, tool(program, flags, &own)?)));
    let ok = objects(program, flags, pieces, &own, kept.as_ref()).is_some_and(|files| link(&files));
    let _ = std::fs::remove_dir_all(&own);
    if let Some((dir, _)) = kept {
        clean(&dir);
    }
    ok
}

/// What is kept ends with its own hash, so nothing damaged gets into a program.
fn take(kept: &Path) -> Option<Vec<u8>> {
    let mut all = std::fs::read(kept).ok()?;
    let hash = all.split_off(all.len().checked_sub(blake3::OUT_LEN)?);
    if blake3::hash(&all).as_bytes()[..] != hash[..] {
        return None;
    }
    let _ = std::fs::File::options().append(true).open(kept).and_then(|f| f.set_modified(SystemTime::now()));
    Some(all)
}
/// Another build can look for it at any time, so it appears all at once. If it can't be kept, only the next build is slower.
fn keep(kept: &Path, mut object: Vec<u8>, i: usize) {
    let new = kept.with_extension(format!("{}-{i}", std::process::id()));
    object.extend_from_slice(blake3::hash(&object).as_bytes());
    if std::fs::write(&new, object).is_err() || std::fs::rename(&new, kept).is_err() {
        let _ = std::fs::remove_file(&new);
    }
}

fn objects(program: &str, flags: &[&str], pieces: &[String], own: &Path, kept: Option<&(PathBuf, blake3::Hasher)>) -> Option<Vec<PathBuf>> {
    let next = AtomicUsize::new(0);
    let one = |i: usize| -> Option<PathBuf> {
        let code = &pieces[i];
        let place = kept.map(|(dir, start)| dir.join(format!("{}.o", start.clone().update(code.as_bytes()).finalize().to_hex())));
        let (source, object) = (own.join(format!("{i}.c")), own.join(format!("{i}.o")));
        let write = |path: &Path, what: &[u8]| std::fs::write(path, what).map_err(|e| println!("{}: {e}", path.display())).ok();
        if let Some(old) = place.as_deref().and_then(take) {
            write(&object, &old)?;
            return Some(object);
        }
        write(&source, code.as_bytes())?;
        match Command::new(program).args(flags).arg(&source).arg("-o").arg(&object).status() {
            Ok(s) if s.success() => {}
            Ok(_) => return None,
            Err(e) => {
                println!("could not start {program}, which this command needs: {e}");
                return None;
            }
        }
        if let (Some(p), Ok(new)) = (place, std::fs::read(&object)) {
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
    // The version of the language, of clang, a setting and a flag.
    let all = ["0.1.4", "clang 21", "", "-O3"];
    let mut keys = vec![of(&all)];
    for i in 0..all.len() {
        let mut other = all;
        other[i] = "other";
        keys.push(of(&other));
    }
    keys.extend([of(&["0.1.4", "clang 21", "-O3", ""]), of(&["0.1.4", "clang 21-O3", "", ""]), of(&all[..3])]);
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
