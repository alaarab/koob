// A sample at the very end of the stack, and what still works after a jump out of a handler. With the real runtime and sampler.
#if (defined(__linux__) || defined(__APPLE__)) && (defined(__x86_64__) || defined(__aarch64__))
#define JIT
#include "../src/runtime.c"
#include "../src/profile.c"
// Some compilers leave out `assert` when they optimize.
#undef NDEBUG
#include <assert.h>
#ifdef __linux__
#include <sys/syscall.h>
#endif

// What the runtime has from Rust.
void *host_memory(size_t size) { return malloc(size); }
void host_memory_back(void *at, size_t size) { (void)size, free(at); }
int64_t given_call(int64_t f, const int64_t *args, int64_t *result) { return (void)f, (void)args, (void)result, 0; }

static int blocked(void) {
    sigset_t s;
    pthread_sigmask(SIG_BLOCK, NULL, &s);
    return sigismember(&s, SIGALRM) || sigismember(&s, SIGPROF);
}
#ifdef __linux__
// As a function in C that made room for its variables below the stack's end and hasn't used it yet.
static int64_t sample_below(void) {
    long low = (long)thread.low - 2048;
#ifdef __aarch64__
    long process = getpid(), own = syscall(SYS_gettid);
    register long x8 __asm__("x8") = SYS_tgkill;
    register long x0 __asm__("x0") = process;
    register long x1 __asm__("x1") = own;
    register long x2 __asm__("x2") = SIGPROF;
    __asm__ volatile("mov x9, sp\n mov sp, %[low]\n svc #0\n mov sp, x9" : "+r"(x0) : [low] "r"(low), "r"(x8), "r"(x1), "r"(x2) : "x9", "cc", "memory");
#else
    long r;
    __asm__ volatile("mov %%rsp, %%r12\n mov %1, %%rsp\n syscall\n mov %%r12, %%rsp" : "=a"(r)
        : "r"(low), "a"((long)SYS_tgkill), "D"((long)getpid()), "S"((long)syscall(SYS_gettid)), "d"((long)SIGPROF) : "rcx", "r11", "r12", "memory");
#endif
    return 7;
}
#endif
static int64_t deep(int64_t n) {
    volatile char room[512];
    room[0] = 1;
    return n < 0 ? 0 : deep(n + 1) + room[0];
}
static int64_t fail_blocked(void) {
    sigset_t s;
    sigemptyset(&s), sigaddset(&s, SIGALRM), sigaddset(&s, SIGPROF);
    pthread_sigmask(SIG_BLOCK, &s, NULL);
    return deep(0);
}
static int64_t untouched(void) { return 0; }
// As code that is in a call to the runtime when that fails.
static int64_t fail_in_call(void) {
    *rt_call_place() = 1;
    rt_fail(NUMBER, -1);
}
static void fail_in_rounds(int64_t args, int64_t from, int64_t to) { (void)args, (void)from, (void)to, fail_in_call(); }
static int64_t forever(void) { for (volatile int i = 0;; i = 0) {} }

// All frames here are C, so none belongs to generated code.
static int in_code(const void *map, Trace *calls, uintptr_t pc) { return 0; }

static void *all(void *unused) {
    Trace calls;
    // One for instructions, and one for the call.
    static Range none[2];
    static const int64_t fakes[16];
    Report out;
    jit_init(0, NULL, 1);
    assert(!profile_start(none, 1));
    stack_end();
#ifdef __linux__
    assert(jit_run(sample_below, fakes, 0, 1 << 30, &out, NULL, in_code, &calls) == 0 && out.value == 7);
    assert(!blocked());
#endif
    assert(jit_run(fail_blocked, fakes, 0, 1 << 30, &out, NULL, in_code, &calls) == STACK);
    assert(!blocked());
    // A successful run without instrumentation must not even write to the sampler's slot.
    *rt_call_place() = 1;
    assert(!jit_run(untouched, fakes, 0, 1 << 30, &out, NULL, in_code, &calls) && *rt_call_place() == 1);
    // A number that stays would give the time after it a wrong name.
    assert(jit_run(fail_in_call, fakes, 0, 1 << 30, &out, NULL, in_code, &calls) == NUMBER && !*rt_call_place());
    Slot none_given[1] = {{0}};
    assert(try_rounds(fail_in_rounds, none_given, 0, 1, 0) == NUMBER && !*rt_call_place());
    assert(jit_run(forever, fakes, 100, 1 << 30, &out, NULL, in_code, &calls) == TIMEOUT);
    assert(profile_stop() > 0);
    return unused;
}
int main(void) {
    pthread_t t;
    pthread_attr_t attr;
    pthread_attr_init(&attr);
    pthread_attr_setstacksize(&attr, 1 << 20);
    assert(!pthread_create(&t, &attr, all, NULL));
    // The timers signal the process, and the system may choose any thread that lets them through. It has to be the other one.
    sigset_t s;
    sigemptyset(&s), sigaddset(&s, SIGALRM), sigaddset(&s, SIGPROF);
    pthread_sigmask(SIG_BLOCK, &s, NULL);
    assert(!pthread_join(t, NULL));
    puts("a sample at the stack's end does no harm, and time still runs out after a jump. No call stays after a failure");
}
#else
#include <stdio.h>
int main(void) { puts("there is no profile on this system"); }
#endif
