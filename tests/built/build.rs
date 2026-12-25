use koob::build;

fn main() {
    for (name, folder) in [("rocks", "../../examples/rocks"), ("swarm", "../../examples/swarm"), ("parts", "parts"), ("copies", "copies")] {
        build::folder(name, folder).unwrap_or_else(|e| build::stop(&e));
    }
}
