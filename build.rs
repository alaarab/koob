// Compiles the runtime, and stamps the binary with a hash of the compiler's own
// source and dependencies, so that changing the compiler invalidates cached results.
#[path = "src/c.rs"]
mod c;

fn main() {
    println!("cargo:rerun-if-changed=src");
    println!("cargo:rerun-if-changed=Cargo.lock");
    println!("cargo:rustc-check-cfg=cfg(live)");
    let var = |name| std::env::var(name).unwrap_or_default();
    // Cargo.toml leaves the same systems out.
    let can = var("CARGO_CFG_TARGET_FAMILY") != "wasm" && !["android", "ios"].contains(&&*var("CARGO_CFG_TARGET_OS"));
    println!("cargo:rustc-check-cfg=cfg(host_jit)");
    let host_jit = can && std::env::var_os("CARGO_FEATURE_BUILD").is_some();
    if host_jit {
        println!("cargo:rustc-cfg=host_jit");
    }
    let live = can && std::env::var_os("CARGO_FEATURE_COMPILER").is_some();
    if live {
        println!("cargo:rustc-cfg=live");
    }
    let mut files: Vec<_> = ["src", "src/script", "src/syntax", "src/map"].iter().flat_map(|d| std::fs::read_dir(d).unwrap()).map(|e| e.unwrap().path()).collect();
    files.push("Cargo.lock".into());
    files.sort();
    let mut h = blake3::Hasher::new();
    for f in files {
        h.update(&std::fs::read(f).unwrap_or_default());
    }
    h.update(var("TARGET").as_bytes());
    println!("cargo:rustc-env=BUILD_ID={}", h.finalize().to_hex());
    let mut runtime = c::compiler();
    if host_jit {
        c::compiler().file("src/profile.c").compile("profile");
        runtime.flag_if_supported("-fno-omit-frame-pointer");
        // Some systems let the C compiler sign return addresses. `callers` in src/trace.h reads them as they are.
        if var("CARGO_CFG_TARGET_ARCH") == "aarch64" {
            runtime.flag_if_supported("-mbranch-protection=none");
        }
    }
    runtime.file("src/runtime.c").define(if host_jit { "JIT" } else { "HOSTED" }, None).compile("runtime");
}
