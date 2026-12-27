// Only jit_run uses this table, which stays still until every helper has finished.
// The saved frame pointer and return address are two neighbours on x64 and arm64.
typedef struct { uint32_t count, sites[12]; } Trace;
typedef int (*Record)(const void *, Trace *, uintptr_t);
static const void *lines;
static Record record;
static LOCAL Trace trace;
static LOCAL uintptr_t run_frame, rounds_frame;

// Only generated code has a certain layout everywhere. Above a failure in it, all is generated code up to where it was
// called from here. `sure` stops there. That can be a loop that the runtime runs, so elsewhere it goes on.
static void callers(uintptr_t fp, int sure) {
#if defined(__x86_64__) || defined(__aarch64__)
    uintptr_t end = in_rounds ? rounds_frame : run_frame;
    while (fp && fp < end && end - fp >= 2 * sizeof(uintptr_t) && fp % sizeof(uintptr_t) == 0) {
        uintptr_t *frame = (uintptr_t *)fp;
        uintptr_t next = frame[0];
        int ours = record(lines, &trace, frame[1] - 1);
        if (next <= fp || (sure && !ours)) break;
        fp = next;
    }
#endif
}

static void arithmetic(uintptr_t fp) {
    if (!run_frame && !in_rounds) return;
    record(lines, &trace, thread.trap_address);
#ifdef _WIN32
    callers(fp, 1);
#else
    callers(fp, 0);
#endif
}
