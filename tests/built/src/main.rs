fn main() {
    match built_test::run() {
        Ok(what) => println!("{what}"),
        Err(e) => {
            println!("{e}");
            std::process::exit(1)
        }
    }
}
