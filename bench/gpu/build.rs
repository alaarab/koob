fn main() {
    koob::build::folder("rules", "rules.koob").unwrap_or_else(|e| koob::build::stop(&e));
}
