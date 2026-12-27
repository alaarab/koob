use koob::build;

fn main() {
    for (name, folder) in [("rocks", "../../examples/rocks"), ("swarm", "../../examples/swarm"), ("parts", "parts"), ("copies", "copies"), ("names-1", "names/one.koob"), ("names_1", "names/two.koob"), ("homes", "homes"), ("decimals", "../decimals"), ("old", "../save_web/old.koob"), ("new", "../save_web/new.koob")] {
        build::folder(name, folder).unwrap_or_else(|e| build::stop(&e));
    }
}
