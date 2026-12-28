#[allow(dead_code)]
#[path = "src/model.rs"]
mod model;

fn main() -> Result<(), String> {
    println!("cargo:rerun-if-changed=src/model.rs");
    println!("cargo:rerun-if-changed=rules/damage.koob");
    let mut types = koob::Declarations::default();
    types.add::<model::Source>()?;
    println!("cargo:rerun-if-changed=rules/packed.koob");
    types.add::<model::Candidate>()?;
    let rules = types.source() + include_str!("rules/damage.koob") + include_str!("rules/packed.koob");
    let file = std::path::Path::new(&std::env::var_os("OUT_DIR").unwrap()).join("damage.koob");
    std::fs::write(&file, rules).map_err(|e| e.to_string())?;
    koob::build::folder("rules", file).unwrap_or_else(|e| koob::build::stop(&e));
    koob::build::rows_for::<model::Unit, 12>("pick", "rules/pick.koob")?;
    koob::build::rows::<model::Sample>("read", "rules/read.koob")?;
    koob::build::rows_for::<model::Sample, 3>("tables", "rules/tables.koob")?;
    Ok(())
}
