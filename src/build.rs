//! Makes code a part of a program in Rust, for phones, browsers, and every program that should be
//! complete in itself. It becomes C, which clang or gcc compiles for the program's target.
//!
//! In Cargo.toml, where `rules` can also be loaded live on a computer without the last line:
//!
//! ```toml
//! [build-dependencies]
//! koob = { git = "https://github.com/alaarab/koob", default-features = false, features = ["build"] }
//! [dependencies]
//! koob = { git = "https://github.com/alaarab/koob", default-features = false }
//! ```
//!
//! In build.rs:
//!
//! ```rust
//! fn compile_rules() {
//!     koob::build::folder("rules", "rules").unwrap_or_else(|e| koob::build::stop(&e));
//! }
//! ```
//!
//! In the program:
//!
//! ```rust
//! // Pass the result of `koob::built!("rules")` to load.
//! use koob::{Built, Engine, Script};
//!
//! fn load(code: Built) -> Result<Script, String> {
//!     Script::built(code, Engine::default())
//! }
//! ```
use crate::built::{Writer, FORMAT};
use crate::check::{Global, Program, Ty};
use crate::ir::{self, Locs};
use crate::modules::relative;
use crate::project::{roomy, Project};
use crate::syntax::{Names, Sym};
use crate::{cgen, NAME};
use std::path::{Path, PathBuf};

#[path = "c.rs"]
mod c;

/// The file that a type is from, and those of the types it was made for.
pub(crate) fn home(p: &Program, files: &[String], t: Ty) -> String {
    let (file, g) = match t {
        Ty::Struct(s) => (p.structs[s as usize].0, Global::Struct(s)),
        Ty::Enum(e) => (p.enums[e as usize].0, Global::Enum(e)),
        Ty::List(l) => return home(p, files, p.types.item(l)),
        Ty::Map(m) => return format!("{} {}", home(p, files, p.types.map(m).0), home(p, files, p.types.map(m).1)),
        _ => return String::new(),
    };
    let made = p.made_for(g).unwrap_or_default().into_iter().map(|t| home(p, files, t)).collect::<Vec<_>>().join(" ");
    format!("{} {made}", files.get(file).map_or("", |f| f))
}

/// A save must identify a type without knowing what else was in scope.
/// Qualify type arguments at their own definitions, even when the generic
/// doesn't store an argument in any field. Escape punctuation in paths so
/// they can't supply part of a generic argument or a second qualifier.
pub(crate) fn identity(p: &Program, files: &[String], t: Ty) -> String {
    let (file, symbol, g) = match t {
        Ty::Struct(i) => (p.structs[i as usize].0, p.types.structs[i as usize].name, Global::Struct(i)),
        Ty::Enum(i) => (p.enums[i as usize].0, p.types.enums[i as usize].name, Global::Enum(i)),
        Ty::List(i) => return format!("{}[]", identity(p, files, p.types.item(i))),
        Ty::Map(i) => {
            let (k, v) = p.types.map(i);
            return format!("Record<{}, {}>", identity(p, files, k), identity(p, files, v));
        }
        _ => return p.show(t),
    };
    let mut path = files[file].replace('%', "%25").replace(':', "%3A").replace(',', "%2C")
        .replace('<', "%3C").replace('>', "%3E").replace('[', "%5B").replace(']', "%5D");
    if path.is_empty() { path.push_str("prelude"); }
    let name = p.names.plain(symbol);
    match p.made_for(g) {
        None => format!("{path}::{name}"),
        Some(args) => {
            let args = args.into_iter().map(|t| identity(p, files, t)).collect::<Vec<_>>();
            format!("{path}::{name}<{}>", args.join(", "))
        }
    }
}

/// Compiles a source file, or a folder of them, for `built!(name)`. Only build scripts can call
/// this. An error says what is wrong in the code, and where.
pub fn folder(name: &str, path: impl AsRef<Path>) -> Result<(), String> {
    let path = path.as_ref();
    println!("cargo:rerun-if-changed={}", path.display());
    println!("cargo:rerun-if-env-changed=SKIP_OPTIMIZER");
    let var = |name: &str| std::env::var(name).map_err(|_| format!("only a build script can do this, because it needs {name}"));
    // Two packages in one program can use the same name.
    let package = var("CARGO_PKG_NAME")?;
    let whole = format!("built_{package}_{name}");
    let mut id: String = whole.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
    // `a-b` and `a_b` are two, and so are `a` and `A`, which can be one file. No name has a line break,
    // so `b_c` in the package `a` isn't `c` in `a_b`.
    id = format!("{id}_{}", &blake3::hash(format!("{package}\n{name}").as_bytes()).to_hex()[..12]);
    let out = PathBuf::from(var("OUT_DIR")?);
    let file = out.join(format!("{id}.c"));
    std::fs::write(&file, roomy(|| source(path, &id))?).map_err(|e| format!("{}: {e}", file.display()))?;
    let done = c::compiler().file(&file).try_compile(&id);
    done.map_err(|e| {
        let wasm = var("TARGET").is_ok_and(|t| t.starts_with("wasm32"));
        let hint = if wasm { ". For a browser this needs a clang that knows wasm32, which Apple's doesn't. Set CC_wasm32_unknown_unknown to one, such as that of Homebrew's llvm" } else { "" };
        format!("{NAME} couldn't compile its C for this target: {e}{hint}")
    })?;
    let found = format!(
        "{{\n    #[allow(unsafe_code)]\n    #[link(name = \"{id}\", kind = \"static\")]\n    unsafe extern \"C\" {{\n        static {id}: u8;\n    }}\n    &raw const {id}\n}}\n"
    );
    // The name can be a path.
    let place = out.join(format!("{name}.built.rs"));
    std::fs::create_dir_all(place.parent().unwrap()).and_then(|_| std::fs::write(&place, found)).map_err(|e| format!("{}: {e}", place.display()))
}

/// Ends the build script with an error that Cargo shows as it is.
pub fn stop(error: &str) -> ! {
    error.lines().for_each(|line| println!("cargo::error={line}"));
    std::process::exit(1)
}

/// The C for `built!`, which gets this name in there.
fn source(path: &Path, id: &str) -> Result<String, String> {
    let mut p = Project::open(&path.to_string_lossy(), false);
    p.refresh().map_err(|e| format!("{}: {e}", path.display()))?;
    p.outside().iter().for_each(|f| println!("cargo:rerun-if-changed={}", f.display()));
    // A program that people get shouldn't say where its code was on this computer.
    let above = path.parent().unwrap_or(path);
    let files: Vec<String> = p.file_names().iter().skip(1).map(|f| Path::new(f).strip_prefix(above).map_or_else(|_| relative(&above.join("x"), Path::new(f)), |f| f.to_string_lossy().into_owned()).replace('\\', "/")).collect();
    let mut code = String::new();
    let inside = p.inside();
    p.checked(|program| {
        let all: Vec<usize> = program.runtime_functions().collect();
        let (c, locs) = cgen::generate(program, &all, cgen::Target::Part(ir::wanted(program, program.names).iter().map(|w| w.0).collect()), &inside);
        code = c;
        let about: Vec<String> = describe(program, program.names, &locs, &files, &inside).iter().map(|b| b.to_string()).collect();
        code += &format!("static const uint8_t about[] = {{{}}};\n", about.join(","));
        code += "typedef struct { int64_t format; const uint8_t *about; int64_t len; const Call *calls; const Desc *const *descs; } Built;\n";
        code += &format!("extern const Built {id};\nconst Built {id} = {{{FORMAT}, about, {}, calls, descs}};\n", about.len());
    })?;
    Ok(code)
}

/// What `About::read` reads, in the same order.
fn describe(p: &Program, names: &Names, locs: &Locs, files: &[String], inside: &[String]) -> Vec<u8> {
    let name = |s: Sym| names.plain(s);
    let mut w = Writer::default();
    w.int(p.single as usize);
    w.list(files, |w, f| w.text(f));
    w.list(&locs.0, |w, l| {
        w.int(l.0);
        w.int(l.1 as usize);
    });
    w.list((0..p.types.structs.len()).map(|i| (&p.types.structs[i], Global::Struct(i as u32))), |w, (s, g)| {
        w.text(&p.shown(s.name, g));
        w.list(&s.fields, |w, f| {
            w.text(&name(f.0));
            w.ty(f.1);
            w.int(f.2);
        });
        w.list(&s.slots, |w, &s| w.slot(s));
    });
    w.list((0..p.types.enums.len()).map(|i| (&p.types.enums[i], Global::Enum(i as u32))), |w, (e, g)| {
        w.text(&p.shown(e.name, g));
        w.list(&e.cases, |w, c| {
            w.text(&name(c.name));
            w.list(&c.fields, |w, f| {
                w.ty(f.0);
                w.int(f.1);
            });
        });
        w.list(&e.slots, |w, &s| w.slot(s));
    });
    w.list(0..p.types.list_count(), |w, l| w.ty(p.types.item(l)));
    w.list(0..p.types.map_count(), |w, m| {
        let ((key, value), lists) = (p.types.map(m), p.types.map_lists(m));
        [key, value].into_iter().for_each(|t| w.ty(t));
        lists.into_iter().for_each(|l| w.int(l as usize));
    });
    let entries = p.runtime_functions().enumerate().filter_map(|(k, i)| Some((k, i, p.entry_name(i)?)));
    w.list(entries.collect::<Vec<_>>(), |w, (k, i, entry)| {
        w.int(k);
        w.text(entry);
        w.list(&p.signatures[i].params, |w, q| {
            w.ty(q.1);
            w.int(q.2 as usize);
        });
        w.list(p.signatures[i].all(), |w, t| w.ty(t));
    });
    w.list(ir::wanted(p, names), |w, (_, f)| {
        w.text(&f.name);
        w.int(f.line as usize);
        w.list(&f.params, |w, &s| w.slot(s));
        w.list(&f.ret, |w, &s| w.slot(s));
        f.names.iter().for_each(|all| w.list(all, |w, n| {
            w.text(&n.path);
            w.list(&n.cases, |w, c| w.text(c));
        }));
    });
    // Optional tail so older readers still see the same fields and offsets.
    for e in p.types.enums.iter() {
        for c in e.cases.iter() {
            for &boxed in &c.boxed {
                w.int(boxed as usize);
            }
        }
    }
    for t in (0..p.types.structs.len() as u32).map(Ty::Struct).chain((0..p.types.enums.len() as u32).map(Ty::Enum)) {
        w.text(&home(p, inside, t));
        w.text(&identity(p, inside, t));
    }
    w.0
}

/// Compile one rule for `built_rows!("pick", Unit)`. Include the same Rust
/// struct in the build script and the program. The target compiler checks
/// every offset, including after cross compilation.
pub fn rows<T: crate::Row>(name: &str, file: impl AsRef<Path>) -> Result<(), String> {
    rows_for::<T, 0>(name, file)
}

/// Like `rows`, with a hint about the usual number of indices in each
/// window. Other widths still work and take the general path.
pub fn rows_for<T: crate::Row, const K: usize>(name: &str, file: impl AsRef<Path>) -> Result<(), String> {
    let file = file.as_ref();
    println!("cargo:rerun-if-changed={}", file.display());
    println!("cargo:rerun-if-env-changed=SKIP_OPTIMIZER");
    let out = PathBuf::from(std::env::var_os("OUT_DIR").ok_or("build::rows needs a Cargo build script")?);
    let (mut code, entry, lines) = roomy(|| crate::kernel::compile::<T, _>(file, name, K, |p, kernel| {
        let entry = kernel.funcs[0];
        let (code, locs) = cgen::emit(p, cgen::Target::Part(vec![]), kernel, &[]);
        (code, entry, locs.0.iter().map(|l| l.1).collect::<Vec<_>>())
    }))?;
    let stride = size_of::<T>();
    let fields: Vec<_> = T::FIELDS.iter().map(|f| (f.name, f.offset, f.kind as u8)).collect();
    let package = std::env::var("CARGO_PKG_NAME").map_err(|e| e.to_string())?;
    let hash = blake3::hash(format!("{package}\n{name}\n{stride} {fields:?}\n{code}").as_bytes());
    let id = format!("rows_{}", &hash.to_hex()[..24]);
    code += &format!("\nextern const Call {id};\nconst Call {id} = c{entry};\n");
    let c_file = out.join(format!("{id}.c"));
    std::fs::write(&c_file, code).map_err(|e| e.to_string())?;
    c::compiler().file(c_file).try_compile(&id).map_err(|e| e.to_string())?;
    let ty = T::NAME;
    let file = file.file_name().unwrap_or_default().to_string_lossy();
    let binding = format!(r#"{{
        const _: () = ::core::assert!(BoundRule::matches({ty:?}, {stride}, &{fields:?}), "Rust row layout differs from the rule build");
        #[link(name = "{id}", kind = "static")]
        unsafe extern "C" {{ static {id}: BoundEntry; }}
        unsafe {{ BoundRule::built(&{id}, {file:?}, &{lines:?}) }}
    }}"#);
    std::fs::write(out.join(format!("{name}.rows.rs")), binding).map_err(|e| e.to_string())
}
