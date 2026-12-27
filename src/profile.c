// Only linked into the compiler. The command installs one profile, after compilation.
#define _GNU_SOURCE
#include <stdint.h>
#if (defined(__linux__) || defined(__APPLE__)) && (defined(__x86_64__) || defined(__aarch64__))
#include <pthread.h>
#include <signal.h>
#include <stdatomic.h>
#include <sys/time.h>
#include <sys/ucontext.h>

typedef struct {
    uintptr_t start, end;
    _Atomic(uint64_t) hits;
} Range;
_Static_assert(ATOMIC_LLONG_LOCK_FREE == 2, "profiling needs lock-free counters");

// First the instructions, then the calls to the runtime by their number, from 1. These have no addresses.
static Range *ranges;
static size_t instructions;
static _Atomic(uint64_t) other;

static int hit(uintptr_t pc) {
    size_t lo = 0, hi = instructions;
    while (lo < hi) {
        size_t i = lo + (hi - lo) / 2;
        if (pc < ranges[i].start) hi = i;
        else if (pc >= ranges[i].end) lo = i + 1;
        else {
            atomic_fetch_add_explicit(&ranges[i].hits, 1, memory_order_relaxed);
            return 1;
        }
    }
    return 0;
}

// In the runtime: the number of the call to it that this thread is in, or 0.
int64_t *rt_call_place(void);

static void sample(int sig, siginfo_t *info, void *context) {
    ucontext_t *u = context;
    uintptr_t pc;
#ifdef __APPLE__
#ifdef __aarch64__
    pc = __darwin_arm_thread_state64_get_pc(u->uc_mcontext->__ss);
#else
    pc = u->uc_mcontext->__ss.__rip;
#endif
#elif defined(__aarch64__)
    pc = u->uc_mcontext.pc;
#else
    pc = u->uc_mcontext.gregs[REG_RIP];
#endif
    if (hit(pc)) return;
    // The stack can't tell which call it is: room that C hasn't used yet still has the addresses of earlier ones. Without a number it is
    // in none, but in something that the runtime does by itself, or in code that nobody told us about.
    int64_t call = *rt_call_place();
    atomic_fetch_add_explicit(call ? &ranges[instructions + call - 1].hits : &other, 1, memory_order_relaxed);
}

int profile_start(Range *table, size_t code) {
    ranges = table, instructions = code;
    // The one that Rust made can be too small for a signal that comes while two others are handled. Helpers have one of this size.
    static char stack[64 * 1024];
    stack_t own = {.ss_sp = stack, .ss_size = sizeof stack};
    if (sigaltstack(&own, NULL)) return 1;
    struct sigaction sa = {0};
    sa.sa_sigaction = sample;
    sa.sa_flags = SA_SIGINFO | SA_ONSTACK | SA_RESTART;
    sigemptyset(&sa.sa_mask);
    sigaddset(&sa.sa_mask, SIGALRM);
    // Whoever started this can have blocked it.
    sigset_t s;
    sigemptyset(&s), sigaddset(&s, SIGPROF);
    struct itimerval t = {{0, 1000}, {0, 1000}};
    return sigaction(SIGPROF, &sa, NULL) || pthread_sigmask(SIG_UNBLOCK, &s, NULL) || setitimer(ITIMER_PROF, &t, NULL);
}
uint64_t profile_stop(void) {
    struct itimerval off = {0};
    setitimer(ITIMER_PROF, &off, NULL);
    // Discard any pending signal, including on helper threads.
    signal(SIGPROF, SIG_IGN);
    return atomic_load(&other);
}
#else
int profile_start(const void *table, uintptr_t code) { return 1; }
uint64_t profile_stop(void) { return 0; }
#endif
