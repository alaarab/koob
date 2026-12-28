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
    // Look up the driver and the quoted compiler before stripping the working
    // directory. It can be a parent of either executable.
    let file = |path: &str| std::fs::metadata(path).ok().map(|m| format!("{} {:?}", m.len(), m.modified().ok())).unwrap_or_default();
    let real = does.lines().find_map(|l| l.trim_start().strip_prefix('"')?.split('"').next()).map(file)?;
    let driver = if Path::new(program).components().count() == 1 {
        std::env::split_paths(&std::env::var_os("PATH")?).map(|d| d.join(program))
            .find(|p| p.is_file()).and_then(|p| p.to_str().map(file)).unwrap_or_default()
    } else { file(program) };
    for dir in [Some(own.to_path_buf()), std::env::current_dir().ok()].into_iter().flatten() {
        does = does.replace(dir.to_str()?, "");
    }
    // A compiler wrapper can use the deployment target even when the local clang ignores it.
    let target = std::env::var("MACOSX_DEPLOYMENT_TARGET").unwrap_or_default();
    let parts = [env!("BUILD_ID"), program, &driver, &real, &does, &target];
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
            if part.file_name() == "runtime.c" || partial || numbered && matches!(path.extension().and_then(|e| e.to_str()), Some("c" | "o")) {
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
    let owner = mark(&build).unwrap();
    interrupted(&temp);
    assert!(build.join("0.o").exists());
    assert!(build.join("0-39f7a5d6.o.tmp").exists());
    drop(owner);
    interrupted(&temp);
    assert!(!build.exists() && other.exists());
    std::fs::remove_dir_all(temp).unwrap();
}

/// Compiles each piece with `clang FLAGS FILE.c -o FILE.o`, and calls `link` with the results.
pub fn build(program: &str, flags: &[&str], pieces: &[String], link: impl Fn(&[PathBuf]) -> bool) -> bool {
    // A folder that nobody else has, also if a temporary folder is shared by systems that count their processes on their own.
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |t| t.as_nanos());
    let temp = std::env::temp_dir();
    interrupted(&temp);
    let own = temp.join(format!("{NAME}-{}-{now}", std::process::id()));
    if let Err(e) = std::fs::create_dir(&own) {
        println!("{}: {e}", own.display());
        return false;
    }
    let owner = mark(&own).ok();
    let kept = folder().and_then(|dir| Some((dir, tool(program, flags, &own)?)));
    let ok = objects(program, flags, pieces, &own, kept.as_ref()).is_some_and(|files| link(&files));
    let _ = std::fs::remove_dir_all(&own);
    drop(owner);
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
