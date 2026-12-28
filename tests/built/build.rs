use koob::build;

fn main() {
    for (name, folder) in [("rocks", "../../examples/rocks"), ("swarm", "../../examples/swarm"), ("parts", "parts"), ("copies", "copies"), ("names-1", "names/one.koob"), ("names_1", "names/two.koob"), ("homes", "homes"), ("decimals", "../decimals")] {
        build::folder(name, folder).unwrap_or_else(|e| build::stop(&e));
    }
    for name in ["old", "new", "plain", "added", "deep", "moved"] {
        build::folder(name, format!("../save_web/{name}")).unwrap_or_else(|e| build::stop(&e));
    }
}
