fn main() {
    #[cfg(live)]
    {
        if !cfg!(any(windows, debug_assertions)) {
            return koob::cli::main();
        }
        // Windows starts with a small stack. Debug builds also need room
        // for the full expression depth allowed by the parser.
        let run = std::thread::Builder::new().stack_size(64 << 20).spawn(koob::cli::main);
        run.unwrap().join().unwrap();
    }
    #[cfg(not(live))]
    eprintln!("the compiler doesn't run on this system");
}
