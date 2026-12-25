//! A separate process so this is the very first load.
#![cfg(unix)]

#[test]
fn script_loading_preserves_the_hosts_alarm_handler() {
    extern "C" fn host(_: libc::c_int) {}
    let handler = host as *const () as libc::sighandler_t;
    let before = unsafe { libc::signal(libc::SIGALRM, handler) };
    assert_ne!(before, libc::SIG_ERR);
    let path = std::env::temp_dir().join(format!("alarm-{}.{}", std::process::id(), koob::NAME));
    std::fs::write(&path, "function value(): int { return 1 }").unwrap();
    let script = koob::Script::load(&path);
    let after = unsafe { libc::signal(libc::SIGALRM, before) };
    std::fs::remove_file(path).unwrap();
    assert_eq!(after, handler);
    assert_eq!(script.unwrap().call("value", []).unwrap().int(), 1);
}
