// Attach to the benchmark thread after it has compiled and warmed up.
#include <linux/perf_event.h>
#include <sys/syscall.h>
#include <unistd.h>
#include <time.h>

// Time charged to this process, excluding time descheduled by other jobs.
int cpu_clock(int pid) {
    clockid_t clock;
    if (clock_getcpuclockid(pid, &clock)) return -1;
    return clock;
}

int instructions(int pid) {
    struct perf_event_attr event = {
        .size = sizeof event,
        .type = PERF_TYPE_HARDWARE,
        .config = PERF_COUNT_HW_INSTRUCTIONS,
        .exclude_kernel = 1,
        .exclude_hv = 1,
        .pinned = 1,
    };
    return syscall(SYS_perf_event_open, &event, pid, -1, -1, PERF_FLAG_FD_CLOEXEC);
}
