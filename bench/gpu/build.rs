#[cfg(feature = "prepare")]
#[path = "src/spirv.rs"]
mod spirv;

fn main() {
    koob::build::folder("rules", "rules.koob").unwrap_or_else(|e| koob::build::stop(&e));
    println!("cargo:rerun-if-changed=thousandths.koob");
    koob::build::folder("fixed", "fixed.koob").unwrap_or_else(|e| koob::build::stop(&e));
    koob::build::folder("contest", "contest.koob").unwrap_or_else(|e| koob::build::stop(&e));
    #[cfg(feature = "prepare")]
    {
        let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
        for (name, source) in [
            ("tables", koob::compute::tables("rules.koob").map(|t| t.source)),
            ("rules", koob::compute::shader("rules.koob")),
            ("contest", koob::compute::tournament("contest.koob")),
        ] {
            let glsl = source.unwrap_or_else(|e| koob::build::stop(&e));
            let bytes = spirv::compile(&glsl).unwrap_or_else(|e| koob::build::stop(&e.to_string()));
            std::fs::write(out.join(format!("{name}.glsl")), glsl).unwrap();
            std::fs::write(out.join(format!("{name}.spv")), bytes).unwrap();
        }
    }
}
