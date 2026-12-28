//! Linux thread and child retired user instructions. Leave the column blank if unavailable.
use std::fs::File;
use std::io::Read;

#[cfg(target_os = "linux")]
pub fn open() -> Option<File> {
    use std::os::fd::FromRawFd;
    // perf_event_attr VER0, PERF_TYPE_HARDWARE, PERF_COUNT_HW_INSTRUCTIONS.
    #[repr(C)]
    struct Event {
        kind: u32, size: u32, config: u64, period: u64, sample: u64, format: u64,
        flags: u64, wakeup: u64, address: u64,
    }
    let event = Event {
        kind: 0, size: 64, config: 1, period: 0, sample: 0, format: 0,
        flags: (1 << 1) | (1 << 5) | (1 << 6), // inherit, exclude_kernel, exclude_hv
        wakeup: 0, address: 0,
    };
    let fd = unsafe { libc::syscall(libc::SYS_perf_event_open, &event, 0, -1, -1, 0) };
    if fd < 0 {
        eprintln!("No instruction counter: {}", std::io::Error::last_os_error());
        None
    } else {
        Some(unsafe { File::from_raw_fd(fd as i32) })
    }
}

#[cfg(not(target_os = "linux"))]
pub fn open() -> Option<File> { None }

pub fn read(file: &Option<File>) -> Option<u64> {
    let mut bytes = [0; 8];
    file.as_ref()?.read_exact(&mut bytes).unwrap();
    Some(u64::from_ne_bytes(bytes))
}

/// The elapsed clock includes time a busy machine gives to other processes.
#[cfg(target_os = "linux")]
pub fn cpu_ns() -> Option<u64> {
    let mut t = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    let result = unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut t) };
    (result == 0).then(|| t.tv_sec as u64 * 1_000_000_000 + t.tv_nsec as u64)
}

#[cfg(not(target_os = "linux"))]
pub fn cpu_ns() -> Option<u64> { None }
