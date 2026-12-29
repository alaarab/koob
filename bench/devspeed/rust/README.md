Run from this folder so Cargo sees .cargo/config.toml. The browser target
uses Rust's bundled wasm lld, incremental compilation and no optimization
or debug symbols in development. No third-party crates are required.

- Restart with `cargo run`. The runner opens a standalone HTML page.
- Reload with `python3 page.py`. Open the printed URL. Save src/game.rs to
  replace the module and replay the clicks. The server expires in one hour.
- Check with `cargo check`. For text on Linux x86-64 use
  `printf '1 1\n' | cargo run --target x86_64-unknown-linux-gnu`.

Click the field to play, or the bottom strip to wait. Leave src/ink.rs
as supplied for the later measurements.
