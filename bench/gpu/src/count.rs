// One user-space instructions counter on the thread running a batch or chunk.
// Pin it so an unavailable hardware counter fails instead of multiplexing.
#[cfg(target_os = "linux")]
pub fn instructions(run: impl FnOnce()) -> std::io::Result<u64> {
    use std::io::Read;
    use std::os::fd::FromRawFd;
    #[repr(C)]
    #[derive(Default)]
    struct Attr {
        kind: u32,
        size: u32,
        config: u64,
        sample: [u64; 3],
        flags: u64,
        rest: [u64; 2],
    }
    let attr = Attr {
        kind: 0, // PERF_TYPE_HARDWARE
        size: 64,
        config: 1,                             // PERF_COUNT_HW_INSTRUCTIONS
        flags: (1 << 2) | (1 << 5) | (1 << 6), // pinned, exclude kernel and hypervisor
        ..Attr::default()
    };
    // The kernel reads the first 64 bytes of perf_event_attr. On success
    // the file owns the new descriptor until both reads are complete.
    let fd = unsafe { libc::syscall(libc::SYS_perf_event_open, &attr, 0, -1, -1, 0) };
    if fd < 0 {
        return Err(std::io::Error::last_os_error());
    }
    let mut counter = unsafe { std::fs::File::from_raw_fd(fd as i32) };
    let mut read = || {
        let mut bytes = [0; 8];
        counter.read_exact(&mut bytes)?;
        Ok::<_, std::io::Error>(u64::from_ne_bytes(bytes))
    };
    let before = read()?;
    run();
    Ok(read()? - before)
}
