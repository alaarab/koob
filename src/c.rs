// How to compile the runtime, and the code that `build` writes. The compiler's own build script
// includes this file too.
pub fn compiler() -> cc::Build {
    let var = |name| std::env::var(name).unwrap_or_default();
    let mut c = cc::Build::new();
    // Slow code would make a program in Rust slow while it is written, too.
    c.opt_level(if var("PROFILE") == "release" { 3 } else { 2 }).debug(false).warnings(false);
    let own = ["CC", "TARGET_CC", &format!("CC_{}", var("TARGET").replace('-', "_"))].iter().any(|name| std::env::var_os(name).is_some());
    if var("CARGO_CFG_TARGET_ENV") == "msvc" && !own {
        // Microsoft's own compiler doesn't know the C that this is written in.
        c.compiler("clang-cl");
    }
    if var("CARGO_CFG_TARGET_OS") == "ios" {
        // It calls a function that isn't there in the oldest iOS that Rust links for. The code
        // that this compiles watches the end of the stack itself.
        c.flag("-fno-stack-check");
    }
    // A program in Rust that is only for newer processors has C for them too, where `floor` isn't a call.
    let has = var("CARGO_CFG_TARGET_FEATURE");
    if var("CARGO_CFG_TARGET_ARCH") == "x86_64" && ["sse4.2", "ssse3", "popcnt", "cmpxchg16b"].iter().all(|x| has.split(',').any(|y| x == &y)) {
        c.flag_if_supported("-march=x86-64-v2");
    }
    // Never fuse a * b + c into one rounding, which only some processors can do. And a square root
    // is one instruction if it doesn't have to set `errno`.
    for flag in ["-ffp-contract=off", "-fno-math-errno", "-fno-strict-aliasing", "-fbracket-depth=100000"] {
        let msvc = format!("/clang:{flag}");
        c.flag_if_supported(if var("CARGO_CFG_TARGET_ENV") == "msvc" { &msvc } else { flag });
    }
    c
}
