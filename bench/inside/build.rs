fn main() {
    koob::build::folder("rules", "rules").unwrap_or_else(|e| koob::build::stop(&e));
}
