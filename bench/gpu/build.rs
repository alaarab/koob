fn main() {
    koob::build::folder("rules", "rules.koob").unwrap_or_else(|e| koob::build::stop(&e));
    koob::build::folder("fixed", "fixed.koob").unwrap_or_else(|e| koob::build::stop(&e));
    koob::build::folder("contest", "contest.koob").unwrap_or_else(|e| koob::build::stop(&e));
}
