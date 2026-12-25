fn main() {
    #[cfg(live)]
    {
        if !cfg!(windows) {
            return koob::cli::main();
        }
        // The main thread's stack is small there.
        let run = std::thread::Builder::new().stack_size(64 << 20).spawn(koob::cli::main);
        run.unwrap().join().unwrap();
    }
    #[cfg(not(live))]
    eprintln!("the compiler doesn't run on this system");
}
