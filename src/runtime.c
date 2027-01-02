// What compiled code calls. It is built four ways: into the compiler, for tests and `run`
// (JIT); in front of the C that `build` writes; the same for `web` (WASM); and into a program
// in Rust, without the compiler, for code that was built into that program (HOSTED).
//
// Every value is a slot of 64 bits. A Text or a list is a pointer to an Obj, which counts
// the slots that hold it. One with a count of 1 can be changed in place, and any other is
// copied first, so to a program every value is its own.
#ifdef JIT
#define HOSTED
#endif
#ifdef __wasm__
typedef long long int64_t;
typedef unsigned long long uint64_t;
typedef unsigned int uint32_t;
typedef unsigned short uint16_t;
typedef unsigned char uint8_t;
typedef unsigned long size_t;
typedef unsigned long uintptr_t;
#define NULL ((void *)0)
#define INT64_C(x) x##LL
#define INT64_MIN (-9223372036854775807LL - 1)
#elif defined(PART)
// This is only the top of a file that uses the runtime of the program around it.
#include <stddef.h>
#include <stdint.h>
#elif defined(_WIN32)
#define WIN32_LEAN_AND_MEAN
#define NOMINMAX
#define _CRT_SECURE_NO_WARNINGS
#include <windows.h>
#include <shellapi.h>
#if defined(_MSC_VER) && !defined(JIT) && !defined(HOSTED)
#pragma comment(lib, "shell32")
#endif
#include <errno.h>
#include <fcntl.h>
#include <io.h>
#include <malloc.h>
#include <math.h>
#include <setjmp.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#else
#ifndef _GNU_SOURCE
#define _GNU_SOURCE
#endif
#include <dirent.h>
#include <errno.h>
#include <fcntl.h>
#include <math.h>
#include <pthread.h>
#ifdef __linux__
#include <sched.h>
#endif
#include <setjmp.h>
#include <signal.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/resource.h>
#include <sys/stat.h>
#include <sys/time.h>
#include <time.h>
#include <unistd.h>
#endif

#if defined(HOSTED) || defined(LIVE)
#define RT
#else
#define RT static inline __attribute__((unused))
#endif
#define COLD __attribute__((cold, noinline))
// The saved WebAssembly object provides the slow paths and the list hash.
// Both pieces use the same heap. The small helpers stay inline in each.
#if defined(__wasm__) && defined(PIECE)
#define SAVED
#else
#define SAVED RT
#endif
// A large executable is compiled in pieces, and each has a copy of this file. What changes while a program runs is there only once: STATE
// says so, and START what it is at first. Anything `static` that isn't STATE has to work if each piece has its own.
#if defined(PIECE)
#define STATE extern
#define START(...)
#elif defined(PIECES)
#define STATE
#define START(...) = __VA_ARGS__
#else
#define STATE static
#define START(...) = __VA_ARGS__
#endif
#if defined(PIECE) || defined(PIECES)
#pragma GCC visibility push(hidden)
#endif
#ifdef __wasm__
#define LOCAL
#else
#define LOCAL _Thread_local
#endif

typedef struct Desc Desc;
typedef struct { int64_t kind, at; union { const Desc *inner; int64_t pad; }; } SlotKind;
// What a list holds: how many slots an item has, how many of them refer to an Obj, how many
// bytes it takes, and for each slot its kind, and how far into the item it is.
// Kinds: 0 Int, 1 Float, 2 Text, 3 list, 4 an Int in a byte, 5 a Float in 32 bits.
// `floats` says whether a decimal, and so a NaN, can be anywhere in it, also in lists inside.
struct Desc { int64_t slots, refs, size; const SlotKind *kinds; int64_t floats; };
#define IS_REF(kind) ((kind) >> 1 == 1)
#define IS_FLOAT(kind) ((kind) == 1 || (kind) == 5)
typedef struct Obj { int64_t count, len, cap; union { const Desc *desc; int64_t pad; }; } Obj;

#define OBJ(x) ((Obj *)(uintptr_t)(x))
#define VAL(x) ((int64_t)(uintptr_t)(x))
#define BYTES(o) ((char *)((o) + 1))
#define SLOTS(o) ((int64_t *)((o) + 1))
#define ITEM(o, d, i) (BYTES(o) + (i) * (d)->size)
// The item that a slot is in, as a pointer to its reference.
#define REF(item, k) (*(int64_t *)((item) + (k).at))
// A literal's count starts here, and always stays below 0.
#define FOREVER (-((int64_t)1 << 62))

enum { EXPECT = 1, ARITHMETIC, INDEX, STACK, TIMEOUT, MEMORY, NUMBER, IO, KEY, GIVEN, BAD_FLOAT, NOT_TEXT, INPUT_ERROR, BAD_CASE };

// Threads share literals, and code inside a program in Rust can run on several. So it leaves
// their counts alone.
#if defined(HOSTED) || defined(PART) || defined(TABLES) || defined(OWN_HEAPS)
#define COUNTS(o) ((o)->count >= 0)
#else
#define COUNTS(o) 1
#endif
static inline void keep(Obj *o) { if (COUNTS(o)) o->count++; }
// Whether that was the last reference.
static inline int let_go(Obj *o) { return COUNTS(o) && --o->count == 0; }
// The same two for many in a row. Some of them are empty lists, which are literals, and no processor can guess which. So this doesn't
// branch: what would go into the count of a literal goes to `nowhere`.
static inline void keep_one_of_many(Obj *o) {
    int64_t nowhere, n = o->count + 1, *to = COUNTS(o) ? &o->count : &nowhere;
    *to = n;
}
static inline int let_go_one_of_many(Obj *o) {
    int64_t nowhere, n = o->count - 1, *to = COUNTS(o) ? &o->count : &nowhere;
    *to = n;
    return n == 0;
}

// What compiled code inside a program in Rust uses of its heap.
typedef struct {
    // Steps left for calls, loop rounds and work inside the runtime.
    int64_t steps;
    // A function that calls others stops when its stack is below this.
    uintptr_t stack_end;
    // The functions in Rust that the code calls, by number, if it was built into the program.
    const int64_t *given;
    // The number of the call that runs. A text that it made has this at its end, see `rt_concat`.
    int64_t call;
    // Where the code called the last function that can take steps, or -1.
    int64_t place;
} Run;
// A function that takes its arguments from an array, and leaves its result in another.
typedef void (*Call)(const int64_t *args, int64_t *result, Run *run);

static Obj rt_empty = {FOREVER, 0, 0, {NULL}};
RT int64_t rt_empty_list(void) { return VAL(&rt_empty); }

#if defined(__wasm__) && !defined(HOSTED) && !defined(PART) && !defined(PIECE)
// WebAssembly has no instruction that multiplies to 128 bits, so clang calls this.
__attribute__((used)) __int128 __multi3(__int128 x, __int128 y) {
    uint64_t a = x, b = y, a0 = a & 0xffffffff, a1 = a >> 32, b0 = b & 0xffffffff, b1 = b >> 32;
    uint64_t low = a0 * b0, mid = a1 * b0 + (low >> 32), mid2 = a0 * b1 + (mid & 0xffffffff);
    uint64_t high = a1 * b1 + (mid >> 32) + (mid2 >> 32);
    high += a * (uint64_t)(y >> 64) + (uint64_t)(x >> 64) * b;
    return (__int128)((unsigned __int128)high << 64 | (mid2 << 32 | (low & 0xffffffff)));
}
#endif
// Whether a * b is too big for an Int.
RT int mul_overflow(int64_t a, int64_t b, int64_t *out) {
#ifdef __wasm__
    if (a == (int)a && b == (int)b) return *out = a * b, 0;
#endif
    return __builtin_mul_overflow(a, b, out);
}

// ---- Failing ----

typedef struct Heap {
    // This comes first, since compiled code only knows this part.
    Run run;
    struct Free *free_lists[64];
    char *region, *region_next, *region_end;
    int64_t live;
    // How large the next region will be, and those that are full.
    size_t next_region, remaining;
    struct Full *full;
} Heap;
#if !defined(HOSTED) || defined(JIT)
// The heap of a program. `jit_run` has it to itself, and starts over each time.
STATE Heap first;
#endif
#if !defined(__wasm__) && (defined(JIT) || defined(OWN_HEAPS) && !defined(HOSTED))
// Rounds of a loop that make lists, but get only numbers from outside and only give back sums, run on several cores too. Each thread
// has a heap of its own for them, where nothing is left after a round. If one fails, the heap starts over, and so does the loop.
#define OWN
STATE LOCAL Heap own;
#define OF_PROGRAM(h) ((h) == &first || (h) == &own)
#else
#define OF_PROGRAM(h) ((h) == &first)
#endif
STATE LOCAL int64_t fail_a, fail_b;

#if defined(__wasm__) && !defined(HOSTED)
__attribute__((import_module("env"), import_name("fail"))) _Noreturn void host_fail(int code, int loc, double a, double b);
RT COLD _Noreturn void rt_fail(int64_t code, int64_t loc) { host_fail(code, loc, fail_a, fail_b); }
#else
static char *put_text(char *to, const char *s) {
    while (*s) *to++ = *s++;
    *to = 0;
    return to;
}
static char *put_int(char *to, int64_t n) {
    char b[24], *c = b + sizeof b - 1;
    uint64_t u = n < 0 ? 0 - (uint64_t)n : (uint64_t)n;
    *c = 0;
    do *--c = '0' + u % 10; while (u /= 10);
    if (n < 0) *--c = '-';
    return put_text(to, c);
}
// What isn't text, and where. There is room for the longest path, and a shorter one if it isn't text itself.
STATE LOCAL char not_text[4400];
// How many bytes a program may use, or 0 before it is known, and whether it asked for more. A test has a limit of its own.
STATE size_t region_limit START(0);
STATE int over_limit START(0), limit_of_test START(0);
#define MOST_MEMORY ((size_t)1 << 36)
static char *put_gigabytes(char *to, size_t bytes) {
    uint64_t units = ((uint64_t)bytes * 1000 + (1 << 29)) >> 30;
    to = put_int(to, units / 1000);
    int part = units % 1000;
    if (part) *to++ = '.';
    for (int by = 100; part; by /= 10) {
        *to++ = '0' + part / by;
        part %= by;
    }
    *to = 0;
    return to;
}
static const char *rt_reason(int64_t code) {
    static LOCAL char b[128];
    switch (code) {
    case EXPECT: return "this expectation is false";
    case ARITHMETIC: return "integer overflow, or division by zero";
    case INDEX:
        put_int(put_text(put_int(put_text(b, "there is no item "), fail_a), " in a list or string of "), fail_b);
        return b;
    case STACK: return "ran out of stack, which often means that a function calls itself forever";
    case TIMEOUT: return "took too long";
    case MEMORY: {
        char *to = put_text(b, "ran out of memory");
        if (!over_limit) return b;
        to = put_text(put_gigabytes(put_text(to, limit_of_test ? ". A test may use " : ". A program may use "), region_limit), " GB");
        if (limit_of_test || region_limit >= MOST_MEMORY) return b;
        size_t more = region_limit < MOST_MEMORY / 2 ? 2 * region_limit : MOST_MEMORY;
        to = put_text(put_gigabytes(put_text(to, " here. MAX_MEMORY="), more), " allows ");
        put_text(put_gigabytes(to, more), " GB");
        return b;
    }
    case NUMBER: return "this string isn't a whole number";
    case BAD_FLOAT: return "this string isn't a number";
    case IO: return "a file can't be read or written";
    case INPUT_ERROR: return "can't read standard input";
    case KEY: return "there is no such key in the map";
    case NOT_TEXT: return not_text;
    case BAD_CASE: return "a Rust function returned an enum case that does not exist";
    case GIVEN: return "a function of the program around this one failed";
    }
    return "unknown failure";
}
STATE LOCAL int64_t fail_loc;
#endif

#ifndef __wasm__
#if defined(_WIN32) && defined(__x86_64__)
// The system's own way looks for a description of each function that it leaves, and compiled
// code has none. This keeps what a function has to keep for its caller, and nothing else.
typedef struct { _Alignas(16) char kept[240]; } Jump[1];
__attribute__((returns_twice)) int rt_jump_here(void *at);
_Noreturn void rt_jump(void *at, int code);
#ifndef PIECE
__asm__(
    ".att_syntax\n.text\n.globl rt_jump_here\n.p2align 4\nrt_jump_here:\n"
    "movq (%rsp), %rax\nmovq %rax, (%rcx)\nleaq 8(%rsp), %rax\nmovq %rax, 8(%rcx)\n"
    "movq %rbx, 16(%rcx)\nmovq %rbp, 24(%rcx)\nmovq %rsi, 32(%rcx)\nmovq %rdi, 40(%rcx)\n"
    "movq %r12, 48(%rcx)\nmovq %r13, 56(%rcx)\nmovq %r14, 64(%rcx)\nmovq %r15, 72(%rcx)\n"
    "movaps %xmm6, 80(%rcx)\nmovaps %xmm7, 96(%rcx)\nmovaps %xmm8, 112(%rcx)\nmovaps %xmm9, 128(%rcx)\n"
    "movaps %xmm10, 144(%rcx)\nmovaps %xmm11, 160(%rcx)\nmovaps %xmm12, 176(%rcx)\nmovaps %xmm13, 192(%rcx)\n"
    "movaps %xmm14, 208(%rcx)\nmovaps %xmm15, 224(%rcx)\nxorl %eax, %eax\nretq\n"
    ".globl rt_jump\n.p2align 4\nrt_jump:\n"
    "movq 16(%rcx), %rbx\nmovq 24(%rcx), %rbp\nmovq 32(%rcx), %rsi\nmovq 40(%rcx), %rdi\n"
    "movq 48(%rcx), %r12\nmovq 56(%rcx), %r13\nmovq 64(%rcx), %r14\nmovq 72(%rcx), %r15\n"
    "movaps 80(%rcx), %xmm6\nmovaps 96(%rcx), %xmm7\nmovaps 112(%rcx), %xmm8\nmovaps 128(%rcx), %xmm9\n"
    "movaps 144(%rcx), %xmm10\nmovaps 160(%rcx), %xmm11\nmovaps 176(%rcx), %xmm12\nmovaps 192(%rcx), %xmm13\n"
    "movaps 208(%rcx), %xmm14\nmovaps 224(%rcx), %xmm15\nmovl %edx, %eax\nmovq 8(%rcx), %rsp\njmpq *(%rcx)\n");
#endif
#define JUMP_HERE(at) rt_jump_here(at)
#define JUMP(at, code) rt_jump(at, (int)(code))
#elif defined(_WIN32)
typedef jmp_buf Jump;
#define JUMP_HERE(at) setjmp(at)
#define JUMP(at, code) longjmp(at, (int)(code))
#else
typedef sigjmp_buf Jump;
#define JUMP_HERE(at) sigsetjmp(at, 0)
#define JUMP(at, code) siglongjmp(at, (int)(code))
#endif
#if defined(JIT) && !defined(_WIN32)
// Some functions of the system hold a lock, such as the one of `malloc`. A test that ends inside of one, because its time or its stack
// ran out, would leave it locked, and the next test waits for it forever. So the code around them says when it is away. Time that runs
// out meanwhile only counts, and ends the test on the way back.
static LOCAL volatile int away, late;
#endif
// While several cores share a loop, a failure only ends the rounds that a core is doing.
STATE LOCAL volatile int in_rounds START(0);
STATE LOCAL Jump rounds_env;
#endif

#ifdef HOSTED
// What each thread has of its own. It is one struct, because finding it takes a call on some systems.
static LOCAL struct {
    // Each script in a program in Rust has a heap and a lock for it. Whoever holds the lock sets this.
    Heap *heap;
    // Whether there was no memory for something that Rust asked for. See `jit_short`.
    int short_of_memory;
#ifndef __wasm__
    // Where a failure goes. A call can lead to another one, through a function in Rust.
    Jump *env;
    uintptr_t trap_address;
    // Whether code runs here, so that a crash elsewhere in the process isn't taken for ours.
    volatile int active;
    // Where its stack is.
    uintptr_t low, high;
#endif
#ifdef JIT
    // Only for a profile: the number of the call to the runtime that runs here, or 0. Compiled code sets it before each one and takes it back
    // after it. If a runtime function called compiled code, the rest of its time would have no name. Only `rt_cores` does, which has none.
    volatile int64_t call;
#endif
} thread
#ifdef JIT
    = {&first}
#endif
;
#define HEAP (thread.heap)
#ifdef JIT
#include "trace.h"
#endif
#elif defined(OWN)
STATE LOCAL Heap *heap_now START(&first);
#define HEAP heap_now
#else
#define HEAP (&first)
#endif
#ifdef HOSTED
#ifdef __wasm__
// These two are in Rust. `host_guard` calls a function, and returns whether `host_throw` or a
// mistake that the browser found ended it.
_Noreturn void host_throw(void);
int host_guard(Call f, const int64_t *args, int64_t *result, Run *run);
static int64_t fail_code;
COLD _Noreturn void rt_fail(int64_t code, int64_t loc) {
    fail_code = code, fail_loc = loc;
    host_throw();
}
#else
COLD _Noreturn void rt_fail(int64_t code, int64_t loc) {
    fail_loc = loc;
#ifdef JIT
#ifdef _WIN32
    // Compiled C has no chain of frames there, and no calls are better than wrong ones.
    trace.count = 0;
#else
    callers((uintptr_t)__builtin_frame_address(0), 0);
#endif
#endif
#if defined(JIT) && !defined(_WIN32)
    away = late = 0;
#endif
    if (in_rounds) JUMP(rounds_env, code);
    if (!thread.active) fprintf(stderr, "%s\n", rt_reason(code)), abort();
    JUMP(*thread.env, code);
}
#endif
#elif !defined(__wasm__)
STATE const char *const *rt_files;
// The number of a place, its file and its line.
STATE const int64_t (*rt_locs)[3];
static COLD _Noreturn void rt_fail(int64_t code, int64_t loc) {
    fail_loc = loc;
    if (in_rounds) JUMP(rounds_env, code);
    fflush(stdout);
    const int64_t (*at)[3] = rt_locs;
    while (loc >= 0 && (*at)[0] != loc) at++;
    if (loc >= 0) fprintf(stderr, "%s:%lld: ", rt_files[(*at)[1]], (long long)(*at)[2]);
    fprintf(stderr, "%s\n", rt_reason(code));
    exit(1);
}
#endif

#ifndef HOSTED
// `expect` outside of tests stops the program.
RT COLD void rt_expect(int64_t loc) { rt_fail(EXPECT, loc); }
RT COLD void rt_expect_values(int64_t loc, int64_t a, int64_t b);
#endif

#if defined(JIT) && !defined(_WIN32)
// The room they need has to be there before.
static __attribute__((noinline)) void use_stack(void) {
    volatile char room[32 * 1024];
    for (int i = sizeof room - 1; i >= 0; i -= 4096) room[i] = 0;
}
static void go_away(void) {
    use_stack();
    away++;
}
static void come_back(void) {
    if (--away || !late) return;
    late = 0;
    rt_fail(TIMEOUT, -1);
}
#else
#define go_away() ((void)0)
#define come_back() ((void)0)
#endif

RT COLD void rt_fail_index(int64_t i, int64_t len, int64_t loc) {
    fail_a = i, fail_b = len;
    rt_fail(INDEX, loc);
}

// ---- Memory ----
//
// Blocks come in sizes of a power of two. A freed one goes on its size's list, and new
// ones are cut from one big region. Resetting the region frees everything at once, which
// is how a test that failed halfway is cleaned up.

// With CHECK_MEMORY and the address sanitizer, a block can't be used after it was given back. It
// isn't used for something else either, so that a mistake can't find new values there.
#ifdef CHECK_MEMORY
#include <sanitizer/asan_interface.h>
#define FORBID(at, size) __asan_poison_memory_region(at, size)
#define ALLOW(at, size) __asan_unpoison_memory_region(at, size)
#define UNCHECKED __attribute__((no_sanitize("address"), noinline))
#else
#define FORBID(at, size) ((void)0)
#define ALLOW(at, size) ((void)0)
#define UNCHECKED
#endif

// `size` is where an Obj has its length. It is below 0, and says what the block's size is.
typedef struct Free { struct Free *next; _Alignas(8) int64_t size; } Free;
#ifdef HOSTED
_Static_assert(__builtin_offsetof(Free, size) == __builtin_offsetof(Obj, len), "a free block looks like one in use");
#define MARK_FREE(f, k) ((f)->size = -(k))
#else
#define MARK_FREE(f, k) ((void)0)
#endif
#ifdef HOSTED
COLD void rt_out_of_steps(int64_t loc) { rt_fail(TIMEOUT, loc); }
COLD void rt_out_of_stack(int64_t loc) { rt_fail(STACK, loc); }
#endif

#ifdef HOSTED
// Memory from Rust, which starts at a multiple of 64, or NULL.
void *host_memory(size_t size);
void host_memory_back(void *at, size_t size);
// The heap of a script consists of several regions, each with a note at its start.
typedef struct Full Full;
struct Full { Full *next; char *end; size_t size; };
enum { NOTE = 64 };
static COLD int try_region(Heap *h, size_t need) {
    if (need > (size_t)-1 - NOTE) return 0;
    need += NOTE;
    size_t size = h->next_region > need ? h->next_region : need;
    if (h->remaining && size >= h->remaining) rt_fail(MEMORY, -1);
    char *at = host_memory(size);
    if (!at && size > need) size = need, at = host_memory(size);
    if (!at) return 0;
    if (h->remaining) h->remaining -= size;
    if (h->next_region < (size_t)1 << 24) h->next_region *= 2;
    // What is left of the old one becomes free blocks.
    for (int k = 40; k >= 6; k--)
        while (((uint64_t)(h->region_end - h->region_next) >> k)) {
            ((Free *)h->region_next)->next = h->free_lists[k];
            MARK_FREE((Free *)h->region_next, k);
            h->free_lists[k] = (Free *)h->region_next;
            h->region_next += (size_t)((uint64_t)1 << k);
        }
    if (h->region) {
        Full *old = (Full *)h->region;
        old->next = h->full, old->end = h->region_next;
        h->full = old;
    }
    h->region = at;
    ((Full *)at)->size = size;
    h->region_next = at + NOTE;
    h->region_end = at + size;
    return 1;
}
static COLD void add_region(Heap *h, size_t need) {
    if (!try_region(h, need)) rt_fail(MEMORY, -1);
}
#endif
#if defined(HOSTED) && !defined(JIT)
#ifdef __wasm__
void *memcpy(void *d, const void *s, size_t n);
void *memmove(void *d, const void *s, size_t n);
void *memset(void *d, int c, size_t n);
int memcmp(const void *a, const void *b, size_t n);
#endif
static COLD void region_grow(size_t need) { add_region(HEAP, need); }
#elif defined(__wasm__)
extern char __heap_base;
#ifdef PIECE
void *memcpy(void *, const void *, size_t);
void *memmove(void *, const void *, size_t);
void *memset(void *, int, size_t);
#else
void *memcpy(void *d, const void *s, size_t n) { return __builtin_memcpy(d, s, n); }
void *memmove(void *d, const void *s, size_t n) { return __builtin_memmove(d, s, n); }
void *memset(void *d, int c, size_t n) { return __builtin_memset(d, c, n); }
#endif
static int memcmp(const void *a, const void *b, size_t n) {
    const uint8_t *x = a, *y = b;
    for (size_t i = 0; i < n; i++) if (x[i] != y[i]) return x[i] < y[i] ? -1 : 1;
    return 0;
}
#ifdef PIECES
COLD void region_grow(size_t need);
#else
SAVED COLD void region_grow(size_t need) {
    if (!first.region) first.region = first.region_next = (char *)(((uintptr_t)&__heap_base + 63) & ~(uintptr_t)63);
    uint64_t have = (uint64_t)__builtin_wasm_memory_size(0) << 16;
    uint64_t want = (uint64_t)(uintptr_t)first.region_next + need;
    if (want > (size_t)-1) rt_fail(MEMORY, -1);
    if (want > have) {
        size_t more = (want - have + 65535) >> 16, extra = have >> 17;
        if (__builtin_wasm_memory_grow(0, more + extra) == (size_t)-1 && __builtin_wasm_memory_grow(0, more) == (size_t)-1)
            rt_fail(MEMORY, -1);
    }
    have = (uint64_t)__builtin_wasm_memory_size(0) << 16;
    first.region_end = (char *)(uintptr_t)(have > (size_t)-1 ? (size_t)-1 : have);
}
#endif
#else
#ifdef __linux__
// The smallest limit on the way from the program's group to the root applies, even if
// the group itself says "max". A container often sees its group as the root.
static COLD uint64_t group_memory(const char *groups, const char *root, uint64_t total) {
    FILE *f = fopen(groups, "r");
    if (!f) return total;
    char line[4096], file[4096];
    while (fgets(line, sizeof line, f)) {
        char *controllers = strchr(line, ':');
        if (!controllers) continue;
        char *path = strchr(++controllers, ':');
        if (!path || path[1] != '/') continue;
        *path++ = 0;
        int v2 = !*controllers;
        if (!v2) {
            char *save, *name = strtok_r(controllers, ",", &save);
            while (name && strcmp(name, "memory")) name = strtok_r(NULL, ",", &save);
            if (!name) continue;
        }
        path[strcspn(path, "\n")] = 0;
        if (strstr(path, "/../") || !strcmp(strrchr(path, '/'), "/..") || !strcmp(path, "/")) path[0] = 0;
        const char *mount = v2 ? "" : "/memory";
        const char *leaf = v2 ? "memory.max" : "memory.limit_in_bytes";
        for (;;) {
            int n = snprintf(file, sizeof file, "%s%s%s/%s", root, mount, path, leaf);
            FILE *limit = n > 0 && (size_t)n < sizeof file ? fopen(file, "r") : NULL;
            if (limit) {
                unsigned long long bytes;
                if (fscanf(limit, "%llu", &bytes) == 1 && bytes && bytes < total) total = bytes;
                fclose(limit);
            }
            char *last = strrchr(path, '/');
            if (!last) break;
            *last = 0;
        }
    }
    fclose(f);
    return total;
}
#endif
// Half of what the computer has, or as many GB as MAX_MEMORY says. A program that never stops asking for more has to fail before the
// computer has none left for the others.
static COLD size_t most_memory(void) {
    // Only a number counts, as 512MB would be 512 GB otherwise.
    const char *own = getenv("MAX_MEMORY");
    char *end = NULL;
    double bytes = own ? strtod(own, &end) * (1 << 30) : 0;
    if (bytes > 0 && !*end) {
        if (bytes < 0.1 * (1 << 30)) bytes = 0.1 * (1 << 30);
    } else {
#ifdef _WIN32
        MEMORYSTATUSEX all = {.dwLength = sizeof all};
        bytes = GlobalMemoryStatusEx(&all) ? (double)all.ullTotalPhys / 2 : 0;
#else
        long pages = sysconf(_SC_PHYS_PAGES), size = sysconf(_SC_PAGESIZE);
        uint64_t total = pages > 0 && size > 0 ? (uint64_t)pages * size : 2 * MOST_MEMORY;
#ifdef __linux__
        total = group_memory("/proc/self/cgroup", "/sys/fs/cgroup", total);
#endif
        bytes = (double)total / 2;
#endif
    }
    // It has to end where a page does.
    return bytes > 0 && bytes < MOST_MEMORY ? (size_t)bytes & ~(size_t)0xffff : MOST_MEMORY;
}
static COLD _Noreturn void too_much(void) {
    over_limit = 1;
    rt_fail(MEMORY, -1);
}
#if defined(_WIN32) || defined(__linux__)
STATE char *region_ready;
#endif
#ifdef OWN
// How many addresses each thread's own heap has. All of them together have as many as the program may use. Rounds that need more run on
// one core. `configure_helpers` finds this out once, because the heaps are there from then on.
STATE size_t own_room;
static COLD void share_room(int threads) {
    if (!region_limit) region_limit = most_memory();
    size_t each = region_limit / threads & ~(size_t)0xffff;
    own_room = each < (size_t)1 << 32 ? each : (size_t)1 << 32;
}
static COLD void own_grow(size_t need) {
    size_t room = own_room;
    if (!own.region) {
#ifdef _WIN32
        char *at = VirtualAlloc(NULL, room, MEM_RESERVE, PAGE_READWRITE);
        if (!at) rt_fail(MEMORY, -1);
#else
        char *at = mmap(NULL, room, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS | MAP_NORESERVE, -1, 0);
        if (at == MAP_FAILED) rt_fail(MEMORY, -1);
#ifdef __linux__
        madvise(at, room, MADV_DONTDUMP);
#endif
#endif
        own.region = own.region_next = own.region_end = at;
    }
    size_t used = own.region_next - own.region;
    if (need > room - used) rt_fail(MEMORY, -1);
#ifdef _WIN32
    size_t have = own.region_end - own.region, want = used + need;
    want += want / 2 + (1 << 20);
    want = want < room ? (want + 0xffff) & ~(size_t)0xffff : room;
    if (!VirtualAlloc(own.region_end, want - have, MEM_COMMIT, PAGE_READWRITE)) rt_fail(MEMORY, -1);
    own.region_end = own.region + want;
#else
    own.region_end = own.region + room;
#endif
}
// Starts over. Nothing in the heap is needed any more.
static void own_empty(void) {
    memset(own.free_lists, 0, sizeof own.free_lists);
    own.region_next = own.region;
    own.live = 0;
}
// After a loop, or rounds that failed. What took much memory gives it back, and much is less if the program may not use a lot.
static void own_done(void) {
    size_t used = own.region_next - own.region, keep = own_room / 8 < (size_t)64 << 20 ? own_room / 8 : (size_t)64 << 20;
    if (used <= keep) return;
    own_empty();
#ifdef _WIN32
    if (VirtualFree(own.region, own.region_end - own.region, MEM_DECOMMIT)) own.region_end = own.region;
#elif defined(__linux__)
    madvise(own.region, used, MADV_DONTNEED);
#else
    // macOS keeps the memory after `madvise`. `own_grow` gets new addresses for the next loop.
    if (munmap(own.region, own_room) == 0) own.region = own.region_next = own.region_end = NULL;
#endif
}
#endif
static COLD void region_grow(size_t need) {
#ifdef OWN
    if (HEAP == &own) {
        own_grow(need);
        return;
    }
#endif
#ifdef JIT
    if (HEAP != &first) return add_region(HEAP, need);
#endif
    if (!region_limit) region_limit = most_memory();
    if (!first.region) {
#ifdef _WIN32
        first.region = VirtualAlloc(NULL, MOST_MEMORY, MEM_RESERVE, PAGE_READWRITE);
        if (!first.region) rt_fail(MEMORY, -1);
#else
        // Only the live runner reuses this region for programs with different limits.
#ifdef JIT
        size_t reserve = MOST_MEMORY;
#else
        size_t reserve = region_limit;
#endif
        first.region = mmap(NULL, reserve, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS | MAP_NORESERVE, -1, 0);
        if (first.region == MAP_FAILED) { first.region = NULL; rt_fail(MEMORY, -1); }
#ifdef __linux__
        // Leave unused addresses out of a crash dump. Include each piece as the heap grows.
        madvise(first.region, reserve, MADV_DONTDUMP);
#endif
#endif
        first.region_next = first.region_end = first.region;
#if defined(_WIN32) || defined(__linux__)
        region_ready = first.region;
#endif
    }
    if (need > (size_t)(first.region + region_limit - first.region_next)) too_much();
#if defined(_WIN32) || defined(__linux__)
    size_t have = region_ready - first.region, want = first.region_next - first.region + need;
    if (want > have) {
        // At least half as much again, so that this doesn't happen often.
        want += want / 2 + (1 << 20);
        want = want < region_limit ? want : region_limit;
#ifdef _WIN32
        if (!VirtualAlloc(region_ready, want - have, MEM_COMMIT, PAGE_READWRITE)) rt_fail(MEMORY, -1);
        region_ready = first.region + ((want + 0xfff) & ~(size_t)0xfff);
#else
        want = (want + 0xffff) & ~(size_t)0xffff;
        madvise(region_ready, want - have, MADV_DODUMP);
        region_ready = first.region + want;
#endif
    }
    first.region_end = region_ready < first.region + region_limit ? region_ready : first.region + region_limit;
#else
    first.region_end = first.region + region_limit;
#endif
}
#endif

// Which power of two has room for so many bytes.
static inline int block_size(uint64_t size) { return size <= 64 ? 6 : 64 - __builtin_clzll(size - 1); }
// The entire block, rounded up to a power of two, must fit in size_t.
static inline Obj *rt_alloc(uint64_t payload, const Desc *d, int64_t unit) {
    if (payload > (INT64_C(1) << 40) - sizeof(Obj)) rt_fail(MEMORY, -1);
    uint64_t size = payload + sizeof(Obj);
    int k = block_size(size);
    if (k >= 8 * sizeof(size_t)) rt_fail(MEMORY, -1);
    Heap *h = HEAP;
    Free *f = h->free_lists[k];
    if (f) h->free_lists[k] = f->next;
    else {
        size_t n = (size_t)1 << k;
        if (__builtin_expect(n > (size_t)(h->region_end - h->region_next), 0)) region_grow(n);
        f = (Free *)h->region_next;
        h->region_next += n;
#if !defined(HOSTED) && !defined(CHECK_MEMORY)
        // Blocks that are a power of two apart share the same few places in the cache, and the rows of a table would push
        // each other out. One line in between spreads them. Nothing walks over the blocks of an executable.
        if (k >= 11 && h->region_end - h->region_next >= 64) h->region_next += 64;
#endif
    }
    Obj *o = (Obj *)f;
    ALLOW(o, (size_t)1 << k);
    h->live++;
    o->count = 1;
    o->len = 0;
    o->cap = (((int64_t)1 << k) - (int64_t)sizeof(Obj)) / unit;
    o->desc = d;
    return o;
}
// Which power of two the size of a block is.
static inline int size_of(const Obj *o) {
    size_t size = sizeof(Obj) + o->cap * (o->desc ? o->desc->size : 1);
    // `cap` was rounded down, so this rounds back up to the block's size.
    return block_size(size);
}
static inline void put(Heap *h, Obj *o) {
    int k = size_of(o);
#ifdef CHECK_MEMORY
    MARK_FREE((Free *)o, k);
    FORBID(o, (size_t)1 << k);
#else
    ((Free *)o)->next = h->free_lists[k];
    MARK_FREE((Free *)o, k);
    h->free_lists[k] = (Free *)o;
#endif
    h->live--;
}
static inline void rt_put(Obj *o) { put(HEAP, o); }

RT void rt_retain(int64_t x) { keep(OBJ(x)); }

// Frees a chain of any length without recursion, by linking what is left through `count`.
#if defined(__wasm__) && defined(PIECES)
COLD void rt_free(int64_t x);
#else
SAVED COLD void rt_free(int64_t x) {
    Heap *h = HEAP;
    Obj *todo = OBJ(x);
    todo->count = 0;
    while (todo) {
        Obj *o = todo;
        todo = OBJ(o->count);
        const Desc *d = o->desc;
        if (d && d->refs)
            for (int64_t k = 0; k < d->slots; k++)
                if (IS_REF(d->kinds[k].kind)) {
                    int64_t size = d->size;
                    char *first = BYTES(o) + d->kinds[k].at;
                    for (int64_t i = 0; i < o->len; i++) {
                        Obj *c = OBJ(*(int64_t *)(first + i * size));
                        if (__builtin_expect(let_go_one_of_many(c), 0)) {
                            c->count = VAL(todo);
                            todo = c;
                        }
                    }
                }
        put(h, o);
    }
}
#endif
RT void rt_release(int64_t x) {
    if (let_go(OBJ(x))) rt_free(x);
}
// A list that only one function uses can start in its stack frame. Its address is 16 more than
// a multiple of 32 there, and a block of the heap starts at a multiple of 64.
static inline int framed(const Obj *o) { return ((uintptr_t)o & 16) != 0; }
// Another name for such a list. In the frame nobody counts, and it only moves while it has one name.
RT void rt_keep(int64_t x) {
    if (!framed(OBJ(x))) rt_retain(x);
}
// Gives back such a list if it moved to the heap.
RT void rt_leave(int64_t x) {
    if (!framed(OBJ(x))) rt_release(x);
}
// Copies items between two lists, rounded up to whole words.
RT void rt_copy_words(int64_t to, int64_t from, int64_t n) { memcpy(SLOTS(OBJ(to)), SLOTS(OBJ(from)), n * 8); }

#ifdef HOSTED
// ---- After a failure ----
//
// Code that fails leaves its values as they are, and counts that are too high. What the program
// around it holds is counted a second time in the upper half of each count, so all that is still
// needed can be found from there. This counts again how often each of those is referred to, and
// frees the rest. It may only run between calls, when nothing else refers to a value.

static UNCHECKED void each_block_in(char *at, char *end, void (*f)(Obj *o, int k)) {
    while (at < end) {
        Obj *o = (Obj *)at;
        int k = o->len < 0 ? (int)-o->len : size_of(o);
        at += (size_t)1 << k;
        if (o->len >= 0) f(o, k);
    }
}
static void each_block(void (*f)(Obj *o, int k)) {
    for (Full *r = HEAP->full; r; r = r->next) each_block_in((char *)r + NOTE, r->end, f);
    if (HEAP->region) each_block_in(HEAP->region + NOTE, HEAP->region_next, f);
}
// Those whose items still have to be looked at, linked through `cap`. Blocks start at multiples
// of 64, so the size fits next to the link, and gives `cap` back.
static LOCAL Obj *found;
static void find_later(Obj *o, int k) { o->cap = VAL(found) | k, found = o; }
static void count_outside(Obj *o, int k) {
    int64_t n = o->count >> 32;
    o->count = n << 32 | n;
    if (n) find_later(o, k);
}
static void free_unused(Obj *o, int k) {
    (void)k;
    if (o->count == 0) rt_put(o);
}
void jit_sweep(void) {
    each_block(count_outside);
    while (found) {
        Obj *o = found;
        const Desc *d = o->desc;
        int k = o->cap & 63;
        found = OBJ(o->cap - k);
        o->cap = (((int64_t)1 << k) - (int64_t)sizeof(Obj)) / (d ? d->size : 1);
        if (!d || !d->refs) continue;
        for (int64_t i = 0; i < o->len; i++)
            for (int64_t j = 0; j < d->slots; j++)
                if (IS_REF(d->kinds[j].kind)) {
                    Obj *c = OBJ(REF(ITEM(o, d, i), d->kinds[j]));
                    if (COUNTS(c) && c->count++ == 0) find_later(c, size_of(c));
                }
    }
    each_block(free_unused);
}
#endif

// ---- Lists ----

static inline Obj *list_alloc(const Desc *d, int64_t len) {
    uint64_t bytes;
    if (len < 0 || __builtin_mul_overflow((uint64_t)len, (uint64_t)d->size, &bytes)) rt_fail(MEMORY, -1);
    return rt_alloc(bytes, d, d->size);
}
RT int64_t rt_list(int64_t d, int64_t len) {
    const Desc *desc = (const Desc *)(uintptr_t)d;
    if (len == 0) return VAL(&rt_empty);
    Obj *o = list_alloc(desc, len);
    o->len = len;
    return VAL(o);
}
// The items were copied, so what is inside of them is held once more.
static inline void keep_items(const char *items, const Desc *d, int64_t len) {
    int64_t size = d->size;
    for (int64_t k = 0; k < d->slots; k++)
        if (IS_REF(d->kinds[k].kind)) {
            const char *first = items + d->kinds[k].at;
            for (int64_t i = 0; i < len; i++) keep_one_of_many(OBJ(*(const int64_t *)(first + i * size)));
        }
}
// Only calls from a script have a step budget. The command uses a timer,
// and the host can inspect values between calls, even without a heap.
static inline Run *script_run(void) {
#ifdef HOSTED
#ifdef JIT
    if (OF_PROGRAM(HEAP)) return NULL;
#endif
    return &HEAP->run;
#else
    return NULL;
#endif
}
static inline int64_t *script_steps(void) {
    Run *run = script_run();
    return run ? &run->steps : NULL;
}
// Leave short operations alone. Eight steps cover one block of 64 text bytes.
static inline void work(int64_t n) {
    if (n < 8) return;
    int64_t *left = script_steps();
    if (left && (*left -= n) < 0) rt_fail(TIMEOUT, script_run()->place);
}

// Items that make room for another one, or close the gap it leaves, cost a step for every 256 bytes.
static inline void moved_bytes(int64_t bytes) { work((uint64_t)bytes / 256); }

static COLD Obj *list_copy(Obj *o, const Desc *d, int64_t room) {
    int64_t unit = d->size;
    Obj *n = list_alloc(d, o->len + room);
    n->len = o->len;
    memcpy(SLOTS(n), SLOTS(o), o->len * unit);
    if (o->count == 1) {
        if (!framed(o)) rt_put(o);
        return n;
    }
    if (d->refs) keep_items(BYTES(n), d, o->len);
    let_go(o);
    return n;
}
// Makes sure that nothing else holds the list, so that it can be changed.
RT int64_t rt_unique(int64_t x, int64_t d) {
    Obj *o = OBJ(x);
    if (__builtin_expect(o->count == 1, 1)) return x;
    return VAL(list_copy(o, (const Desc *)(uintptr_t)d, 0));
}
// A list as long as x, for new items made from its items one after the other. It is x itself if
// nothing else needs x and it holds nothing to give back. The caller still releases x.
RT int64_t rt_reuse(int64_t x, int64_t d) {
    Obj *o = OBJ(x);
    const Desc *desc = (const Desc *)(uintptr_t)d;
    if (o->count != 1 || o->desc->refs || o->desc->size != desc->size) return rt_list(d, o->len);
    o->count = 2;
    o->desc = desc;
    return x;
}
// Leaves the first n items. The others were never filled, or hold nothing to give back.
RT int64_t rt_cut(int64_t x, int64_t n) {
    Obj *o = OBJ(x);
    if (o->len == n) return x;
    o->len = n;
    // `reuse` gives a list a second owner, who lets go of it after this. An empty one can still be small enough to stay.
    if (o->cap < 64 ? n || o->count > 1 : n > o->cap / 4) return x;
    // Most of the memory would be wasted.
    int64_t size = o->desc->size, new = rt_list(VAL(o->desc), n);
    memcpy(BYTES(OBJ(new)), BYTES(o), n * size);
    if (o->count > 1) o->count--;
    else if (!framed(o)) rt_put(o);
    return new;
}
// Makes room for one more item, which the caller fills in.
RT int64_t rt_push(int64_t x, int64_t d) {
    Obj *o = OBJ(x);
    if (__builtin_expect(o->count != 1 || o->len == o->cap, 0))
        o = list_copy(o, (const Desc *)(uintptr_t)d, o->len < 4 ? 4 : o->len);
    o->len++;
    return VAL(o);
}
// How much of a heap was never given out.
static uint64_t room_left(Heap *h) {
    char *end = h->region_end;
#if defined(__linux__) && (!defined(HOSTED) || defined(JIT))
    // Changing what goes in a dump cannot run out of heap. The entire mapping is available.
    if (h == &first && h->region) end = h->region + region_limit;
#endif
    return h->region_next ? (size_t)(end - h->region_next) : 0;
}
// A speculative reservation must not grow the heap or report a failure
// before an earlier error in the loop. Leave that case to ordinary pushes.
RT int64_t rt_fits_extend(int64_t x, int64_t d, int64_t n) {
    if (!n) return 1;
    if ((uint64_t)n >> 40) return 0;
    Obj *o = OBJ(x);
    if (o->count == 1 && o->len + n <= o->cap) return 1;
    const Desc *desc = (const Desc *)(uintptr_t)d;
    uint64_t limit = (uint64_t)1 << (sizeof(size_t) == 4 ? 31 : 40);
    if ((uint64_t)(o->len + n) > (limit - sizeof(Obj)) / desc->size) return 0;
    int k = block_size(sizeof(Obj) + (uint64_t)(o->len + n) * desc->size);
    Heap *h = HEAP;
    return h->free_lists[k] || ((uint64_t)1 << k) <= room_left(h);
}
// The same for many lists that become items of x, with n words for all of them. They can't share a free block or the spare places of x,
// so only what nobody has used yet counts. x itself may need a new block, of up to twice its size.
RT int64_t rt_fits_lists(int64_t x, int64_t n) {
    if (!n) return 1;
    if ((uint64_t)n >> 36 || OBJ(x)->len >> 36) return 0;
    return 8 * ((uint64_t)n + 2 * (uint64_t)OBJ(x)->len + 2 * sizeof(Obj)) <= room_left(HEAP);
}
// Makes room for n more items.
RT int64_t rt_extend(int64_t x, int64_t d, int64_t n) {
    if (n == 0) return x;
    Obj *o = OBJ(x);
    const Desc *desc = (const Desc *)(uintptr_t)d;
    if ((uint64_t)n >> 40) rt_fail(MEMORY, -1);
    if (o->count != 1 || o->len + n > o->cap) {
        uint64_t limit = (uint64_t)1 << (sizeof(size_t) == 4 ? 31 : 40);
        if ((uint64_t)(o->len + n) > (limit - sizeof(Obj)) / desc->size) rt_fail(MEMORY, -1);
        o = list_copy(o, desc, n);
    }
    o->len += n;
    return VAL(o);
}
// A unique list with a checked last item and no references to release.
RT int64_t rt_shorten(int64_t x, int64_t last) {
    OBJ(x)->len = last;
    return x;
}
// Takes out item i. The list is unique.
RT int64_t rt_remove(int64_t x, int64_t i, int64_t loc) {
    Obj *o = OBJ(x);
    if ((uint64_t)i >= (uint64_t)o->len) rt_fail_index(i, o->len, loc);
    const Desc *d = o->desc;
    moved_bytes((o->len - 1 - i) * d->size);
    // Popping a plain item changes only the length.
    if (d->refs) {
        char *at = ITEM(o, d, i);
        for (int64_t k = 0; k < d->slots; k++)
            if (IS_REF(d->kinds[k].kind)) rt_release(REF(at, d->kinds[k]));
    }
    o->len--;
    if (i < o->len) {
        char *at = ITEM(o, d, i);
        memmove(at, at + d->size, (o->len - i) * d->size);
    }
    return x;
}
static void copy_items(Obj *to, const Obj *from, const Desc *d, int64_t at, int64_t n) {
    char *start = ITEM(to, d, to->len);
    memcpy(start, ITEM(from, d, at), n * d->size);
    to->len += n;
    if (d->refs) keep_items(start, d, n);
}
// Adds the items of y to x, and uses up x.
RT int64_t rt_append(int64_t x, int64_t desc, int64_t y) {
    const Desc *d = (const Desc *)(uintptr_t)desc;
    Obj *a = OBJ(x), *b = OBJ(y);
    int64_t n = b->len;
    if (n == 0) return x;
    work(n);
    if (a->count != 1 || a->len + n > a->cap) a = list_copy(a, d, n);
    copy_items(a, b, d, 0, n);
    return VAL(a);
}
static inline int64_t place(int64_t i, int64_t len);
RT int64_t rt_slice_list(int64_t x, int64_t desc, int64_t from, int64_t to) {
    const Desc *d = (const Desc *)(uintptr_t)desc;
    Obj *o = OBJ(x);
    from = place(from, o->len), to = place(to, o->len);
    if (from >= to) return VAL(&rt_empty);
    work(to - from);
    Obj *n = list_alloc(d, to - from);
    copy_items(n, o, d, from, to - from);
    return VAL(n);
}
RT int64_t rt_reverse(int64_t x, int64_t desc) {
    const Desc *d = (const Desc *)(uintptr_t)desc;
    if (OBJ(x)->len < 2) return x;
    work(OBJ(x)->len);
    x = rt_unique(x, desc);
    char *a = BYTES(OBJ(x)), *b = ITEM(OBJ(x), d, OBJ(x)->len - 1);
    for (; a < b; a += d->size, b -= d->size)
        for (int64_t k = 0; k < d->size; k++) {
            char c = a[k];
            a[k] = b[k], b[k] = c;
        }
    return x;
}
RT int64_t rt_last(int64_t x) { return OBJ(x)->len - 1; }

// ---- Text ----

static Obj *text_new(int64_t len) {
    Obj *o = rt_alloc(len, NULL, 1);
    o->len = len;
    return o;
}
// Most pieces are short, and a call of memcpy takes longer than copying them.
static inline void copy_piece(char *to, const char *from, int64_t n) {
    if (n == 1) *to = *from;
    else if (n > 32) memcpy(to, from, n);
    else if (n >= 16) memcpy(to, from, 16), memcpy(to + n - 16, from + n - 16, 16);
    else if (n >= 8) memcpy(to, from, 8), memcpy(to + n - 8, from + n - 8, 8);
    else if (n >= 4) memcpy(to, from, 4), memcpy(to + n - 4, from + n - 4, 4);
    else if (n) to[0] = from[0], to[n / 2] = from[n / 2], to[n - 1] = from[n - 1];
}
static int64_t text_from(const char *s, int64_t len) {
    if (len == 0) return VAL(&rt_empty);
    Obj *o = text_new(len);
    copy_piece(BYTES(o), s, len);
    return VAL(o);
}
// A script pays for complete blocks of 256 bytes, also for those of the text before, unless
// this call made that text and nothing else holds it. How often a text from before the call is
// held depends on the program around it, and on whether the state was saved and restored. So
// that is never asked: the first change in a call counts as a copy. What the call made itself
// is held equally often each time, since a list is copied before something goes into it.
//
// Such a text has the number of the call in the last 8 bytes of its block, and `cap` leaves them
// out. A block's size is a multiple of 16, as is a header, so `cap` shows whether it is there. A
// failure gives `cap` back all of the block, and then the text counts as one from before.
#define MARK 8
static inline int marked(const Obj *o) { return (o->cap & MARK) != 0; }
static inline int64_t *mark_of(Obj *o) { return (int64_t *)(BYTES(o) + o->cap); }
static inline void charge(Heap *h, int64_t n) {
#ifdef JIT
    // The command has a timer instead.
    if (OF_PROGRAM(h)) return;
#endif
    if ((h->run.steps -= n) < 0) rt_fail(TIMEOUT, h->run.place);
}
static inline int64_t concat_new(int64_t x, int64_t y, int64_t len) {
    Obj *a = OBJ(x), *b = OBJ(y), *o = text_new(len + (a->count == 1 ? a->len : 0));
    o->len = len;
    copy_piece(BYTES(o), BYTES(a), a->len);
    copy_piece(BYTES(o) + a->len, BYTES(b), b->len);
    rt_release(x);
    return VAL(o);
}
#ifdef HOSTED
// For one that has to be copied, or that was there before the call.
static __attribute__((noinline)) int64_t concat_marked(int64_t x, int64_t y, int64_t len, Heap *h) {
    Obj *a = OBJ(x), *b = OBJ(y), *o = a;
    int64_t call = h->run.call, had = a->len, cap = marked(a) ? a->cap : a->cap - MARK;
    int alone = a->count == 1;
    charge(h, (uint64_t)len / 256 - (alone && marked(a) && *mark_of(a) == call ? (uint64_t)had / 256 : 0));
    if (!alone || len > cap) {
        o = text_new(len + (alone ? had : 0) + MARK);
        cap = o->cap - MARK;
        memcpy(BYTES(o), BYTES(a), had);
    }
    memcpy(BYTES(o) + had, BYTES(b), b->len);
    o->len = len, o->cap = cap, *mark_of(o) = call;
    if (o != a) rt_release(x);
    return VAL(o);
}
#endif
RT int64_t rt_concat(int64_t x, int64_t y) {
    Obj *a = OBJ(x), *b = OBJ(y);
    int64_t len = a->len + b->len;
#ifdef HOSTED
    if (len >= 256) {
        Heap *h = HEAP;
        if (a->count != 1 || len > a->cap || !marked(a) || *mark_of(a) != h->run.call) return concat_marked(x, y, len, h);
        int64_t n = (uint64_t)len / 256 - (uint64_t)a->len / 256;
        if (n) charge(h, n);
        copy_piece(BYTES(a) + a->len, BYTES(b), b->len);
        a->len = len;
        return x;
    }
#endif
    if (a->count != 1 || len > a->cap) return concat_new(x, y, len);
    copy_piece(BYTES(a) + a->len, BYTES(b), b->len);
    a->len = len;
    return x;
}
// Most texts that are compared are names and words. Two reads that may overlap see all of a short one, without a call.
static inline int same_bytes(const char *a, const char *b, int64_t n) {
    if (n > 16) return memcmp(a, b, n) == 0;
    if (n >= 8) {
        uint64_t p, q, r, s;
        memcpy(&p, a, 8), memcpy(&q, b, 8), memcpy(&r, a + n - 8, 8), memcpy(&s, b + n - 8, 8);
        return ((p ^ q) | (r ^ s)) == 0;
    }
    if (n >= 4) {
        uint32_t p, q, r, s;
        memcpy(&p, a, 4), memcpy(&q, b, 4), memcpy(&r, a + n - 4, 4), memcpy(&s, b + n - 4, 4);
        return ((p ^ q) | (r ^ s)) == 0;
    }
    return n == 0 || (a[0] == b[0] && a[n >> 1] == b[n >> 1] && a[n - 1] == b[n - 1]);
}
RT int64_t jit_text_eq(int64_t x, int64_t y) {
    Obj *a = OBJ(x), *b = OBJ(y);
    return a == b || (a->len == b->len && same_bytes(BYTES(a), BYTES(b), a->len));
}
RT int64_t rt_text_eq(int64_t x, int64_t y) {
    Obj *a = OBJ(x), *b = OBJ(y);
    if (a->len != b->len) return 0;
    if (a->len == 1) return *BYTES(a) == *BYTES(b);
    work(a->len / 8);
    return a == b || same_bytes(BYTES(a), BYTES(b), a->len);
}
static inline int64_t compare_text(int64_t x, int64_t y) {
    Obj *a = OBJ(x), *b = OBJ(y);
    int c = memcmp(BYTES(a), BYTES(b), a->len < b->len ? a->len : b->len);
    return c ? (c < 0 ? -1 : 1) : (a->len > b->len) - (a->len < b->len);
}
RT int64_t rt_text_cmp(int64_t x, int64_t y) {
    work((OBJ(x)->len < OBJ(y)->len ? OBJ(x)->len : OBJ(y)->len) / 8);
    if (x == y) return 0;
    return compare_text(x, y);
}
// As in JavaScript, a position below 0 counts from the end, and one too far is the end.
static inline int64_t place(int64_t i, int64_t len) {
    if (i < 0) i = i + len < 0 ? 0 : i + len;
    return i < len ? i : len;
}
#ifndef NO_TEXT_SEARCH
// As with s[i], a slice takes the characters that start in its byte range.
static int64_t text_place(int64_t i, const Obj *o) {
    i = place(i, o->len);
    while (i < o->len && (BYTES(o)[i] & 0xc0) == 0x80) i++;
    return i;
}
RT int64_t rt_slice(int64_t x, int64_t from, int64_t to) {
    Obj *o = OBJ(x);
    from = text_place(from, o), to = text_place(to, o);
    if (from < to) work((to - from) / 8);
    return from < to ? text_from(BYTES(o) + from, to - from) : VAL(&rt_empty);
}
RT int64_t rt_slice_eq(int64_t x, int64_t from, int64_t to, int64_t y) {
    Obj *a = OBJ(x), *b = OBJ(y);
    from = text_place(from, a), to = text_place(to, a);
    if (from >= to) return b->len == 0;
    return to - from == b->len && !memcmp(BYTES(a) + from, BYTES(b), b->len);
}
// The two-way substring search splits the pattern at the later of its maximal
// suffixes in the two byte orders. Return the split and the suffix's period.
static int64_t suffix(const uint8_t *t, int64_t n, int reverse, int64_t *period) {
    int64_t left = -1, right = 0, k = 1, p = 1;
    while (right + k < n) {
        uint8_t a = t[left + k], b = t[right + k];
        if (a == b) {
            if (k == p) right += p, k = 1;
            else k++;
        } else if ((a > b) != reverse) {
            right += k, k = 1, p = right - left;
        } else {
            left = right++, k = p = 1;
        }
    }
    *period = p;
    return left + 1;
}
// Where y first is in x at or after `from`, or -1.
RT int64_t rt_find(int64_t x, int64_t y, int64_t from) {
    Obj *a = OBJ(x), *b = OBJ(y);
    if (from < 0) from = 0;
    if (b->len == 0) return from < a->len ? from : a->len;
    const uint8_t *s = (const uint8_t *)BYTES(a), *t = (const uint8_t *)BYTES(b);
    int64_t n = b->len, last = a->len - n;
    if (from > last) return -1;
    // Charge the distance searched, not the entire suffix on every hit.
    int64_t paid = from;
    if (n <= 16) {
        for (int64_t i = from; i <= last; i++) {
            if (i - paid >= 64) { work(8); paid = i; }
            if (s[i] == t[0] && !memcmp(s + i, t, n)) return i;
        }
        return -1;
    }
    work(n / 8);
    int64_t p, q, cut = suffix(t, n, 0, &p), other = suffix(t, n, 1, &q);
    if (other > cut) cut = other, p = q;
    // If the period extends across the split, a shift by p preserves n-p matched bytes.
    int64_t kept = 0, known = 0;
    if (!memcmp(t, t + p, cut)) kept = n - p;
    else p = (cut - 1 > n - cut ? cut - 1 : n - cut) + 1;
    while (from <= last) {
        if (from - paid >= 64) { work((from - paid) / 8); paid = from; }
        int64_t k = cut > known ? cut : known;
        while (k < n && s[from + k] == t[k]) k++;
        if (k < n) {
            from += k - cut + 1;
            known = 0;
        } else {
            k = cut;
            while (k > known && s[from + k - 1] == t[k - 1]) k--;
            if (k <= known) return from;
            from += p;
            known = kept;
        }
    }
    return -1;
}
#endif
static struct { Obj o; char c[8]; } chars[128];
static inline void make_char(int c) {
    if (!chars[c].o.count) chars[c].c[0] = c, chars[c].o.len = chars[c].o.cap = 1, chars[c].o.count = FOREVER;
}
// The character that starts at byte i, or "" in the middle of one, so that taking them one
// after another gives the whole text. The ones of a single byte are always there.
RT int64_t rt_char_at(int64_t x, int64_t i, int64_t loc) {
    Obj *o = OBJ(x);
    if ((uint64_t)i >= (uint64_t)o->len) rt_fail_index(i, o->len, loc);
    uint8_t c = BYTES(o)[i];
    if (c < 128) {
#ifndef HOSTED
        make_char(c);
#endif
        return VAL(&chars[c].o);
    }
    int64_t n = c < 0xc0 ? 0 : c < 0xe0 ? 2 : c < 0xf0 ? 3 : 4;
    return text_from(BYTES(o) + i, n < o->len - i ? n : o->len - i);
}
// One character from its code point, as UTF-8.
RT int64_t rt_char(int64_t c) {
    char b[4];
    if (c < 0 || (c >= 0xd800 && c <= 0xdfff) || c > 0x10ffff) c = 0xfffd;
    if (c < 0x80) return b[0] = c, text_from(b, 1);
    if (c < 0x800) return b[0] = 0xc0 | c >> 6, b[1] = 0x80 | (c & 63), text_from(b, 2);
    if (c < 0x10000)
        return b[0] = 0xe0 | c >> 12, b[1] = 0x80 | (c >> 6 & 63), b[2] = 0x80 | (c & 63), text_from(b, 3);
    b[0] = 0xf0 | c >> 18, b[1] = 0x80 | (c >> 12 & 63), b[2] = 0x80 | (c >> 6 & 63), b[3] = 0x80 | (c & 63);
    return text_from(b, 4);
}
RT int64_t rt_int_text(int64_t n) {
    char b[24];
    int i = sizeof b;
    uint64_t u = n < 0 ? 0 - (uint64_t)n : (uint64_t)n;
    do b[--i] = '0' + u % 10; while (u /= 10);
    if (n < 0) b[--i] = '-';
    return text_from(b + i, sizeof b - i);
}
RT int64_t rt_bool_text(int64_t b) { return b ? text_from("true", 4) : text_from("false", 5); }

static int parse_int(const Obj *o, int64_t *out) {
    const char *s = BYTES(o);
    int64_t i = 0, len = o->len, n = 0;
    int neg = len > 0 && s[0] == '-';
    if (len > 0 && (s[0] == '-' || s[0] == '+')) i++;
    if (i == len) return 0;
    // A long one can still be a number, if it starts with zeros.
    work(len / 8);
    for (; i < len; i++) {
        if (s[i] < '0' || s[i] > '9') return 0;
        if (mul_overflow(n, 10, &n) || __builtin_sub_overflow(n, s[i] - '0', &n)) return 0;
    }
    if (!neg && __builtin_sub_overflow((int64_t)0, n, &n)) return 0;
    *out = n;
    return 1;
}
RT int64_t rt_is_int(int64_t x) { int64_t n; return parse_int(OBJ(x), &n); }
RT int64_t rt_parse_int_or(int64_t x, int64_t fallback) {
    int64_t n;
    return parse_int(OBJ(x), &n) ? n : fallback;
}
RT int64_t rt_parse_int(int64_t x, int64_t loc) {
    int64_t n;
    if (!parse_int(OBJ(x), &n)) rt_fail(NUMBER, loc);
    return n;
}

static inline double as_float(int64_t x) { double d; __builtin_memcpy(&d, &x, 8); return d; }
static inline int64_t from_float(double d) { int64_t x; __builtin_memcpy(&x, &d, 8); return x; }

// Compare the digits with the exact middle m * 2^power. For a negative power
// multiply by 5 instead of 2 and move the decimal point left. At most 25 bits
// times 5^150 gives 113 digits. Work from the units up, twelve powers at a time.
static int compare_middle(const char *s, int len, unsigned m, int power) {
    char digits[114];
    int n = 0;
    do digits[n++] = m % 10; while (m /= 10);
    for (int left = power < 0 ? -power : power; left > 0; left -= 12) {
        unsigned factor = 1, carry = 0;
        for (int j = 0; j < 12 && j < left; j++) factor *= power < 0 ? 5 : 2;
        for (int j = 0; j < n; j++) {
            carry += digits[j] * factor;
            digits[j] = carry % 10;
            carry /= 10;
        }
        while (carry) digits[n++] = carry % 10, carry /= 10;
    }
    int middle = n + (power < 0 ? power : 0);

    // Compare the positions of the points first, then the significant digits.
    int i = s[0] == '-' || s[0] == '+', point = 0, dot = 0, leading = 1, diff = 0;
    for (; i < len && s[i] != 'e' && s[i] != 'E'; i++) {
        if (s[i] == '.') { dot = 1; continue; }
        if (!dot) point++;
        if (leading && s[i] == '0') { point--; continue; }
        leading = 0;
        if (!diff) diff = s[i] - '0' - (n ? digits[--n] : 0);
    }
    if (i < len) {
        i++;
        int neg = s[i] == '-', exp = 0;
        if (neg || s[i] == '+') i++;
        for (; i < len && exp < 1000; i++) exp = exp * 10 + s[i] - '0';
        point += neg ? -exp : exp;
    }
    if (point != middle) return point - middle;
    while (!diff && n) diff = -digits[--n];
    return diff;
}

// Rounding twice can only go wrong when the double is exactly halfway.
// In units of half a step it must be an odd integer, even at zero and overflow.
static double for_single(const char *s, int len, double x) {
    double a = __builtin_fabs(x);
    int e = (from_float(a) >> 52) - 1023;
    if (e < -150 || e > 127) return x;
    int power = e < -126 ? -150 : e - 24;
    double step = as_float((int64_t)(power + 1023) << 52);
    double units = a / step;
    unsigned m = (unsigned)units;
    if (m != units || !(m & 1)) return x;
    int diff = compare_middle(s, len, m, power);
    if (!diff) return x;
    return __builtin_copysign((diff < 0 ? m - 1 : m + 1) * step, x);
}

#if defined(HOSTED) && (defined(__wasm__) || defined(_WIN32))
// Rust has these everywhere.
int host_float_text(double x, char *out, int single);
double host_parse_float(const char *s, int64_t len);
static int float_text(double x, char *out, int single) { return host_float_text(x, out, single); }
static double float_parse(const char *s, int64_t len) { return host_parse_float(s, len); }
#elif defined(__wasm__)
__attribute__((import_module("env"), import_name("float_text"))) int host_float_text(double x, char *out, int single);
__attribute__((import_module("env"), import_name("parse_float"))) double host_parse_float(const char *s, int len);
static int float_text(double x, char *out, int single) { return host_float_text(x, out, single); }
static double float_parse(const char *s, int64_t len) { return host_parse_float(s, len); }
#else
static int reads_back(const char *s, int single, double x) {
    double y = strtod(s, NULL);
    return (single ? (float)for_single(s, strlen(s), y) : y) == x;
}
// Adds one to the last digit, unless that would change the digit before it.
static int next_up(char *e) {
    char *c = strchr(e, 'e') - 1;
    if (*c == '9') return 0;
    ++*c;
    return 1;
}
// The shortest digits that read back as the same number, laid out as JavaScript does.
static int float_text(double x, char *out, int single) {
    if (x != x) return memcpy(out, "NaN", 3), 3;
    if (x == INFINITY) return memcpy(out, "Infinity", 8), 8;
    if (x == -INFINITY) return memcpy(out, "-Infinity", 9), 9;
    char e[40];
    int p = 0;
    double whole = single ? 16777216 : 1e15;
    if (x > -whole && x < whole && x == (int64_t)x) return sprintf(out, "%lld", (long long)x);
    // If some digits read back as x then more digits do too, which allows a binary search.
    // The numbers right below a power of two are closer to it than the ones above. So there the
    // nearest digits can read back as the number below, while the next ones up still work.
    int unused, from = 0, to = 16, power = frexp(fabs(x), &unused) == 0.5;
    if (power) to = 0;
#define READS_BACK(p) (snprintf(e, sizeof e, "%.*e", p, x), reads_back(e, single, x))
    while (from < to) {
        int mid = (from + to) / 2;
        if (READS_BACK(mid)) to = mid;
        else from = mid + 1;
    }
    for (p = from; !READS_BACK(p) && !(power && next_up(e) && reads_back(e, single, x)) && p < 16;) p++;
    int n = 0, exp = atoi(strchr(e, 'e') + 1);
    char digits[24];
    int nd = 0;
    for (char *c = e; *c != 'e'; c++) {
        if (*c == '-') out[n++] = '-';
        else if (*c != '.') digits[nd++] = *c;
    }
    while (nd > 1 && digits[nd - 1] == '0') nd--;
    if (exp >= 21 || exp < -6) {
        out[n++] = digits[0];
        if (nd > 1) out[n++] = '.';
        for (int i = 1; i < nd; i++) out[n++] = digits[i];
        return n + sprintf(out + n, "e%+d", exp);
    }
    if (exp < 0) {
        out[n++] = '0', out[n++] = '.';
        for (int i = -1; i > exp; i--) out[n++] = '0';
        for (int i = 0; i < nd; i++) out[n++] = digits[i];
        return n;
    }
    for (int i = 0; i <= exp || i < nd; i++) {
        if (i == exp + 1) out[n++] = '.';
        out[n++] = i < nd ? digits[i] : '0';
    }
    return n;
}
static double float_parse(const char *s, int64_t len) {
    char b[400];
    if (len >= (int64_t)sizeof b) return 0;
    memcpy(b, s, len);
    b[len] = 0;
    return strtod(b, NULL);
}
#endif
static int float_ok(const Obj *o) {
    const char *s = BYTES(o);
    int64_t i = 0, n = o->len, digits = 0;
    if (i < n && (s[i] == '-' || s[i] == '+')) i++;
    for (; i < n && s[i] >= '0' && s[i] <= '9'; i++) digits++;
    if (i < n && s[i] == '.') for (i++; i < n && s[i] >= '0' && s[i] <= '9'; i++) digits++;
    if (!digits || n >= 400) return 0;
    if (i < n && (s[i] == 'e' || s[i] == 'E')) {
        i++;
        if (i < n && (s[i] == '-' || s[i] == '+')) i++;
        if (i == n) return 0;
        while (i < n && s[i] >= '0' && s[i] <= '9') i++;
    }
    return i == n;
}
static int64_t text_of_float(double x, int single) {
    char b[64];
    go_away();
    int n = float_text(x, b, single);
    come_back();
    return text_from(b, n);
}
RT int64_t rt_float_text(double x) { return text_of_float(x, 0); }
RT int64_t rt_single_text(double x) { return text_of_float(x, 1); }
RT int64_t rt_is_float(int64_t x) { return float_ok(OBJ(x)); }
static double read_float(int64_t x, int single) {
    if (!float_ok(OBJ(x))) return __builtin_nan("");
    go_away();
    double y = float_parse(BYTES(OBJ(x)), OBJ(x)->len);
    if (single) y = for_single(BYTES(OBJ(x)), OBJ(x)->len, y);
    come_back();
    return y;
}
RT double rt_parse_float(int64_t x) { return read_float(x, 0); }
RT double rt_parse_single(int64_t x) { return read_float(x, 1); }
RT double rt_checked_single(int64_t x, int64_t loc) {
    double y = rt_parse_single(x);
    if (y != y) rt_fail(BAD_FLOAT, loc);
    return y;
}
RT double rt_checked_float(int64_t x, int64_t loc) {
    double y = rt_parse_float(x);
    if (y != y) rt_fail(BAD_FLOAT, loc);
    return y;
}

// ---- The text of any value ----
//
// `rt_show` follows a description of the type, which `shape_of` in ir.rs makes. The text is
// what the value looks like in the language, so it can go back into a program.

typedef struct { int64_t out; const char *shape; } Show;
static void show_bytes(Show *s, const char *b, int64_t n) {
    Obj *o = OBJ(s->out);
    // Count output as it is written. One shared child can appear many times.
    work(((o->len + n) / 64 - o->len / 64) * 8);
    if (o->len + n > o->cap) {
        Obj *new = text_new(2 * o->len + n + 64);
        memcpy(BYTES(new), BYTES(o), o->len);
        new->len = o->len;
        rt_release(s->out);
        s->out = VAL(new);
        o = new;
    }
    memcpy(BYTES(o) + o->len, b, n);
    o->len += n;
}
static void show_made(Show *s, int64_t text) {
    show_bytes(s, BYTES(OBJ(text)), OBJ(text)->len);
    rt_release(text);
}
#ifndef NO_SHOW
static void show_quoted(Show *s, const char *b, int64_t n) {
    show_bytes(s, "\"", 1);
    for (int64_t i = 0; i < n; i++) {
        char c = b[i];
        if (c == '"' || c == '\\') show_bytes(s, "\\", 1);
        if (c == '\n') show_bytes(s, "\\n", 2);
        else if (c == '\t') show_bytes(s, "\\t", 2);
        else show_bytes(s, &c, 1);
    }
    show_bytes(s, "\"", 1);
}
static int64_t shape_int(const char **p) {
    int64_t n = 0;
    while (**p >= '0' && **p <= '9') n = n * 10 + *(*p)++ - '0';
    (*p)++;
    return n;
}
static inline int64_t cell_get(const char *at, int64_t kind);
// `type` is where the description names the type.
static void show_value(Show *s, const char *type, const int64_t *slots) {
    switch (*type) {
    case 'i': return show_made(s, rt_int_text(*slots));
    case 'f': return show_made(s, rt_float_text(as_float(*slots)));
    case 's': return show_made(s, rt_single_text(as_float(*slots)));
    case 'b': return *slots ? show_bytes(s, "true", 4) : show_bytes(s, "false", 5);
    case 't': return show_quoted(s, BYTES(OBJ(*slots)), OBJ(*slots)->len);
    case 'B': {
        // A list of one item, which the code shows as the item itself.
        Obj *o = OBJ(*slots);
        const Desc *d = o->desc;
        int64_t item[d->slots + 1];
        for (int64_t k = 0; k < d->slots; k++) item[k] = cell_get(ITEM(o, d, 0) + d->kinds[k].at, d->kinds[k].kind);
        return show_value(s, type + 1, item);
    }
    }
    const char *p = type + 1;
    int64_t index = 0;
    while (*p >= '0' && *p <= '9') index = index * 10 + *p++ - '0';
    p = s->shape;
    for (int64_t k = 0; k <= index; k++) {
        int64_t n = shape_int(&p);
        if (k < index) p += n + 1;
    }
    char kind = *p++;
    if (kind == 'S') {
        if (*p == '\n') return show_bytes(s, "{}", 2);
        const char *between = "{ ";
        while (*p != '\n') {
            int64_t n = shape_int(&p);
            show_bytes(s, between, 2);
            show_bytes(s, p, n);
            show_bytes(s, ": ", 2);
            p += n;
            int64_t slot = shape_int(&p);
            show_value(s, p, slots + slot);
            while (*p++ != ',');
            between = ", ";
        }
        show_bytes(s, " }", 2);
    } else if (kind == 'L' || kind == 'M') {
        // A map is a list of its keys and a list of its values.
        Obj *a = OBJ(slots[0]), *b = kind == 'M' ? OBJ(slots[1]) : NULL;
        const char *second = p;
        while (b && *second++ != ',');
        show_bytes(s, b ? "{" : "[", 1);
        for (int64_t i = 0; i < a->len; i++) {
            if (i) show_bytes(s, ", ", 2);
            else if (b) show_bytes(s, " ", 1);
            for (Obj *o = a; o; o = o == a ? b : NULL) {
                const Desc *d = o->desc;
                int64_t item[d->slots + 1];
                for (int64_t k = 0; k < d->slots; k++) item[k] = cell_get(ITEM(o, d, i) + d->kinds[k].at, d->kinds[k].kind);
                show_value(s, o == a ? p : second, item);
                if (b && o == a) show_bytes(s, ": ", 2);
            }
        }
        if (b && a->len) show_bytes(s, " ", 1);
        show_bytes(s, b ? "}" : "]", 1);
    } else {
        int64_t n = shape_int(&p);
        const char *name = p, *end;
        p += n;
        for (int64_t k = 0;; k++) {
            int64_t m = shape_int(&p);
            end = p + m;
            if (k == slots[0]) {
                if (kind == 'U') return show_quoted(s, p, m);
                show_bytes(s, name, n);
                show_bytes(s, ".", 1);
                show_bytes(s, p, m);
                break;
            }
            for (p = end; *p++ != ';';);
        }
        if (*end == ';') return;
        const char *between = "(";
        for (p = end; *p != ';';) {
            int64_t slot = shape_int(&p);
            show_bytes(s, between, between[1] ? 2 : 1);
            show_value(s, p, slots + slot);
            while (*p++ != ',');
            between = ", ";
        }
        show_bytes(s, ")", 1);
    }
}
RT int64_t rt_show(int64_t list, int64_t shape) {
    Obj *o = OBJ(list);
    const Desc *d = o->desc;
    Show s = {VAL(&rt_empty), BYTES(OBJ(shape))};
    int64_t slots[d->slots + 1];
    for (int64_t k = 0; k < d->slots; k++) slots[k] = cell_get(BYTES(o) + d->kinds[k].at, d->kinds[k].kind);
    show_value(&s, "r0", slots);
    // The items belong to whoever called this.
    rt_put(o);
    return s.out;
}
#endif

#if defined(__wasm__) && !defined(HOSTED)
RT void rt_print(int64_t s);
#endif
#ifndef HOSTED
RT COLD void rt_expect_values(int64_t loc, int64_t a, int64_t b) {
    Show s = {VAL(&rt_empty), NULL};
    show_bytes(&s, "the left side is ", 17);
    show_made(&s, a);
    show_bytes(&s, ", and the right is ", 19);
    show_made(&s, b);
#ifdef __wasm__
    rt_print(s.out);
#else
    fprintf(stderr, "%.*s\n", (int)OBJ(s.out)->len, BYTES(OBJ(s.out)));
#endif
    rt_fail(EXPECT, loc);
}
#endif

// ---- Comparing and hashing whole values ----

// A slot in a list, as it is in a variable.
static inline int64_t cell_get(const char *at, int64_t kind) {
    return kind == 4 ? *(const uint8_t *)at : kind == 5 ? from_float(*(const float *)at) : *(const int64_t *)at;
}

// A list is equal to itself, except for a NaN in it. That one is equal to nothing.
static int same_list(const Obj *a, const Obj *b) { return a == b && (a->len == 0 || !a->desc->floats); }
// Keep the mixing constants in registers across a run of integer fields,
// even when rt_hash_int must be callable from another compilation unit.
static inline __attribute__((always_inline)) int64_t hash_word(int64_t h, int64_t x) {
    uint64_t z = ((uint64_t)h ^ (uint64_t)x) + 0x9e3779b97f4a7c15;
    z = (z ^ (z >> 30)) * 0xbf58476d1ce4e5b9;
    z = (z ^ (z >> 27)) * 0x94d049bb133111eb;
    return z ^ (z >> 31);
}
RT int64_t rt_hash_int(int64_t h, int64_t x) { return hash_word(h, x); }
// Numbers that are equal hash alike, so both zeros do, and so does every NaN.
RT int64_t rt_hash_float(int64_t h, double x) {
    return rt_hash_int(h, x == 0 ? 0 : x != x ? 0x7ff8000000000000 : from_float(x));
}
RT int64_t jit_hash_text(int64_t h, int64_t x) {
    Obj *o = OBJ(x);
    h = rt_hash_int(h, o->len);
    for (int64_t i = 0; i < o->len; i += 8) {
        uint64_t w = 0;
        for (int64_t k = i; k < o->len && k < i + 8; k++) w |= (uint64_t)(uint8_t)BYTES(o)[k] << 8 * (k - i);
        h = rt_hash_int(h, w);
    }
    return h;
}
RT int64_t rt_hash_text(int64_t h, int64_t x) {
    work(OBJ(x)->len / 8);
    return jit_hash_text(h, x);
}
// Rust can compare or hash snapshots on any thread without holding a heap lock. In a
// running program use its own blocks, so a failure also reclaims the traversal stack.
// Outside of one this is NULL if there is no memory.
static void *walk_space(int outside, size_t size) {
#ifdef HOSTED
    if (outside) return host_memory(size);
#endif
    return rt_alloc(size, NULL, 1) + 1;
}
static void walk_free(int outside, void *p, size_t size) {
#ifdef HOSTED
    if (outside) { host_memory_back(p, size); return; }
#endif
    rt_put((Obj *)p - 1);
}

// Remember the cost as well as the result. Another visit to the same pair
// costs as much as comparing two separate copies of those values.
typedef struct { Obj *a, *b; int64_t cost; } Equal;
static Equal *equal_slot(Equal *table, size_t cap, Obj *a, Obj *b) {
    size_t k = rt_hash_int((uint64_t)VAL(a) * 31, VAL(b)) & (cap - 1);
    while (table[k].a && (table[k].a != a || table[k].b != b)) k = (k + 1) & (cap - 1);
    return &table[k];
}

// Can hashing read straight through this list in declaration order?
// A packed field and its padding can take as much space as an integer.
static int dense_ints(const Desc *d) {
    if (d->size != d->slots * 8 || d->refs || d->floats) return 0;
    for (int64_t k = 0; k < d->slots; k++)
        if (d->kinds[k].kind != 0 || d->kinds[k].at != k * 8) return 0;
    return 1;
}

// Whether two lists of n decimals are equal, as `==` sees each pair.
static int same_floats(const Obj *a, const Obj *b, int64_t kind, int64_t n) {
    if (kind == 5) {
        const float *x = (const float *)BYTES(a), *y = (const float *)BYTES(b);
        for (int64_t i = 0; i < n; i++) if (x[i] != y[i]) return 0;
    } else {
        const double *x = (const double *)BYTES(a), *y = (const double *)BYTES(b);
        for (int64_t i = 0; i < n; i++) if (x[i] != y[i]) return 0;
    }
    return 1;
}

// With a second list this compares, otherwise it hashes, in the original slot order.
// A shared subtree compares just once per pair. Its hash depends on everything that
// preceded it, so count each visit instead: against the script's steps, or against what
// Rust allows in `left`, which is below zero afterwards if that wasn't enough.
typedef struct { Obj *a, *b; int64_t i, k, before; } Visit;
// Given as the `h` of a comparison, numbers have to be the same bits.
enum { EXACT = 2 };
static int64_t walk_lists(Obj *a, Obj *b, int64_t h, int outside, int64_t *left) {
    Visit local[16], *stack = local;
    size_t depth = 1, room = 16, count = 0, cap = 0;
    Equal *seen = NULL;
    if (!outside) left = script_steps();
    stack[0] = (Visit){a, b, 0, 0, 0};
    int exact = b && h == EXACT;
    if (b) h = 1;
    while (depth) {
        Visit *v = &stack[depth - 1];
        a = v->a, b = v->b;
        const Desc *d = a->desc;
        if (!v->i && !v->k) {
            if (b) {
                if (a->len != b->len) { h = 0; break; }
                if (!a->len) { depth--; continue; }
                Equal *pair = cap ? equal_slot(seen, cap, a, b) : NULL;
                if (pair && pair->a) {
                    if (left && (*left -= pair->cost) < 0) goto over;
                    depth--;
                    continue;
                }
                if (left) {
                    v->before = *left;
                    // Tiny nested lists are covered by their parent. A shared
                    // binary tree can have many more paths than nodes.
                    if ((depth == 1 || a->len >= 8) && (*left -= a->len) < 0) goto over;
                }
                // Even identical lists may contain long texts or lists to count.
                if ((!left || !d->refs) && (exact ? a == b : same_list(a, b))) { depth--; continue; }
                if (d->slots == 1 && (d->kinds[0].kind == 0 || d->kinds[0].kind == 4)) {
                    if (memcmp(BYTES(a), BYTES(b), a->len * d->size)) { h = 0; break; }
                    v->i = a->len;
                } else if (d->slots == 1 && IS_FLOAT(d->kinds[0].kind) && !exact) {
                    if (!same_floats(a, b, d->kinds[0].kind, a->len)) { h = 0; break; }
                    v->i = a->len;
                }
            } else {
                if (left && (*left -= a->len + 1) < 0) goto over;
                h = rt_hash_int(h, a->len);
                if (a->len && dense_ints(d)) {
                    int64_t n = a->len * d->slots;
                    for (int64_t i = 0; i < n; i++) h = hash_word(h, SLOTS(a)[i]);
                    v->i = a->len;
                }
            }
        }
        if (v->i == a->len || !d->slots) {
            depth--;
            // Only what is held in several places can come up again.
            if (!b || !depth || (a->count == 1 && b->count == 1)) continue;
            if (count * 2 == cap) {
                size_t n = cap ? cap * 2 : 32;
                Equal *more = walk_space(outside, n * sizeof(Equal));
                if (!more) goto full;
                memset(more, 0, n * sizeof(Equal));
                for (size_t j = 0; j < cap; j++)
                    if (seen[j].a) *equal_slot(more, n, seen[j].a, seen[j].b) = seen[j];
                if (cap) walk_free(outside, seen, cap * sizeof(Equal));
                seen = more, cap = n;
            }
            *equal_slot(seen, cap, a, b) = (Equal){a, b, left ? v->before - *left : 0};
            count++;
            continue;
        }
        SlotKind slot = d->kinds[v->k];
        int64_t kind = slot.kind;
        int64_t p = cell_get(ITEM(a, d, v->i) + slot.at, kind);
        int64_t q = b ? cell_get(ITEM(b, d, v->i) + slot.at, kind) : 0;
        if (++v->k == d->slots) v->k = 0, v->i++;
        if (kind == 3) {
            if (depth == room) {
                Visit *more = walk_space(outside, 2 * room * sizeof(Visit));
                if (!more) goto full;
                memcpy(more, stack, room * sizeof(Visit));
                if (stack != local) walk_free(outside, stack, room * sizeof(Visit));
                stack = more, room *= 2;
            }
            stack[depth++] = (Visit){OBJ(p), OBJ(q), 0, 0, 0};
        } else if (b) {
            if (kind == 2 ? !(outside ? jit_text_eq(p, q) : rt_text_eq(p, q)) : IS_FLOAT(kind) && !exact ? as_float(p) != as_float(q) : p != q) { h = 0; break; }
        } else {
            if (left && kind == 2 && (*left -= OBJ(p)->len / 8) < 0) goto over;
            h = kind == 2 ? jit_hash_text(h, p) : IS_FLOAT(kind) ? rt_hash_float(h, as_float(p)) : rt_hash_int(h, p);
        }
    }
    if (0) {
over:
        if (!outside) rt_fail(TIMEOUT, script_run()->place);
    }
    if (0) {
full:
#ifdef HOSTED
        thread.short_of_memory = 1;
#endif
        h = 0;
    }
    if (stack != local) walk_free(outside, stack, room * sizeof(Visit));
    if (cap) walk_free(outside, seen, cap * sizeof(Equal));
    return h;
}
RT int64_t rt_list_eq(int64_t x, int64_t y) { return (!script_steps() && same_list(OBJ(x), OBJ(y))) || walk_lists(OBJ(x), OBJ(y), 0, 0, NULL); }
// The compiler proved that the only reference, if any, is an integer list.
// Layout puts the padding last. Compare the runs of values around that reference
// and never its address. A script still has to pay for each visit, and a shared
// child may need space in the table of pairs, so leave both to the usual walk.
RT int64_t rt_rows_eq(int64_t x, int64_t y) {
    if (script_steps()) return rt_list_eq(x, y);
    Obj *a = OBJ(x), *b = OBJ(y);
    if (a == b) return 1;
    if (a->len != b->len) return 0;
    if (!a->len) return 1;
    const Desc *d = a->desc;
    int64_t used = 0, at = -1;
    for (int64_t k = 0; k < d->slots; k++) {
        if (d->kinds[k].kind == 3) at = d->kinds[k].at;
        used += d->kinds[k].kind == 4 ? 1 : 8;
    }
    if (at < 0 && used == d->size) return !memcmp(BYTES(a), BYTES(b), used * a->len);
    for (int64_t i = 0; i < a->len; i++) {
        char *p = ITEM(a, d, i), *q = ITEM(b, d, i);
        if (at < 0) {
            if (memcmp(p, q, used)) return 0;
            continue;
        }
        Obj *u = OBJ(*(int64_t *)(p + at)), *v = OBJ(*(int64_t *)(q + at));
        if (u != v) {
            if (u->len != v->len) return 0;
            if (u->len && (u->count != 1 || v->count != 1)) return rt_list_eq(x, y);
            if (memcmp(BYTES(u), BYTES(v), u->len * 8)) return 0;
        }
        if (memcmp(p, q, at) || memcmp(p + at + 8, q + at + 8, used - at - 8)) return 0;
    }
    return 1;
}
// Whether nobody can tell them apart. `==` can't say that of numbers: 1 / x is another one for each of the two zeros.
RT int64_t rt_list_same(int64_t x, int64_t y) {
    return (!script_steps() && x == y) || walk_lists(OBJ(x), OBJ(y), EXACT, 0, NULL);
}
#if defined(__wasm__) && defined(PIECES)
int64_t rt_hash_list(int64_t h, int64_t x);
#else
SAVED int64_t rt_hash_list(int64_t h, int64_t x) { return walk_lists(OBJ(x), NULL, h, 0, NULL); }
#endif
#ifdef HOSTED
int64_t jit_list_eq(int64_t x, int64_t y) { return same_list(OBJ(x), OBJ(y)) || walk_lists(OBJ(x), OBJ(y), 0, 1, NULL); }
int64_t jit_hash_list(int64_t h, int64_t x, int64_t *left) { return walk_lists(OBJ(x), NULL, h, 1, left); }
#endif

#ifndef NO_SORT
// Sorting works on pairs: a number that comes earlier for an item that comes earlier, and
// where the item was. Texts with the same first 8 bytes are compared in full.
typedef struct { uint64_t key; int64_t at; } Pair;

static uint64_t order_key(int64_t kind, int64_t x) {
    const uint64_t top = (uint64_t)1 << 63;
    if (IS_FLOAT(kind)) {
        double d = as_float(x);
        // NaN goes last, and both zeros are equal.
        return d != d ? ~(uint64_t)0 : d == 0 ? top : x < 0 ? ~(uint64_t)x : (uint64_t)x ^ top;
    }
    if (kind != 2) return (uint64_t)x ^ top;
    uint64_t key = 0;
    Obj *o = OBJ(x);
    for (int64_t i = 0; i < 8; i++) key = key << 8 | (i < o->len ? (uint8_t)BYTES(o)[i] : 0);
    return key;
}
static inline int pair_less(const Pair *a, const Pair *b, const int64_t *texts) {
    return a->key < b->key || (texts && a->key == b->key && rt_text_cmp(texts[a->at], texts[b->at]) < 0);
}
static void merge_sort(Pair *a, Pair *spare, int64_t n, const int64_t *texts) {
    for (int64_t s = 0; s < n; s += 16)
        for (int64_t i = s + 1; i < n && i < s + 16; i++) {
            Pair v = a[i];
            int64_t j = i;
            for (; j > s && pair_less(&v, &a[j - 1], texts); j--) a[j] = a[j - 1];
            a[j] = v;
        }
    Pair *from = a, *to = spare;
    for (int64_t w = 16; w < n; w *= 2) {
        for (int64_t s = 0; s < n; s += 2 * w) {
            int64_t m = s + w < n ? s + w : n, e = s + 2 * w < n ? s + 2 * w : n, i = s, j = m;
            for (int64_t k = s; k < e; k++)
                to[k] = i < m && (j >= e || !pair_less(&from[j], &from[i], texts)) ? from[i++] : from[j++];
        }
        Pair *t = from;
        from = to, to = t;
    }
    if (from != a) memcpy(a, from, n * sizeof *a);
}
// Sorts by one byte after another, from the last. Bytes that are the same everywhere cost
// nothing. `unit` is 2 for pairs, and 1 for keys alone.
static inline __attribute__((always_inline)) void radix_sort(uint64_t *a, uint64_t *spare, int64_t n, int unit) {
    static LOCAL int64_t count[8][256];
    memset(count, 0, sizeof count);
    for (int64_t i = 0; i < n; i++)
        for (int b = 0; b < 8; b++) count[b][a[i * unit] >> 8 * b & 255]++;
    uint64_t *from = a, *to = spare;
    for (int b = 0; b < 8; b++) {
        int64_t *c = count[b], sum = 0;
        if (c[a[0] >> 8 * b & 255] == n) continue;
        for (int i = 0; i < 256; i++) {
            int64_t k = c[i];
            c[i] = sum, sum += k;
        }
        for (int64_t i = 0; i < n; i++) {
            int64_t k = c[from[i * unit] >> 8 * b & 255]++;
            for (int u = 0; u < unit; u++) to[k * unit + u] = from[i * unit + u];
        }
        uint64_t *t = from;
        from = to, to = t;
    }
    if (from != a) memcpy(a, from, n * unit * 8);
}
enum { FEW = 256 };
// Puts the items in the order of their keys, a list of anything but lists. Items with equal
// keys stay in the order that they had. Uses up `x`, which can be the list of keys itself.
// Compiled code worked out the keys before. A runtime function that calls it, for a comparison say, has to put back `thread.call`.
RT int64_t rt_sort_by(int64_t x, int64_t desc, int64_t keys) {
    int64_t n = OBJ(x)->len;
    if (n < 2) return x;
    work(n);
    const Desc *d = (const Desc *)(uintptr_t)desc, *kd = OBJ(keys)->desc;
    int64_t kind = kd->kinds[0].kind;
    Obj *o = OBJ(x), *temp = rt_alloc(n * 2 * sizeof(Pair), NULL, 1);
    Pair *a = (Pair *)(temp + 1);
    for (int64_t i = 0; i < n; i++) a[i].key = order_key(kind, cell_get(ITEM(OBJ(keys), kd, i), kind)), a[i].at = i;
    if (kind == 2 || n < FEW) merge_sort(a, a + n, n, kind == 2 ? SLOTS(OBJ(keys)) : NULL);
    else radix_sort((uint64_t *)a, (uint64_t *)(a + n), n, 2);
    // Move unique items. Only a shared source needs another count of each nested value.
    Obj *out = rt_alloc(n * d->size, d, d->size);
    if (o->count != 1 && d->refs) {
        for (int64_t i = 0; i < n; i++) copy_items(out, o, d, a[i].at, 1);
    } else {
        out->len = n;
        if (d->size == 8) for (int64_t i = 0; i < n; i++) SLOTS(out)[i] = SLOTS(o)[a[i].at];
        else for (int64_t i = 0; i < n; i++) memcpy(ITEM(out, d, i), ITEM(o, d, a[i].at), d->size);
    }
    rt_put(temp);
    if (let_go(o)) rt_put(o);
    return VAL(out);
}
// Sorts a list of numbers or texts. Only the in-place radix sort needs a unique list.
RT int64_t rt_sort(int64_t x) {
    Obj *o = OBJ(x);
    int64_t n = o->len;
    if (n < 2) return x;
    if (o->desc->kinds[0].kind || n < FEW) return rt_sort_by(x, VAL(o->desc), x);
    work(n);
    x = rt_unique(x, VAL(o->desc));
    Obj *spare = rt_alloc(n * 8, NULL, 1);
    // Keep the same work charge, ownership and allocation limits even
    // when the signed keys are already in order.
    const int64_t *items = SLOTS(OBJ(x));
    // An append can put just the last item out of order.
    if (items[n - 2] <= items[n - 1]) {
        int64_t i = 1;
        while (i < n - 1 && items[i - 1] <= items[i]) i++;
        if (i == n - 1) {
            rt_put(spare);
            return x;
        }
    }
    uint64_t *a = (uint64_t *)SLOTS(OBJ(x));
    for (int64_t i = 0; i < n; i++) a[i] ^= (uint64_t)1 << 63;
    radix_sort(a, (uint64_t *)SLOTS(spare), n, 1);
    for (int64_t i = 0; i < n; i++) a[i] ^= (uint64_t)1 << 63;
    rt_put(spare);
    return x;
}
#endif

// ---- Numbers ----
//
// + - * / and sqrt give the same bits on every processor. The rest is written out here,
// after fdlibm's methods, so that it does too.

RT int64_t rt_to_int(double x) {
    if (x != x) return 0;
    if (x >= 9223372036854775807.0) return INT64_C(9223372036854775807);
    if (x <= -9223372036854775808.0) return -INT64_C(9223372036854775807) - 1;
    return (int64_t)x;
}
// What is left of x after taking y away as often as possible, which is always exact.
RT double rt_fmod(double x, double y) {
#ifdef __wasm__
    if (y == 0 || x - x != 0 || y != y) return __builtin_nan("");
    double a = __builtin_fabs(x), b = __builtin_fabs(y);
    while (a >= b) {
        double c = b;
        // The biggest b * 2^n that isn't above a.
        while (c + c <= a) c += c;
        a -= c;
    }
    return __builtin_copysign(a, x);
#else
    return fmod(x, y);
#endif
}
#ifndef NO_TRIG
static double kernel_sin(double x) {
    double z = x * x;
    return x + x * z * (-1.66666666666666324348e-01 + z * (8.33333333332248946124e-03 + z * (-1.98412698298579493134e-04
        + z * (2.75573137070700676789e-06 + z * (-2.50507602534068634195e-08 + z * 1.58969099521155010221e-10)))));
}
static double kernel_cos(double x) {
    double z = x * x;
    double r = z * z * (4.16666666666666019037e-02 + z * (-1.38888888888741095749e-03 + z * (2.48015872894767294178e-05
        + z * (-2.75573143513906633035e-07 + z * (2.08757232129817482790e-09 + z * -1.13596475577881948265e-11)))));
    double h = 0.5 * z, w = 1.0 - h;
    return w + ((1.0 - w - h) + r);
}
// For large angles, count quarter turns with enough bits to keep the fraction.
// These are the first 1152 bits of 2/pi, least significant word first.
static double large_angle(double x, int64_t *n) {
    static const uint32_t digits[] = {
        0x1f8d5d08, 0x6bfb5fb1, 0x8a5292ea, 0x3d0739f7, 0xebe5f17b, 0x7527bac7,
        0x9e5fea2d, 0x4f463f66, 0x27cb09b7, 0x6d367ecf, 0x5a0a6d1f, 0xef2f118b,
        0xde05980f, 0x1ff897ff, 0xbdf9283b, 0x9c845f8b, 0x835339f4, 0x3991d639,
        0xb45f7e41, 0xe99c7026, 0x2ebb4484, 0xe88235f5, 0xb129a73e, 0xfe1deb1c,
        0x09d1921c, 0x06492eea, 0x424dd2e0, 0xb7246e3a, 0xdebbc561, 0xfe5163ab,
        0x3c439041, 0xdb629599, 0xf534ddc0, 0xfc2757d1, 0x4e441529, 0xa2f9836e,
    };
    uint64_t bits = from_float(__builtin_fabs(x));
    int exponent = (int)(bits >> 52) - 1023;
    uint64_t m = (bits & 0xfffffffffffff) | 0x10000000000000;
    uint32_t product[38] = {0};
    for (int j = 0; j < 2; j++, m >>= 32) {
        uint64_t carry = 0;
        for (int i = 0; i < 36; i++) {
            carry += (uint64_t)digits[i] * (uint32_t)m + product[i + j];
            product[i + j] = (uint32_t)carry;
            carry >>= 32;
        }
        product[36 + j] = (uint32_t)carry;
    }
    // Keep two bits for the quadrant and 126 for the fraction. A whole turn wraps to zero.
    int shift = 1152 + 52 - exponent - 126, i = shift / 32, at = shift % 32;
    uint64_t word[2];
    for (int j = 0; j < 2; j++, i += 2) {
        word[j] = ((uint64_t)product[i + 1] << 32 | product[i]) >> at;
        if (at && i + 2 < 38) word[j] |= (uint64_t)product[i + 2] << (64 - at);
    }
    uint64_t low = word[0], high = word[1];
    if (x < 0) low = -low, high = ~high + !low;
    *n = (high + ((uint64_t)1 << 61)) >> 62;
    high = high << 2 | low >> 62, low <<= 2;
    int down = high >> 63;
    if (down) low = -low, high = ~high + !low;
    // Near a multiple of a quarter turn the first bits are zeros. No double comes so near that all are.
    int zeros = high ? __builtin_clzll(high) : low ? 64 + __builtin_clzll(low) : 0;
    if (zeros >= 64) high = low << (zeros - 64);
    else if (zeros) high = high << zeros | low >> (64 - zeros);
    // Multiply by pi/2 in two parts, so that it is rounded only at the end.
    double first = (double)(high >> 11), rest = (double)(high & 0x7ff) * 0x1p-11;
    double r = first * 0x1.921fb54442d18p0 + (rest * 0x1.921fb54442d18p0 + first * 0x1.1a62633145c07p-54);
    r *= as_float((int64_t)(1023 - 53 - zeros) << 52);
    return down ? -r : r;
}
// Brings x near zero by taking away quarter turns. Up to 2^22, k times the first part is exact.
static double quarter_turns(double x, int64_t *n) {
    if (__builtin_fabs(x) >= 0x1p22) return large_angle(x, n);
    double k = __builtin_floor(x * 6.36619772367581382433e-01 + 0.5);
    *n = rt_to_int(k);
    double r = x - k * 1.57079632673412561417e+00;
    double w = k * 6.07710050630396597660e-11;
    double y = r - w;
    w = k * 2.02226624879595063154e-21 - ((r - y) - w);
    return y - w;
}
RT double rt_sin(double x) {
    if (x == 0) return x;
    int64_t n;
    if (x - x != 0) return __builtin_nan("");
    double r = quarter_turns(x, &n);
    double v = n & 1 ? kernel_cos(r) : kernel_sin(r);
    return n & 2 ? -v : v;
}
RT double rt_cos(double x) {
    int64_t n;
    if (x - x != 0) return __builtin_nan("");
    double r = quarter_turns(x, &n);
    double v = n & 1 ? kernel_sin(r) : kernel_cos(r);
    return (n + 1) & 2 ? -v : v;
}
#endif
static double rt_atan(double x) {
    static const double hi[] = {4.63647609000806093515e-01, 7.85398163397448278999e-01, 9.82793723247329054082e-01, 1.57079632679489655800e+00};
    static const double lo[] = {2.26987774529616870924e-17, 3.06161699786838301793e-17, 1.39033110312309984516e-17, 6.12323399573676603587e-17};
    static const double c[] = {3.33333333333329318027e-01, -1.99999999998764832476e-01, 1.42857142725034663711e-01,
        -1.11111104054623557880e-01, 9.09088713343650656196e-02, -7.69187620504482999495e-02, 6.66107313738753120669e-02,
        -5.83357013379057348645e-02, 4.97687799461593236017e-02, -3.65315727442169155270e-02, 1.62858201153657823623e-02};
    double a = __builtin_fabs(x);
    int i = -1;
    if (a >= 0.4375) {
        if (a < 0.6875) i = 0, a = (2.0 * a - 1.0) / (2.0 + a);
        else if (a < 1.1875) i = 1, a = (a - 1.0) / (a + 1.0);
        else if (a < 2.4375) i = 2, a = (a - 1.5) / (1.0 + 1.5 * a);
        else i = 3, a = -1.0 / a;
    }
    double z = a * a, s = 0;
    for (int k = 10; k >= 0; k--) s = c[k] + z * s;
    s *= z;
    double r = i < 0 ? a - a * s : hi[i] - ((a * s - lo[i]) - a);
    return x < 0 ? -r : r;
}
RT double rt_atan2(double y, double x) {
    const double pi = 3.14159265358979311600e+00, tail = 1.2246467991473531772e-16;
    if (x != x || y != y) return __builtin_nan("");
    int back = __builtin_signbit(x), down = __builtin_signbit(y);
    double ax = __builtin_fabs(x), ay = __builtin_fabs(y), r;
    if (ay == 0) r = 0;
    else if (ax == 0) r = pi / 2;
    else if (ax == __builtin_inf()) r = ay == ax ? pi / 4 : 0;
    else if (ay == __builtin_inf()) r = pi / 2;
    else r = rt_atan(ay / ax);
    if (back) r = pi - (r - tail);
    return down ? -r : r;
}
#ifndef NO_POWERS
static double scale(double x, int k) {
    // 2^k in two steps, since one could leave the range of a Float.
    int a = k / 2, b = k - a;
    return x * as_float((int64_t)(a + 1023) << 52) * as_float((int64_t)(b + 1023) << 52);
}
RT double rt_exp(double x) {
    if (x != x) return x;
    if (x > 709.782712893383973096) return __builtin_inf();
    if (x < -745.13321910194110842) return 0;
    double k = __builtin_floor(x * 1.44269504088896338700e+00 + 0.5);
    double hi = x - k * 6.93147180369123816490e-01, lo = k * 1.90821492927058770002e-10;
    double r = hi - lo, t = r * r;
    double c = r - t * (1.66666666666666019037e-01 + t * (-2.77777777770155933842e-03 + t * (6.61375632143793436117e-05
        + t * (-1.65339022054652515390e-06 + t * 4.13813679705723846039e-08))));
    return scale(1.0 - ((lo - (r * c) / (2.0 - c)) - hi), (int)k);
}
RT double rt_ln(double x) {
    if (x != x || x < 0) return __builtin_nan("");
    if (x == 0) return -__builtin_inf();
    if (x == __builtin_inf()) return x;
    int k = 0;
    if (x < 2.2250738585072014e-308) x *= 18014398509481984.0, k = -54;
    int64_t bits = from_float(x);
    k += (int)(bits >> 52) - 1023;
    x = as_float((bits & 0xfffffffffffff) | (int64_t)1023 << 52);
    if (x > 1.4142135623730951) x *= 0.5, k++;
    double f = x - 1.0, s = f / (2.0 + f), z = s * s, h = 0.5 * f * f;
    double r = z * (6.666666666666735130e-01 + z * (3.999999999940941908e-01 + z * (2.857142874366239149e-01 + z * (2.222219843214978396e-01
        + z * (1.818357216161805012e-01 + z * (1.531383769920937332e-01 + z * 1.479819860510658591e-01))))));
    return k * 6.93147180369123816490e-01 - ((h - (s * (h + r) + k * 1.90821492927058770002e-10)) - f);
}
RT double rt_pow(double x, double y) {
    if (y == __builtin_floor(y) && __builtin_fabs(y) <= 1024) {
        int64_t n = (int64_t)__builtin_fabs(y);
        double r = 1, b = x;
        for (; n; n >>= 1, b *= b) if (n & 1) r *= b;
        // A negative power may still fit when the positive one overflows.
        if (y < 0 && __builtin_isinf(r)) return rt_pow(1 / x, -y);
        return y < 0 ? 1 / r : r;
    }
    if (y != y) return y;
    double a = __builtin_fabs(x);
    // Only a finite negative base with a finite fractional exponent has no real root.
    if (x < 0 && __builtin_isfinite(x) && __builtin_isfinite(y) && y != __builtin_floor(y)) return __builtin_nan("");
    double r = rt_exp(y * rt_ln(a));
    // From 2^53 on, every number is even.
    return __builtin_signbit(x) && __builtin_fabs(y) < 0x1p53 && y == __builtin_floor(y) && ((int64_t)y & 1) ? -r : r;
}
#endif
// A number from 0 up to 1 that looks random, and is always the same for the same n.
RT double rt_noise(int64_t n) { return ((uint64_t)rt_hash_int(0, n) >> 11) * 0x1p-53; }

#ifndef NO_MAPS
// ---- Maps ----
//
// A map is a list of keys in order and a list of their values. Equal maps look the same in
// memory whatever happened to them before, so comparing and hashing them needs nothing new.

// Where keys were found before. A position in here is only a guess, because the map may have
// changed or be another one, so it counts only if the key really is there. Keys are found
// in many maps at once, and small ones don't need this.
// Each thread has a table, and it takes that much of the thread's stack. Only an executable, which
// makes its own threads, can spend more on it.
#if defined(HOSTED) || defined(__wasm__)
#define GUESS_BITS 12
#else
#define GUESS_BITS 14
#endif
#define GUESSES (1 << GUESS_BITS)
#define GUESS_FROM 32
static LOCAL uint32_t guesses[GUESSES];
static inline uint32_t *guess(int64_t keys, uint64_t h) {
    h = (h ^ (uint64_t)keys >> 4) * 0x9e3779b97f4a7c15u;
    return &guesses[h >> (64 - GUESS_BITS)];
}
static inline uint64_t quick_hash(Obj *o) {
    const char *s = BYTES(o);
    uint64_t h = o->len, w = 0;
    int64_t i = 0;
    for (; i + 8 <= o->len; i += 8) {
        memcpy(&w, s + i, 8);
        h = (h ^ w) * 0xff51afd7ed558ccdu;
        h ^= h >> 32;
    }
    for (w = 0; i < o->len; i++) w = w << 8 | (uint8_t)s[i];
    h = (h ^ w) * 0xff51afd7ed558ccdu;
    return h ^ h >> 32;
}

// Where a key is, or -1 minus where it would go.
RT int64_t rt_find_int(int64_t keys, int64_t key) {
    int64_t *k = SLOTS(OBJ(keys)), a = 0, b = OBJ(keys)->len;
    if (b && OBJ(keys)->desc->size == 1) {
        const uint8_t *bytes = (const uint8_t *)k;
        while (a < b && bytes[a] < key) a++;
        return a < b && bytes[a] == key ? a : -1 - a;
    }
    if (b == 0 || k[b - 1] < key) return -1 - b;
#ifndef SKIP_DENSE_KEYS
    // The compiler keeps map keys in strictly increasing order. If the span
    // has exactly b positions there are no gaps. The upper end was checked
    // above. Unsigned subtraction also works across the full signed range.
    // Small maps usually hit in the guess table already.
    if (b > GUESSES && (uint64_t)k[b - 1] - (uint64_t)k[0] == (uint64_t)(b - 1))
        return key < k[0] ? -1 : key - k[0];
#endif
    uint32_t *g = b >= GUESS_FROM ? guess(keys, key) : NULL;
    if (g && *g < b && k[*g] == key) return *g;
    // The key isn't after the last one. Clang otherwise turns the selection
    // back into a branch on the key at each step of the binary search.
    const int64_t *at = k;
    for (int64_t n = b; n > 1;) {
        int64_t half = n >> 1;
#ifdef __clang__
        at = __builtin_unpredictable(at[half - 1] < key) ? at + half : at;
#else
        at = at[half - 1] < key ? at + half : at;
#endif
        n -= half;
    }
    a = at - k;
    if (k[a] != key) return -1 - a;
    if (g) *g = a;
    return a;
}
RT int64_t rt_find_text(int64_t keys, int64_t key) {
    int64_t *k = SLOTS(OBJ(keys)), a = 0, b = OBJ(keys)->len;
    uint32_t *g = NULL;
    // Two common words can share a bucket. For larger maps keep one full index.
    // Both halves can be stale, including after crossing the size limit.
    int pair = b <= 65536;
    if (b >= GUESS_FROM) {
        g = guess(keys, quick_hash(OBJ(key)));
        uint32_t first = pair ? *g & 65535 : *g;
        if (first < b && jit_text_eq(k[first], key)) return first;
        uint32_t second = *g >> 16;
        if (pair && second < b && jit_text_eq(k[second], key)) return second;
        // Keys that come in order go at the end.
        if (compare_text(k[b - 1], key) < 0) return -1 - b;
    }
    while (a < b) {
        int64_t m = (a + b) >> 1, c = compare_text(k[m], key);
        if (c == 0) {
            if (g) *g = pair ? (*g << 16) | (uint32_t)m : (uint32_t)m;
            return m;
        }
        if (c < 0) a = m + 1;
        else b = m;
    }
    return -1 - a;
}
RT int64_t rt_known(int64_t at, int64_t loc) {
    if (__builtin_expect(at < 0, 0)) rt_fail(KEY, loc);
    return at;
}
// Makes room for one item. Whoever calls this has to fill it.
RT int64_t rt_insert(int64_t x, int64_t d, int64_t i) {
    int64_t size = ((const Desc *)(uintptr_t)d)->size;
    moved_bytes((OBJ(x)->len - i) * size);
    x = rt_push(x, d);
    char *at = BYTES(OBJ(x)) + i * size;
    memmove(at + size, at, (OBJ(x)->len - 1 - i) * size);
    return x;
}
#endif

// ---- Several cores ----
//
// `rt_cores` does the rounds of a loop that don't depend on each other. It starts alone, and
// calls the helpers once it knows that the rest takes long enough. Whoever has time takes the
// next piece. Pieces are taken in order, so the failure in the earliest one is the failure
// that one core would have come to.

#if !defined(__wasm__) && (defined(JIT) || !defined(HOSTED))
#ifdef _WIN32
typedef SRWLOCK Lock;
typedef CONDITION_VARIABLE Bell;
#define LOCK_OPEN SRWLOCK_INIT
#define BELL_QUIET CONDITION_VARIABLE_INIT
static void lock(Lock *l) { AcquireSRWLockExclusive(l); }
static void unlock(Lock *l) { ReleaseSRWLockExclusive(l); }
static void wait_for(Bell *b, Lock *l) { SleepConditionVariableSRW(b, l, INFINITE, 0); }
static void ring(Bell *b) { WakeAllConditionVariable(b); }
#else
typedef pthread_mutex_t Lock;
typedef pthread_cond_t Bell;
#define LOCK_OPEN PTHREAD_MUTEX_INITIALIZER
#define BELL_QUIET PTHREAD_COND_INITIALIZER
static void lock(Lock *l) { pthread_mutex_lock(l); }
static void unlock(Lock *l) { pthread_mutex_unlock(l); }
static void wait_for(Bell *b, Lock *l) { pthread_cond_wait(b, l); }
static void ring(Bell *b) { pthread_cond_broadcast(b); }
#endif
#ifdef _WIN32
// Leaves room for what handles running out of stack.
static void add_alt_stack(void) {
    ULONG room = 64 * 1024;
    SetThreadStackGuarantee(&room);
}
#else
// Running out of stack needs another stack to handle the signal on, in each thread.
static void add_alt_stack(void) {
    static LOCAL int done;
    if (done) return;
    done = 1;
    stack_t old, new = {.ss_size = 64 * 1024};
    if (sigaltstack(NULL, &old) == 0 && !(old.ss_flags & SS_DISABLE)) return;
    new.ss_sp = malloc(new.ss_size);
    sigaltstack(&new, NULL);
}
#endif
#ifndef JIT
// A program that was built says that it ran out of stack, as `run` does. Without this the system would end it without a word. Only the
// first thread can run out: functions that call themselves never go to other cores.
STATE volatile int printing;
#define PRINTING(yes) (printing = (yes))
static COLD void stack_is_over(void) {
    // It can't have been in the middle of printing if it gets here, so the lines before this one aren't lost.
    if (!printing) fflush(stdout);
    const char *why = "ran out of stack, which often means that a function calls itself forever\n";
#ifdef _WIN32
    _write(2, why, (unsigned)strlen(why));
#else
    if (write(2, why, strlen(why)) < 0) _exit(1);
#endif
    _exit(1);
}
#ifdef _WIN32
static LONG WINAPI on_fault(EXCEPTION_POINTERS *e) {
    if (e->ExceptionRecord->ExceptionCode == EXCEPTION_STACK_OVERFLOW) stack_is_over();
    return EXCEPTION_CONTINUE_SEARCH;
}
static void watch_stack(void) {
    add_alt_stack();
    SetUnhandledExceptionFilter(on_fault);
}
#else
// Where the stack begins, from where it grows down, and how far it can.
STATE uintptr_t stack_top;
STATE uint64_t stack_size START((uint64_t)8 << 20);
static void on_fault(int sig, siginfo_t *info, void *context) {
    (void)context;
    uint64_t depth = stack_top - (uintptr_t)info->si_addr, near = 1 << 20;
    // This has to be about where the stack ends. Anything else is a mistake of ours, and the system should say so.
    if ((uintptr_t)info->si_addr < stack_top && depth > stack_size - stack_size / 4 && depth < stack_size + near) stack_is_over();
    signal(sig, SIG_DFL);
    raise(sig);
}
static void watch_stack(void) {
// The address sanitizer has its own way.
#ifndef CHECK_MEMORY
    stack_top = (uintptr_t)__builtin_frame_address(0);
    struct rlimit most;
    // A stack without a limit ends where something else is, and nobody knows where that will be.
    if (getrlimit(RLIMIT_STACK, &most) || most.rlim_cur == RLIM_INFINITY) return;
    stack_size = most.rlim_cur;
    add_alt_stack();
    struct sigaction sa;
    memset(&sa, 0, sizeof sa);
    sa.sa_sigaction = on_fault;
    sa.sa_flags = SA_ONSTACK | SA_SIGINFO;
    sigaction(SIGSEGV, &sa, NULL);
    sigaction(SIGBUS, &sa, NULL);
#endif
}
#endif
#endif
typedef union { int64_t i; double f; } Slot;
STATE LOCAL volatile int sharing START(0);
typedef void (*Rounds)(int64_t args, int64_t from, int64_t to);
enum { MAX_HELPERS = 63, SPIN = 4000 };

STATE Lock job_lock START(LOCK_OPEN);
STATE Bell job_ready START(BELL_QUIET), job_done START(BELL_QUIET);
#ifndef _WIN32
STATE pthread_t helpers[MAX_HELPERS];
#endif
STATE int helper_limit START(-1), helper_count, share_all, backwards;
STATE uint32_t left_out;
STATE struct {
    Rounds rounds;
    const Slot *args;
    Slot *sums;
    int64_t arg_count, sum_count, from, to, piece, counts;
    int alone;
    _Atomic(int64_t) failed_at;
    int code;
    int64_t loc, a, b;
    uintptr_t trap;
#ifdef JIT
    Trace trace;
#endif
    // Keep piece claims and arrivals off the line that idle helpers poll.
    _Alignas(64) _Atomic(uint64_t) next;
    _Alignas(64) _Atomic(int) busy;
    // Changes with each job. It is odd while helpers may still join.
    _Alignas(64) _Atomic(uint32_t) turn;
} job;

static int64_t nanoseconds(void) {
#ifdef _WIN32
    static int64_t each;
    LARGE_INTEGER t;
    if (!each) QueryPerformanceFrequency(&t), each = t.QuadPart;
    QueryPerformanceCounter(&t);
    return t.QuadPart / each * 1000000000 + t.QuadPart % each * 1000000000 / each;
#else
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return t.tv_sec * 1000000000 + t.tv_nsec;
#endif
}
static inline void pause_core(void) {
#ifdef __x86_64__
    __builtin_ia32_pause();
#elif defined(__aarch64__)
    __asm__("yield");
#endif
}
// Bounded counts fit by construction. Other sums have another slot
// recording how large their parts are, to decide whether to replay.
static void add_sums(Slot *to, const Slot *from, int64_t n, int64_t counts) {
    if (counts) {
        for (int64_t k = 0; k < n; k++) to[k].i += from[k].i;
        return;
    }
    for (int64_t k = 0; k < n; k += 2) {
        // Below 0 it's no size: -1 is for the largest number so far, and -2 for the smallest. 0 is nothing yet.
        double kind = from[k + 1].f;
        if (kind < 0) {
            if (to[k + 1].f == 0 || (kind == -1 ? from[k].i > to[k].i : from[k].i < to[k].i)) to[k] = from[k];
            to[k + 1].f = kind;
            continue;
        }
        to[k].i = (int64_t)((uint64_t)to[k].i + (uint64_t)from[k].i);
        to[k + 1].f += from[k + 1].f;
    }
}
// Windows needs to know that the stack is good again.
static void after_overflow(void) {
#ifdef _WIN32
    _resetstkoflw();
#endif
}
// A failure jumps past the code that takes the number back.
static inline void no_call(void) {
#ifdef JIT
    thread.call = 0;
#endif
}
// With `alone` the rounds make lists, in the heap of this thread.
static int try_rounds(Rounds rounds, Slot *args, int64_t from, int64_t to, int alone) {
#ifdef OWN
    Heap *const before = HEAP;
    if (alone) HEAP = &own;
#else
    (void)alone;
#endif
#ifdef JIT
    thread.trap_address = 0;
    rounds_frame = (uintptr_t)__builtin_frame_address(0);
    trace.count = 0;
#endif
    int code = JUMP_HERE(rounds_env);
    if (code == 0) {
        in_rounds = 1;
        rounds(VAL(args), from, to);
    } else no_call();
    in_rounds = 0;
#ifdef OWN
    if (alone) {
        HEAP = before;
#ifdef CHECK_MEMORY
        if (!code && own.live) fprintf(stderr, "%lld values were left in the memory of a core\n", (long long)own.live), _exit(99);
#endif
        // First give back what it took: `own_empty` forgets how much that was.
        if (code) own_done(), own_empty();
    }
#endif
    if (code == STACK) after_overflow();
    return code;
}
// An unbounded total tells the caller to replay the loop with its original sums.
static void replay(Slot *out, int64_t m) {
#ifdef JIT
    thread.trap_address = 0;
    trace.count = 0;
#endif
    for (int64_t k = 0; k < m; k += 2) out[k].i = 0, out[k + 1].f = HUGE_VAL;
}
// A timing sample can fail after a sum would already have overflowed. Only the
// original loop knows which came first. Never overwrite an outer jump target.
static int direct(Rounds rounds, Slot *args, int64_t n, int64_t m, int64_t from, int64_t to, int alone) {
    if (!m) {
        rounds(VAL(args), from, to);
        return 1;
    }
    if (!in_rounds) {
        int code = try_rounds(rounds, args, from, to, alone);
#ifdef OWN
        if (alone) own_done();
#endif
        if (!code) return 1;
        if (code == TIMEOUT) rt_fail(code, fail_loc);
    }
    replay(args + n, m);
    return 0;
}
static void share_job(void) {
    int64_t n = job.arg_count, m = job.sum_count;
    Slot args[n + m + 1], sums[m + 1];
    memcpy(args, job.args, n * sizeof *args);
    memset(sums, 0, sizeof sums);
    for (;;) {
        // An offset, because the place itself could go past the largest int.
        uint64_t offset = (job.next += job.piece) - job.piece;
        if (offset >= (uint64_t)(job.to - job.from)) break;
        int64_t from = job.from + (int64_t)offset;
        if (backwards) from = job.to - 1 - (int64_t)offset;
        if (from > job.failed_at) break;
        int code = try_rounds(job.rounds, args, from, job.to - from < job.piece ? job.to : from + job.piece, job.alone);
        if (code) {
            lock(&job_lock);
            if (from < job.failed_at) {
                job.failed_at = from;
                job.code = code, job.loc = fail_loc, job.a = fail_a, job.b = fail_b;
#ifdef JIT
                job.trap = thread.trap_address;
                job.trace = trace;
#endif
            }
            unlock(&job_lock);
            // Those before it are still to come.
            if (backwards) continue;
            break;
        }
        add_sums(sums, args + n, m, job.counts);
    }
    if (m) {
        lock(&job_lock);
        add_sums(job.sums, sums, m, job.counts);
        unlock(&job_lock);
    }
#ifdef OWN
    if (job.alone) own_done();
#endif
}
#if defined(JIT) && !defined(_WIN32)
// The signals that whoever starts the helpers lets through.
static sigset_t helper_signals;
#endif
static void *helper(void *unused) {
#ifdef JIT
    // macOS makes a thread's own variables when it first uses one, with malloc. A handler that comes in the middle of that, and uses one
    // too, would wait for the lock that its own thread holds, and macOS ends the program. So signals wait until they are there.
    add_alt_stack();
#ifndef _WIN32
    pthread_sigmask(SIG_SETMASK, &helper_signals, NULL);
#endif
#endif
    for (uint32_t seen = 0;;) {
        uint32_t turn = job.turn;
        for (int k = 0; k < SPIN && (turn == seen || !(turn & 1)); k++) {
            pause_core();
            turn = job.turn;
        }
        if (turn == seen || !(turn & 1)) {
            lock(&job_lock);
            while ((turn = job.turn) == seen || !(turn & 1)) wait_for(&job_ready, &job_lock);
            unlock(&job_lock);
        }
        // Announce before looking again. With sequentially consistent atomics,
        // either the caller sees us in busy or we see that it closed the job.
        // Never touch the arguments until the second look succeeds.
        job.busy++;
        if (job.turn == turn) {
            seen = turn;
            share_job();
        }
        if (--job.busy == 0 && !(job.turn & 1)) {
            lock(&job_lock);
            ring(&job_done);
            unlock(&job_lock);
        }
    }
    return unused;
}
#if defined(JIT) && !defined(_WIN32)
static void stop_helpers(void) {
    for (int i = 0; i < helper_count; i++) pthread_kill(helpers[i], SIGALRM);
}
#endif
#ifdef _WIN32
static DWORD WINAPI helper_thread(void *unused) { return helper(unused), 0; }
static int64_t core_count(void) {
    // The mask is 0 if the process has processors of several groups.
    DWORD_PTR allowed, all;
    if (GetProcessAffinityMask(GetCurrentProcess(), &allowed, &all) && allowed) return __builtin_popcountll(allowed);
    SYSTEM_INFO i;
    GetSystemInfo(&i);
    return i.dwNumberOfProcessors;
}
#else
// How many processors this process may use. macOS can't keep a process to some of them.
static int64_t core_count(void) {
#ifdef __linux__
    cpu_set_t allowed;
    if (sched_getaffinity(0, sizeof allowed, &allowed) == 0) return CPU_COUNT(&allowed);
#endif
    return sysconf(_SC_NPROCESSORS_ONLN);
}
#endif
static COLD void configure_helpers(void) {
    const char *most = getenv("MAX_CORES");
    int64_t n = most ? atoi(most) : core_count();
    helper_limit = n <= 1 ? 0 : n > MAX_HELPERS ? MAX_HELPERS : (int)n - 1;
#ifdef OWN
    share_room(helper_limit + 1);
#endif
    // The tests do this, with pieces of one round. Backwards, one thread does all of them from the last to the first. So rounds that need
    // what another one did are wrong each time, and not only when two cores happen to meet. A number behind it says which loops to leave out.
    const char *all = getenv("SHARE_ALL");
    share_all = all != NULL;
    backwards = all && strncmp(all, "backwards", 9) == 0;
    if (backwards) left_out = (uint32_t)atoi(all + 9) * 2654435761u + 1;
}
static COLD void start_helpers(void) {
#ifdef _WIN32
    while (helper_count < helper_limit) {
        HANDLE t = CreateThread(NULL, 8 << 20, helper_thread, NULL, STACK_SIZE_PARAM_IS_A_RESERVATION, NULL);
        if (!t) break;
        CloseHandle(t);
        helper_count++;
    }
#else
    pthread_attr_t attr;
    pthread_attr_init(&attr);
    pthread_attr_setstacksize(&attr, 8 << 20);
    pthread_attr_setdetachstate(&attr, PTHREAD_CREATE_DETACHED);
#ifdef JIT
    // A thread begins with the signals of the one that starts it. See `helper`.
    sigset_t wait;
    sigemptyset(&wait), sigaddset(&wait, SIGALRM), sigaddset(&wait, SIGPROF);
    pthread_sigmask(SIG_BLOCK, &wait, &helper_signals);
#endif
    while (helper_count < helper_limit && !pthread_create(&helpers[helper_count], &attr, helper, NULL)) helper_count++;
#ifdef JIT
    pthread_sigmask(SIG_SETMASK, &helper_signals, NULL);
#endif
    pthread_attr_destroy(&attr);
#endif
    helper_limit = helper_count;
}
static void share_calls(Rounds work, Slot *args, int64_t n);
// `how` is 1 for bounded counts, and 2 for rounds that make lists. Those have sums, so that they can start over. 4 is for a call, see below.
RT void rt_cores(int64_t f, int64_t at, int64_t n, int64_t m, int64_t from, int64_t to, int64_t how) {
    int64_t counts = how & 1;
    int alone = how >> 1;
    // A count can accompany stores. Never run such a loop twice.
    int64_t retry = counts ? 0 : m;
    Rounds rounds = (Rounds)(uintptr_t)f;
    Slot *args = (Slot *)(uintptr_t)at, sums[m + 1];
    if (helper_limit < 0) {
        go_away();
        configure_helpers();
        come_back();
    }
    if (how & 4) {
        share_calls(rounds, args, n);
        return;
    }
    // A loop in a loop is only shared if the outer one isn't, as with few rounds. So the tests leave out about every second one.
    if (backwards && !in_rounds && !alone && !m && ((left_out = left_out * 1103515245 + 12345) >> 16 & 1)) {
        rounds(VAL(args), from, to);
        return;
    }
    if (helper_limit == 0 || in_rounds) {
        // Only rounds that make lists themselves can have such a loop in them. This is then already in the heap of this thread, and
        // after a failure all of them start over.
        if (alone && in_rounds) rounds(VAL(args), from, to);
        else direct(rounds, args, n, retry, from, to, alone);
        return;
    }
    memset(sums, 0, sizeof sums);
    // Twice as many rounds each time, until that takes long enough to measure.
    int64_t piece = (to - from) / 256 + 1, start = nanoseconds(), first = from, took = 0;
    while (from < to && took < 4000 && !share_all) {
        int64_t end = to - from < piece ? to : from + piece;
        if (!direct(rounds, args, n, retry, from, end, alone)) return;
        add_sums(sums, args + n, m, counts);
        from = end;
        piece = piece > (to - from) / 2 ? to - from : piece * 2;
        took = nanoseconds() - start;
    }
    double each = share_all ? 1e5 : (double)took / (from - first), rest = each * (to - from);
    if (rest >= 40000 && !helper_count && !backwards) {
        go_away();
        start_helpers();
        come_back();
    }
    if (rest < 40000 || !helper_count && !backwards) {
        if (from < to) {
            if (!direct(rounds, args, n, retry, from, to, alone)) return;
            add_sums(sums, args + n, m, counts);
        }
    } else {
        // Pieces of at least 10 microseconds, and enough of them for the cores to end together.
        piece = (to - from) / (16 * (helper_count + 1)) + 1;
        if (piece * each < 10000) piece = (int64_t)(10000 / each) + 1;
        if (share_all) piece = 1;
        sharing = 1;
        lock(&job_lock);
        job.rounds = rounds, job.args = args, job.sums = sums, job.arg_count = n, job.sum_count = m, job.to = to, job.piece = piece;
        job.code = 0, job.counts = counts, job.alone = alone;
        job.from = from, job.next = 0;
        job.failed_at = INT64_MAX;
        job.turn++;
        ring(&job_ready);
        unlock(&job_lock);
        share_job();
        job.turn++;
        for (int k = 0; k < SPIN && job.busy; k++) pause_core();
        if (job.busy) {
            lock(&job_lock);
            while (job.busy) wait_for(&job_done, &job_lock);
            unlock(&job_lock);
        }
        sharing = 0;
        // With sums, the loop starts over on one core, which finds the failure again.
        if (job.code && (!retry || job.code == TIMEOUT)) {
            fail_a = job.a, fail_b = job.b;
#ifdef JIT
            thread.trap_address = job.trap;
            trace = job.trace;
#endif
            rt_fail(job.code, job.loc);
        }
        if (job.code) replay(sums, m);
    }
    memcpy(args + n, sums, m * sizeof *sums);
}
// A function that calls itself, and only computes something. `work` opens a call: the ones it makes go to the end of a row. Once there are
// enough, the cores do all that wait, and then the open ones get their results, from the last one back. Each has `n` arguments, its
// result, and where its own calls begin. After the arguments come the result of all and whether there is one. The caller does it alone otherwise.
enum { CALLS = 4096, ENOUGH_CALLS = 512 };
static void share_calls(Rounds work, Slot *args, int64_t n) {
    args[n].i = args[n + 1].i = 0;
    if (helper_limit == 0 || in_rounds) return;
    go_away();
    Slot *row = malloc((size_t)CALLS * (n + 2) * sizeof *row);
    come_back();
    if (!row) return;
    memcpy(row, args, n * sizeof *row);
    Slot head[5] = {{.i = VAL(row)}, {.i = 1}, {.i = 1}};
    int64_t open = 0;
    int code = 0;
    while (!code && open < head[2].i && head[2].i < ENOUGH_CALLS) {
        int64_t more = (ENOUGH_CALLS - head[2].i) / 8 + 1, wait = head[2].i - open;
        more = more < wait ? more : wait;
        code = try_rounds(work, head, open, open + more, 0);
        open += more;
    }
    int good = !code && head[2].i <= CALLS;
    if (good && open < head[2].i) {
        head[1].i = 0;
        rt_cores(VAL(work), VAL(head), 3, 2, open, head[2].i, 0);
        good = head[4].f == 0;
    }
    if (good) {
        head[1].i = 2;
        code = try_rounds(work, head, 0, open, 0);
        good = !code;
    }
    if (good) args[n] = row[n], args[n + 1].i = 1;
    go_away();
    free(row);
    come_back();
    if (code == TIMEOUT) rt_fail(code, fail_loc);
#ifdef JIT
    if (!good) thread.trap_address = 0, trace.count = 0;
#endif
}
#endif

// ---- The outside world ----
#if !defined(__wasm__) || !defined(PIECE)

#if defined(__wasm__) && defined(HOSTED)
double host_now(void);
double host_random(void);
void host_print(const char *s, int64_t len);
#elif defined(__wasm__)
#define HOST(name) __attribute__((import_module("env"), import_name(#name)))
HOST(now) double host_now(void);
HOST(random) double host_random(void);
HOST(print) void host_print(const char *s, int len);
HOST(tone) void host_tone(double from, double to, double seconds, double volume);
// Puts a picture or a text in the texture that the graphics card has, and says where it is.
// A text also has a size, in the game's units.
HOST(find_picture) void host_find_picture(const char *s, int len, double size, uint16_t *spot);
HOST(find_text) void host_find_text(const char *s, int len, double size, uint16_t *spot, float *width_height);
HOST(frame) void host_frame(const void *shapes, int count, int background);

// What a game draws collects here, and the whole frame goes to the graphics card at once.
// The page's code knows this layout.
typedef struct { float x, y, w, h, turn, a, b; uint32_t color; uint16_t spot[4]; uint32_t kind; float unused; } Shape;
enum { RECT, CIRCLE, PIE, LINE, PICTURE, TEXT };
static Obj *shapes;
static uint32_t background;
// Where pictures were found, for names that are written in the code.
static struct { int64_t name; uint32_t size; uint16_t spot[4]; } known[64];

__attribute__((export_name("forget"))) void web_forget(void) { memset(known, 0, sizeof known); }

static inline Shape *shape(int kind, double x, double y, double w, double h, int64_t color) {
    if (__builtin_expect(!shapes || shapes->len == shapes->cap / (int64_t)sizeof(Shape), 0)) {
        Obj *new = rt_alloc((shapes ? shapes->len * 2 : 1024) * sizeof(Shape), NULL, 1);
        first.live--;
        new->len = 0;
        if (shapes) {
            memcpy(BYTES(new), BYTES(shapes), (new->len = shapes->len) * sizeof(Shape));
            rt_put(shapes);
            first.live++;
        }
        shapes = new;
    }
    Shape *s = (Shape *)BYTES(shapes) + shapes->len++;
    s->x = x, s->y = y, s->w = w, s->h = h, s->turn = 0, s->a = 0, s->b = 0, s->color = color, s->kind = kind;
    return s;
}
RT void rt_clear(int64_t c) {
    // Nothing before this can be seen, if the color is solid.
    if ((uint32_t)c >> 24) shape(RECT, 0, 0, 1e6, 1e6, c);
    else if (shapes) shapes->len = 0;
    if (!((uint32_t)c >> 24)) background = c;
}
RT void rt_rect(double x, double y, double w, double h, int64_t c) { shape(RECT, x + w / 2, y + h / 2, w < 0 ? -w : w, h < 0 ? -h : h, c); }
RT void rt_circle(double x, double y, double r, int64_t c) { if (r > 0) shape(CIRCLE, x, y, 2 * r, 2 * r, c); }
RT void rt_pie(double x, double y, double r, double from, double to, int64_t c) {
    if (r <= 0) return;
    const double round = 6.283185307179586;
    double turn = to - from;
    if (turn >= round || turn <= -round) return rt_circle(x, y, r, c);
    if (turn < 0) turn += round;
    Shape *s = shape(PIE, x, y, 2 * r, 2 * r, c);
    // The slice is the same on both sides of the turned x axis.
    s->turn = from + turn / 2, s->a = turn / 2;
}
RT void rt_line(double ax, double ay, double bx, double by, double w, int64_t c) {
    double dx = bx - ax, dy = by - ay;
    Shape *s = shape(LINE, (ax + bx) / 2, (ay + by) / 2, __builtin_sqrt(dx * dx + dy * dy) + w, w, c);
    s->turn = rt_atan2(dy, dx);
}
RT void rt_picture(int64_t name, double x, double y, double w, double h, double turn) {
    Shape *s = shape(PICTURE, x, y, w, h, 0);
    s->turn = turn;
    // Sizes in steps of a power of two, so that a picture that grows isn't made again each time.
    double most = w > h ? w : h;
    uint32_t size = 8;
    while (size < most && size < 4096) size *= 2;
    Obj *o = OBJ(name);
    int k = (name >> 4 ^ size) & 63;
    if (known[k].name != name || known[k].size != size) {
        host_find_picture(BYTES(o), o->len, size, s->spot);
        if (o->count >= 0) return;
        known[k].name = name, known[k].size = size;
        memcpy(known[k].spot, s->spot, sizeof s->spot);
    }
    memcpy(s->spot, known[k].spot, sizeof s->spot);
}
RT void rt_label(double x, double y, double size, int64_t c, int64_t text) {
    Obj *o = OBJ(text);
    if (o->len == 0 || !(size > 0)) return;
    Shape *s = shape(TEXT, x, y, 0, 0, c);
    host_find_text(BYTES(o), o->len, size, s->spot, &s->w);
}

#ifdef PAGE
// ---- Pages ----
//
// After each event, the page's new Html is compared with the last one, and what differs becomes a
// list of numbers and one long text, which the page's code turns into changes to the page. The
// texts go over together, since taking them over one at a time is what costs the most.

HOST(page) void host_page(const int *ops, int count, const char *text, int bytes);

// How lists hold `Html` and `HtmlPart`. The compiler checks that it is so.
typedef struct { int64_t template, key, parts; } Html;
typedef struct { int64_t words, digits, nodes, on; uint8_t kind; } Part;
enum { NOTHING, WORDS, DIGITS, SWITCH, NODES, ON, CHANGED_NODES };

// Memory that only grows, and is used again each time.
typedef struct { char *at; size_t used, room; } Pile;
static Pile ops, said;
static inline void *pile_more(Pile *p, size_t n) {
    if (__builtin_expect(p->used + n > p->room, 0)) {
        Obj *new = rt_alloc((p->used + n) * 2 + 4096, NULL, 1);
        memcpy(BYTES(new), p->at, p->used);
        if (p->at) rt_put((Obj *)p->at - 1);
        p->at = BYTES(new), p->room = new->cap;
    }
    void *at = p->at + p->used;
    p->used += n;
    return at;
}
static inline void op(int64_t n) { *(int *)pile_more(&ops, 4) = (int)n; }
static void say(int64_t text) {
    Obj *o = OBJ(text);
    const uint8_t *from = (const uint8_t *)BYTES(o);
    uint8_t *to = pile_more(&said, o->len);
    // JavaScript counts in units of 16 bits.
    int64_t units = 0;
    for (int64_t i = 0; i < o->len; i++) {
        to[i] = from[i];
        units += (from[i] >> 6 != 2) + (from[i] >= 0xf0);
    }
    op(units);
}

static void make_nodes(int64_t list);
static void make_part(const Part *p) {
    op(p->kind);
    switch (p->kind) {
    case WORDS: say(p->words); break;
    case DIGITS: op(p->digits), op(p->digits >> 32); break;
    case SWITCH: op(p->digits); break;
    case NODES: make_nodes(p->nodes); break;
    }
}
static void make_html(const Html *h) {
    op(h->template);
    Obj *parts = OBJ(h->parts);
    for (int64_t i = 0; i < parts->len; i++) make_part((Part *)BYTES(parts) + i);
}
static void make_nodes(int64_t list) {
    Obj *o = OBJ(list);
    op(o->len);
    for (int64_t i = 0; i < o->len; i++) make_html((Html *)BYTES(o) + i);
}

// Whether an element can stay and only change. The same template has one address.
static inline int same_place(const Html *a, const Html *b) { return a->template == b->template && a->key == b->key; }

static int change_nodes(int64_t old, int64_t new);
// Writes what is different in an element: for each part its number, counted from 1, and what
// it is now, and then a 0. Writes nothing if nothing is.
static int change_html(const Html *a, const Html *b) {
    if (a->parts == b->parts) return 0;
    Obj *x = OBJ(a->parts), *y = OBJ(b->parts);
    size_t before = ops.used;
    for (int64_t i = 0; i < y->len; i++) {
        const Part *p = (Part *)BYTES(x) + i, *q = (Part *)BYTES(y) + i;
        if (p->kind == q->kind) {
            if (p->kind == NOTHING || p->kind == ON) continue;
            if (p->kind == WORDS && rt_text_eq(p->words, q->words)) continue;
            if ((p->kind == DIGITS || p->kind == SWITCH) && p->digits == q->digits) continue;
            if (p->kind == NODES) {
                size_t here = ops.used;
                op(i + 1);
                op(CHANGED_NODES);
                if (!change_nodes(p->nodes, q->nodes)) ops.used = here;
                continue;
            }
        }
        op(i + 1);
        make_part(q);
    }
    if (ops.used == before) return 0;
    op(0);
    return 1;
}
static inline uint32_t place_hash(const Html *h) {
    uint64_t x = ((uint64_t)h->key ^ (uint64_t)h->template << 40) * 0x9e3779b97f4a7c15;
    return x >> 32;
}
static int *numbers(int64_t n) { return (int *)BYTES(rt_alloc(n * 4 + 4, NULL, 1)); }
static void numbers_done(int *p) { rt_put((Obj *)p - 1); }

// Finds for each of the n new elements the old one that it was, or -1.
static void find_places(const Html *a, int64_t m, const Html *b, int64_t n, int *from) {
    int64_t size = 4;
    while (size < 2 * m) size *= 2;
    int *first = numbers(size), *next = numbers(m);
    for (int64_t i = 0; i < size; i++) first[i] = -1;
    for (int64_t i = m; i-- > 0;) {
        int *f = &first[place_hash(a + i) & (size - 1)];
        next[i] = *f, *f = (int)i;
    }
    for (int64_t j = 0; j < n; j++) {
        int *f = &first[place_hash(b + j) & (size - 1)];
        while (*f >= 0 && !same_place(a + *f, b + j)) f = &next[*f];
        from[j] = *f;
        // Each old element is only used once.
        if (*f >= 0) *f = next[*f];
    }
    numbers_done(first), numbers_done(next);
}
// Marks as few elements as possible as moved, by adding `MOVED`. The others are the longest run
// of old elements that is in the same order as before.
#define MOVED (1 << 30)
static void mark_moved(int *from, int64_t n) {
    int64_t last = -1;
    int sorted = 1;
    for (int64_t j = 0; j < n; j++)
        if (from[j] >= 0) sorted &= from[j] > last, last = from[j];
    if (sorted) return;
    int *ends = numbers(n), *before = numbers(n), len = 0;
    for (int64_t j = 0; j < n; j++) {
        if (from[j] < 0) continue;
        int low = 0, high = len;
        while (low < high) {
            int mid = (low + high) / 2;
            if (from[ends[mid]] < from[j]) low = mid + 1; else high = mid;
        }
        before[j] = low ? ends[low - 1] : -1;
        ends[low] = (int)j;
        if (low == len) len++;
    }
    int keep = len ? ends[len - 1] : -1;
    for (int64_t j = n; j-- > 0;) {
        if (j == keep) keep = before[j];
        else if (from[j] >= 0) from[j] |= MOVED;
    }
    numbers_done(ends), numbers_done(before);
}
// Writes whether elements come, go or move, and if so where, how many old ones that is about, how
// many new ones there are, and for each of those the old one that it was, or -1 and the element.
// After that come the changes in elements that stay, with their number from 1 on, and a 0.
static int change_nodes(int64_t old, int64_t new) {
    if (old == new) return 0;
    const Html *a = (Html *)BYTES(OBJ(old)), *b = (Html *)BYTES(OBJ(new));
    int64_t m = OBJ(old)->len, n = OBJ(new)->len, start = 0, end = 0;
    while (start < m && start < n && same_place(a + start, b + start)) start++;
    while (end < m - start && end < n - start && same_place(a + m - 1 - end, b + n - 1 - end)) end++;
    int64_t gone = m - start - end, come = n - start - end;
    int moves = gone || come, *from = NULL;
    size_t before = ops.used;
    op(moves);
    if (moves) {
        op(start), op(gone), op(come);
        from = numbers(come);
        if (gone && come) {
            find_places(a + start, gone, b + start, come, from);
            mark_moved(from, come);
        } else for (int64_t j = 0; j < come; j++) from[j] = -1;
        for (int64_t j = 0; j < come; j++) {
            op(from[j]);
            if (from[j] < 0) make_html(b + start + j);
        }
    }
    size_t changes = ops.used;
    for (int64_t j = 0; j < n; j++) {
        int64_t i = j < start ? j : j >= n - end ? j - n + m : from[j - start] < 0 ? -1 : start + (from[j - start] & ~MOVED);
        if (i < 0) continue;
        size_t here = ops.used;
        op(j + 1);
        if (!change_html(a + i, b + j)) ops.used = here;
    }
    if (from) numbers_done(from);
    if (!moves && ops.used == changes) {
        ops.used = before;
        return 0;
    }
    op(0);
    return 1;
}

// What a component gave for which arguments, in the order of the calls: for the page that is there
// now, and for the one that is being made. A component is only called when it isn't in here.
// `next` is where the next call's arguments probably are, and `lost` is where they were when
// this last didn't find any. `looks` limits how many others it looks at.
typedef struct { Pile old, new; int64_t next, lost, looks; } Memo;
// The place to try for the k-th time, or -1 for none.
static inline int64_t memo_place(Memo *m, int k, int64_t n) {
    int64_t i = k == 0 ? m->next : k == 1 ? m->lost : k == 2 ? m->next + 1 : k == 3 ? m->next - 1 : m->next + k - 2;
    if (k > 3 && (m->looks-- <= 0 || i >= n)) return -1;
    return i < 0 || i >= n ? n : i;
}

static Html page;
// Makes the page what `new` says.
static void show_page(Html new) {
    ops.used = said.used = 0;
    if (!page.template || !same_place(&page, &new)) op(1), make_html(&new);
    else if (op(2), !change_html(&page, &new)) ops.used = 0;
    if (page.template) rt_release(page.template), rt_release(page.parts);
    page = new;
    host_page((const int *)ops.at, ops.used / 4, said.at, said.used);
}
// Writes all of the page again, so that a test can compare the changed page with a new one.
__attribute__((export_name("whole"))) void web_whole(void) {
    ops.used = said.used = 0;
    op(1), make_html(&page);
    host_page((const int *)ops.at, ops.used / 4, said.at, said.used);
}
// The handlers at a place in the page: the number of a part, and as long as there is more, the
// number of an element in there, and of a part of that.
static int64_t find_handlers(const int *path, int n) {
    const Html *h = &page;
    for (int i = 0;; i += 2) {
        const Part *p = (Part *)BYTES(OBJ(h->parts)) + path[i];
        if (i + 1 >= n) return p->on;
        h = (Html *)BYTES(OBJ(p->nodes)) + path[i + 1];
    }
}
// Where the page's code writes such a path, and the texts of an event after it.
static Pile given;
__attribute__((export_name("room"))) void *web_room(int bytes) {
    given.used = 0;
    return pile_more(&given, bytes);
}
#endif
#endif
// A recorded start and its native replay draw the same integers, even above
// the precision of a JavaScript number. A zero seed is valid too.
static inline int64_t random_from(uint64_t *state, int64_t n) {
    *state += 0x9e3779b97f4a7c15;
    return n > 0 ? (uint64_t)rt_hash_int(0, *state) % n : 0;
}
#ifdef __wasm__
#if !defined(HOSTED) && !defined(PAGE)
static int starting;
static uint64_t start_seed;
__attribute__((export_name("starting"))) void web_starting(int on, uint32_t game) {
    starting = on;
    start_seed = game ^ 0x5bd1e995;
}
#endif
RT int64_t rt_now(void) { return (int64_t)host_now(); }
RT void rt_sleep(int64_t ms) { (void)ms; }
RT int64_t rt_random(int64_t n) {
#if !defined(HOSTED) && !defined(PAGE)
    if (starting) return random_from(&start_seed, n);
#endif
    return n > 0 ? (int64_t)(host_random() * n) : 0;
}
RT void rt_print(int64_t s) { host_print(BYTES(OBJ(s)), OBJ(s)->len); }
#ifndef HOSTED
RT void rt_tone(double from, double to, double seconds, double volume) { host_tone(from, to, seconds, volume); }
#endif
RT int64_t rt_read_file(int64_t p, int64_t loc) { (void)p; rt_fail(IO, loc); }
RT void rt_write_file(int64_t p, int64_t s, int64_t loc) { (void)p, (void)s; rt_fail(IO, loc); }
RT int64_t rt_file_exists(int64_t p, int64_t loc) { (void)p, (void)loc; return 0; }
RT int64_t rt_text_file(int64_t p, int64_t loc) { (void)p, (void)loc; return 0; }
RT int64_t rt_read_line(int64_t loc) { (void)loc; return VAL(&rt_empty); }
RT int64_t rt_read_input(int64_t loc) { (void)loc; return VAL(&rt_empty); }
RT int64_t rt_args(int64_t loc, int64_t d) { (void)loc, (void)d; return VAL(&rt_empty); }
RT int64_t rt_list_files(int64_t p, int64_t loc, int64_t d) { (void)p, (void)d; rt_fail(IO, loc); }
RT void rt_print_error(int64_t s) { rt_print(s); }
#else
#ifndef PRINTING
#define PRINTING(yes) ((void)0)
#endif
STATE int arg_count;
STATE char **arg_list;
STATE LOCAL uint64_t seed;
STATE LOCAL int seeded;
#ifdef JIT
// One entry for each effect: whether it is faked, and the fake's state.
static int fake[8];
static int64_t fake_state[8];
// The fake files: a list of path, content, path, content.
static int64_t fake_files[2 * 256];
static int fake_file_count;
#define FAKED(e) (fake[e])
#else
#define FAKED(e) 0
#define fake_state ((int64_t[8]){0})
#endif

#ifdef _WIN32
static int64_t real_now(void) {
    FILETIME t;
    GetSystemTimeAsFileTime(&t);
    return (int64_t)(((uint64_t)t.dwHighDateTime << 32 | t.dwLowDateTime) / 10000) - INT64_C(11644473600000);
}
static void wait_ms(int64_t ms) {
    for (; ms > 0; ms -= 1 << 30) Sleep(ms < 1 << 30 ? (DWORD)ms : 1 << 30);
}
static int64_t process_id(void) { return GetCurrentProcessId(); }
// Paths are UTF-8 in the language.
static const wchar_t *wide(const char *path) {
    static LOCAL wchar_t b[4100];
    if (!MultiByteToWideChar(CP_UTF8, 0, path, -1, b, 4096)) b[0] = 0;
    return b;
}
static FILE *open_file(const char *path, const char *how) { return _wfopen(wide(path), *how == 'r' ? L"rb" : L"wb"); }
static int exists(const char *path) { return GetFileAttributesW(wide(path)) != INVALID_FILE_ATTRIBUTES; }
#else
static int64_t real_now(void) {
    struct timespec t;
    clock_gettime(CLOCK_REALTIME, &t);
    return t.tv_sec * 1000 + t.tv_nsec / 1000000;
}
static void wait_ms(int64_t ms) {
    struct timespec t = {ms / 1000, ms % 1000 * 1000000};
    while (nanosleep(&t, &t) && errno == EINTR) {}
}
static int64_t process_id(void) { return getpid(); }
static FILE *open_file(const char *path, const char *how) { return fopen(path, how); }
static int exists(const char *path) { return access(path, F_OK) == 0; }
#endif
RT int64_t rt_now(void) { return FAKED(0) ? fake_state[0] : real_now(); }
// On a fake clock this moves time forward and returns at once.
// Every place that writes the buffer out goes through here, so that no failure is lost and errno is still the one of the write.
#if !defined(HOSTED) || defined(JIT)
static COLD _Noreturn void unwritten(void) {
    int error = errno;
    int closed = error == EPIPE;
#ifdef _WIN32
    // The CRT maps ERROR_BROKEN_PIPE to EPIPE, but ERROR_NO_DATA to EINVAL.
    if (error == EINVAL && _doserrno == ERROR_NO_DATA) closed = 1;
#endif
    if (!closed) fprintf(stderr, "could not write the output: %s\n", strerror(error));
    _Exit(1);
}
static void write_out(void) {
    if ((fflush(stdout) || ferror(stdout)) && HEAP == &first) unwritten();
}
#else
static void write_out(void) { fflush(stdout); }
#endif
RT void rt_sleep(int64_t ms) {
    if (ms < 0) ms = 0;
    if (FAKED(0)) {
        if (__builtin_add_overflow(fake_state[0], ms, &fake_state[0])) fake_state[0] = INT64_MAX;
        return;
    }
    go_away();
    write_out();
    come_back();
    wait_ms(ms);
}
// A number from 0 up to but not including n, or 0 if n isn't positive.
RT int64_t rt_random(int64_t n) {
    if (!seeded) {
        // Two threads can start at the same moment.
        seed = real_now() * 1000003 ^ process_id() ^ (uint64_t)(uintptr_t)&seed << 20;
        seeded = 1;
    }
    return random_from(&seed, n);
}
// C on Windows turns each new line into two characters, also one inside of a text. A program prints the same everywhere.
#ifdef _WIN32
static void as_it_is(FILE *f) {
    static char done[2];
    if (done[f == stderr]) return;
    fflush(f);
    _setmode(_fileno(f), _O_BINARY);
    done[f == stderr] = 1;
}
#else
#define as_it_is(f) ((void)0)
#endif
#ifdef JIT
static int sample_output(int64_t s);
#endif
RT void rt_print(int64_t s) {
#ifdef JIT
    if (sample_output(s)) return;
#endif
    if (FAKED(3)) return;
    go_away();
    PRINTING(1);
    as_it_is(stdout);
    int failed = fwrite(BYTES(OBJ(s)), 1, OBJ(s)->len, stdout) != (size_t)OBJ(s)->len;
    // A second write could replace the error from the first.
    if (!failed) failed = putchar('\n') == EOF;
    // A closed pipe ends the command once the buffer is full, even if the program goes on forever.
    // Writing out every line would take several times as long. A Rust host owns its streams and decides when to stop.
#if !defined(HOSTED) || defined(JIT)
    if (failed && HEAP == &first) unwritten();
#else
    (void)failed;
#endif
    PRINTING(0);
    come_back();
}
RT void rt_print_error(int64_t s) {
    if (FAKED(3)) return;
    go_away();
    PRINTING(1);
    write_out();
    as_it_is(stderr);
    fwrite(BYTES(OBJ(s)), 1, OBJ(s)->len, stderr);
    fputc('\n', stderr);
#if !defined(HOSTED) || defined(JIT)
    if (HEAP == &first && ferror(stderr)) _Exit(1);
#endif
    PRINTING(0);
    come_back();
}
// Where the first byte is that can't be in a text, which is always UTF-8, or -1.
static int64_t wrong_byte(const char *s, int64_t len) {
    const uint8_t *p = (const uint8_t *)s;
    for (int64_t i = 0; i < len;) {
        uint64_t eight;
        if (len - i >= 8 && (memcpy(&eight, p + i, 8), !(eight & 0x8080808080808080))) { i += 8; continue; }
        int c = p[i];
        if (c < 0x80) { i++; continue; }
        int n = c >= 0xc2 && c < 0xe0 ? 2 : c >= 0xe0 && c < 0xf0 ? 3 : c >= 0xf0 && c < 0xf5 ? 4 : 0;
        if (!n || len - i < n) return i;
        // Each character has one way to be written, and halves of a pair are none.
        int low = c == 0xe0 ? 0xa0 : c == 0xf0 ? 0x90 : 0x80, high = c == 0xed ? 0x9f : c == 0xf4 ? 0x8f : 0xbf;
        if (p[i + 1] < low || p[i + 1] > high) return i;
        for (int k = 2; k < n; k++) if (p[i + k] >> 6 != 2) return i;
        i += n;
    }
    return -1;
}
// Stops if something from outside isn't text, because every function for texts relies on that.
static void check_text(const char *what, const char *s, int64_t len, int64_t loc) {
    int64_t at = wrong_byte(s, len), line = 1;
    if (at < 0) return;
    for (int64_t i = 0; i < at; i++) line += s[i] == '\n';
    char *to = put_text(put_int(put_text(put_text(not_text, what), " isn't text: byte "), at + 1), ", in line ");
    put_text(put_int(to, line), ", isn't UTF-8");
    rt_fail(NOT_TEXT, loc);
}
static int64_t read_stream(FILE *f, int one_line) {
    Obj *o = text_new(one_line ? 128 : 4000);
    o->len = 0;
    for (;;) {
        if (one_line) {
            // Keep the newline so even a blank line differs from EOF. A zero byte is text too.
            int c = getc(f);
            if (c == EOF) return VAL(o);
            BYTES(o)[o->len++] = (char)c;
            if (c == '\n') return VAL(o);
        } else {
            size_t n = fread(BYTES(o) + o->len, 1, o->cap - o->len, f);
            o->len += n;
            if (n == 0) return VAL(o);
        }
        if (o->len == o->cap) {
            Obj *b = text_new(o->cap * 2);
            b->len = o->len;
            memcpy(BYTES(b), BYTES(o), o->len);
            rt_put(o);
            o = b;
        }
    }
}
static int64_t read_input(int64_t loc, int one_line) {
    if (FAKED(3)) return VAL(&rt_empty);
    go_away();
#ifdef _WIN32
    // Otherwise byte 26 is the end.
    _setmode(_fileno(stdin), _O_BINARY);
#endif
    // A client connected by a pipe may be waiting for our reply.
    if (one_line) {
        PRINTING(1);
        write_out();
        PRINTING(0);
    }
    int64_t s = read_stream(stdin, one_line);
    int bad = ferror(stdin);
    come_back();
    if (bad) rt_fail(INPUT_ERROR, loc);
    check_text("the input", BYTES(OBJ(s)), OBJ(s)->len, loc);
#ifdef _WIN32
    // Lines end the same way on every computer.
    char *b = BYTES(OBJ(s));
    int64_t n = 0, len = OBJ(s)->len;
    for (int64_t i = 0; i < len; i++)
        if (b[i] != '\r' || i + 1 == len || b[i + 1] != '\n') b[n++] = b[i];
    OBJ(s)->len = n;
#endif
    return s;
}
RT int64_t rt_read_input(int64_t loc) { return read_input(loc, 0); }
RT int64_t rt_read_line(int64_t loc) { return read_input(loc, 1); }
#if defined(_WIN32) && !defined(JIT) && !defined(HOSTED)
#define WIDE_ARGS
#endif
RT int64_t rt_args(int64_t loc, int64_t d) {
    if (FAKED(3)) return VAL(&rt_empty);
    int count = arg_count;
#ifdef WIDE_ARGS
    // What `main` gets there has only the characters of the computer's language.
    wchar_t **wides = CommandLineToArgvW(GetCommandLineW(), &count);
    if (!wides) rt_fail(MEMORY, loc);
    count--;
#endif
    int64_t l = rt_list(d, count);
    for (int i = 0; i < count; i++) {
        char what[40];
        put_int(put_text(what, "argument "), i + 1);
#ifdef WIDE_ARGS
        // It fails for half of a pair, which is no character.
        int size = WideCharToMultiByte(CP_UTF8, WC_ERR_INVALID_CHARS, wides[i + 1], -1, NULL, 0, NULL, NULL);
        if (!size) put_text(put_text(not_text, what), " isn't text"), rt_fail(NOT_TEXT, loc);
        char *s = malloc(size);
        WideCharToMultiByte(CP_UTF8, 0, wides[i + 1], -1, s, size, NULL, NULL);
        SLOTS(OBJ(l))[i] = text_from(s, size - 1);
        free(s);
#else
        const char *s = arg_list[i];
        check_text(what, s, strlen(s), loc);
        SLOTS(OBJ(l))[i] = text_from(s, strlen(s));
#endif
    }
#ifdef WIDE_ARGS
    LocalFree(wides);
#endif
    return l;
}
// A zero byte would end the path early in the system call. Refuse it in fake files too.
static void check_path(int64_t p, int64_t loc) {
    if (memchr(BYTES(OBJ(p)), 0, OBJ(p)->len)) rt_fail(IO, loc);
}
static const char *path_of(int64_t p, int64_t loc) {
    static LOCAL char b[4096];
    if (OBJ(p)->len >= (int64_t)sizeof b) rt_fail(IO, loc);
    memcpy(b, BYTES(OBJ(p)), OBJ(p)->len);
    b[OBJ(p)->len] = 0;
    return b;
}
#ifdef JIT
static int64_t *fake_file(int64_t p) {
    for (int i = 0; i < fake_file_count; i++)
        if (rt_text_eq(fake_files[2 * i], p)) return &fake_files[2 * i + 1];
    return NULL;
}
#endif
RT int64_t rt_read_file(int64_t p, int64_t loc) {
    check_path(p, loc);
#ifdef JIT
    if (FAKED(2)) {
        int64_t *f = fake_file(p);
        if (!f) rt_fail(IO, loc);
        rt_retain(*f);
        return *f;
    }
#endif
    go_away();
    FILE *f = open_file(path_of(p, loc), "rb");
    if (!f) rt_fail(IO, loc);
    int64_t s = read_stream(f, 0);
    int bad = ferror(f);
    fclose(f);
    if (bad) rt_fail(IO, loc);
    come_back();
    check_text(path_of(p, loc), BYTES(OBJ(s)), OBJ(s)->len, loc);
    return s;
}
// Whether `readFile` can read it.
RT int64_t rt_text_file(int64_t p, int64_t loc) {
    check_path(p, loc);
#ifdef JIT
    if (FAKED(2)) return fake_file(p) != NULL;
#endif
    if (OBJ(p)->len >= 4096) return 0;
    go_away();
    FILE *f = open_file(path_of(p, loc), "rb");
    int64_t s = f ? read_stream(f, 0) : 0;
    int text = f && !ferror(f) && wrong_byte(BYTES(OBJ(s)), OBJ(s)->len) < 0;
    if (f) fclose(f), rt_release(s);
    come_back();
    return text;
}
RT void rt_write_file(int64_t p, int64_t s, int64_t loc) {
    check_path(p, loc);
#ifdef JIT
    if (FAKED(2)) {
        int64_t *f = fake_file(p);
        rt_retain(s);
        if (f) {
            rt_release(*f);
            *f = s;
            return;
        }
        if (fake_file_count == 256) rt_fail(IO, loc);
        rt_retain(p);
        fake_files[2 * fake_file_count] = p;
        fake_files[2 * fake_file_count++ + 1] = s;
        return;
    }
#endif
    go_away();
    FILE *f = open_file(path_of(p, loc), "wb");
    if (!f) rt_fail(IO, loc);
    size_t n = fwrite(BYTES(OBJ(s)), 1, OBJ(s)->len, f);
    if (fclose(f) || (int64_t)n != OBJ(s)->len) rt_fail(IO, loc);
    come_back();
}
RT int64_t rt_file_exists(int64_t p, int64_t loc) {
    check_path(p, loc);
#ifdef JIT
    if (FAKED(2)) return fake_file(p) != NULL;
#endif
    return OBJ(p)->len < 4096 && exists(path_of(p, loc));
}
static int64_t add_text(int64_t list, int64_t d, int64_t s) {
    list = rt_push(list, d);
    SLOTS(OBJ(list))[OBJ(list)->len - 1] = s;
    return list;
}
// The names in a folder, in order. A folder's own name ends in a slash.
RT int64_t rt_list_files(int64_t p, int64_t loc, int64_t d) {
    check_path(p, loc);
    int64_t out = rt_empty_list();
#ifdef JIT
    if (FAKED(2)) {
        const char *folder = BYTES(OBJ(p));
        int64_t skip = OBJ(p)->len;
        if (skip == 1 && folder[0] == '.') skip = 0;
        for (int i = 0; i < fake_file_count; i++) {
            Obj *f = OBJ(fake_files[2 * i]);
            const char *s = BYTES(f);
            int64_t from = skip;
            if (skip && (f->len <= skip || memcmp(s, folder, skip))) continue;
            if (skip && s[skip - 1] != '/' && s[from++] != '/') continue;
            const char *slash = memchr(s + from, '/', f->len - from);
            int64_t name = text_from(s + from, slash ? slash + 1 - s - from : f->len - from);
            int known = 0;
            for (int64_t k = 0; k < OBJ(out)->len; k++) known |= rt_text_eq(SLOTS(OBJ(out))[k], name);
            if (known) rt_release(name);
            else out = add_text(out, d, name);
        }
        return rt_sort(out);
    }
#endif
#ifdef _WIN32
    char all[4100], name[1024];
    if (snprintf(all, sizeof all, "%s/*", path_of(p, loc)) >= (int)sizeof all) rt_fail(IO, loc);
    WIN32_FIND_DATAW e;
    HANDLE f = FindFirstFileW(wide(all), &e);
    if (f == INVALID_HANDLE_VALUE) rt_fail(IO, loc);
    do {
        if (!wcscmp(e.cFileName, L".") || !wcscmp(e.cFileName, L"..")) continue;
        // There is room for the longest name, so it only fails for half of a pair, which is no character.
        if (!WideCharToMultiByte(CP_UTF8, WC_ERR_INVALID_CHARS, e.cFileName, -1, name, sizeof name - 1, NULL, NULL)) {
            put_text(put_text(put_text(not_text, "a name in "), path_of(p, loc)), " isn't text");
            FindClose(f);
            rt_fail(NOT_TEXT, loc);
        }
        if (e.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY) strcat(name, "/");
        out = add_text(out, d, text_from(name, strlen(name)));
    } while (FindNextFileW(f, &e));
    FindClose(f);
#else
    go_away();
    DIR *f = opendir(path_of(p, loc));
    if (!f) rt_fail(IO, loc);
    for (struct dirent *e; (e = readdir(f));) {
        if (!strcmp(e->d_name, ".") || !strcmp(e->d_name, "..")) continue;
        struct stat info;
        // The name isn't in a place where the message could show it.
        int64_t wrong = wrong_byte(e->d_name, strlen(e->d_name));
        if (wrong >= 0) {
            put_text(put_int(put_text(put_text(put_text(not_text, "a name in "), path_of(p, loc)), " isn't text: byte "), wrong + 1), " isn't UTF-8");
            closedir(f);
            rt_fail(NOT_TEXT, loc);
        }
        int folder = fstatat(dirfd(f), e->d_name, &info, 0) == 0 && S_ISDIR(info.st_mode);
        int64_t name = text_from(e->d_name, strlen(e->d_name)), slash = text_from("/", 1);
        if (folder) name = rt_concat(name, slash);
        rt_release(slash);
        out = add_text(out, d, name);
    }
    closedir(f);
    come_back();
#endif
    return rt_sort(out);
}
// Only the browser draws and plays sounds.
#ifdef JIT
// `drive` keeps what a game draws, and turns it into a picture. It also counts the steps.
typedef struct { int64_t kind; double numbers[6]; int64_t color; const char *text; int64_t text_len; } Draw;
static Draw *draws;
static int64_t draw_count, draw_room;
static int recording;
struct { int64_t game, step, all_steps, nanoseconds, slowest; } jit_played;
static int64_t step_start;
void (*jit_picture)(const char *path, int64_t len, const Draw *draws, int64_t count);

// The replay comparison owns this scratch buffer while the timed game runs.
// No callback or allocation here. A timer can interrupt any instruction, so
// publish the end offset only after a whole value or event has been written.
typedef struct { int64_t tick, start, end; } Sample;
static LOCAL Sample *samples;
static LOCAL unsigned char *sample_bytes;
static LOCAL int64_t sample_capacity, sample_room, used;
static LOCAL volatile int64_t sample_count;
static LOCAL uint64_t draw_seed;
static LOCAL int64_t draw_clock;
static LOCAL int observing;

void jit_sample_start(Sample *frames, int64_t capacity, unsigned char *buffer, int64_t room) {
    samples = frames, sample_capacity = capacity;
    sample_bytes = buffer, sample_room = room;
    sample_count = used = observing = 0;
}
int64_t jit_sample_stop(void) {
    sample_bytes = NULL, samples = NULL;
    observing = 0;
    return sample_count;
}
static void sample_put(const void *p, int64_t n) {
    if (n > sample_room - used) {
        sample_count = -2;
        rt_fail(MEMORY, -1);
    }
    memcpy(sample_bytes + used, p, n);
    used += n;
}
static void sample_int(int64_t x) { sample_put(&x, sizeof x); }
static void sample_text(Obj *o) {
    sample_int(o->len);
    sample_put(BYTES(o), o->len);
}
// A scalar takes one word. A reference has its byte length in front, so
// another case's unused slots can be passed over without visiting children.
static void sample_list(Obj *o, int depth) {
    if (depth > 500) {
        sample_count = -2;
        rt_fail(MEMORY, -1);
    }
    int64_t from = used;
    sample_int(0);
    sample_int(o->len);
    const Desc *d = o->desc;
    if (o->len && d->slots) {
        for (int64_t i = 0; i < o->len; i++) {
            for (int64_t k = 0; k < d->slots; k++) {
                SlotKind slot = d->kinds[k];
                int64_t x = cell_get(ITEM(o, d, i) + slot.at, slot.kind);
                if (slot.kind == 3) sample_list(OBJ(x), depth + 1);
                else if (slot.kind == 2) sample_text(OBJ(x));
                else sample_int(x);
            }
        }
    }
    int64_t n = used - from - 8;
    memcpy(sample_bytes + from, &n, sizeof n);
}
RT void rt_play_sample(int64_t result, int64_t list) {
    if (!sample_bytes) return;
    if (result) {
        sample_int(8);
        sample_list(OBJ(list), 0);
        samples[sample_count - 1].end = used;
        return;
    }
    if (sample_count >= sample_capacity) {
        sample_count = -1;
        rt_fail(TIMEOUT, -1);
    }
    int64_t start = used;
    sample_list(OBJ(list), 0);
    samples[sample_count] = (Sample){jit_played.step, start, used};
    sample_count++;
}
static int sample_output(int64_t s) {
    if (sample_bytes && sample_count > 0) {
        sample_int(7);
        sample_text(OBJ(s));
        samples[sample_count - 1].end = used;
    }
    return observing;
}
static void drawn(int64_t kind, double a, double b, double c, double d, double e, double f, int64_t color, int64_t text) {
    if (sample_bytes && sample_count > 0) {
        static const int counts[] = {0, 4, 3, 5, 5, 3, 5};
        double args[] = {a, b, c, d, e};
        sample_int(kind);
        sample_put(args, counts[kind] * sizeof(double));
        if (kind != 6) sample_int(color);
        if (kind >= 5) sample_text(OBJ(text));
        samples[sample_count - 1].end = used;
        return;
    }
    if (!recording) return;
    if (draw_count == draw_room) draws = realloc(draws, (draw_room = 2 * draw_room + 256) * sizeof *draws);
    char *copy = NULL;
    int64_t n = text ? OBJ(text)->len : 0;
    if (n) copy = memcpy(malloc(n), BYTES(OBJ(text)), n);
    draws[draw_count++] = (Draw){kind, {a, b, c, d, e, f}, color, copy, n};
}
RT void rt_play_game(int64_t game) {
    jit_played.game = game, jit_played.step = 0;
    seed = (uint64_t)game ^ 0x5bd1e995;
    seeded = 1;
    fake_state[0] = 0;
    step_start = nanoseconds();
}
RT void rt_play_step(void) {
    int64_t now = nanoseconds(), took = now - step_start;
    jit_played.step++, jit_played.all_steps++, jit_played.nanoseconds += took;
    if (took > jit_played.slowest) jit_played.slowest = took;
    step_start = now;
}
RT void rt_play_record(void) {
    // Observing a frame must not consume the replay's next random number
    // or advance its fake clock. Explicit draw commands still do both.
    if (sample_bytes) {
        observing = 1, draw_seed = seed, draw_clock = fake_state[0];
        return;
    }
    recording = 1, draw_count = 0;
}
RT void rt_play_picture(int64_t path) {
    if (sample_bytes) {
        observing = 0, seed = draw_seed, fake_state[0] = draw_clock;
        return;
    }
    recording = 0;
    write_out();
    jit_picture(BYTES(OBJ(path)), OBJ(path)->len, draws, draw_count);
    for (int64_t i = 0; i < draw_count; i++) free((void *)draws[i].text);
    step_start = nanoseconds();
}
RT void rt_clear(int64_t c) { drawn(0, 0, 0, 0, 0, 0, 0, c, 0); }
RT void rt_rect(double x, double y, double w, double h, int64_t c) { drawn(1, x, y, w, h, 0, 0, c, 0); }
RT void rt_circle(double x, double y, double r, int64_t c) { drawn(2, x, y, r, 0, 0, 0, c, 0); }
RT void rt_pie(double x, double y, double r, double from, double to, int64_t c) { drawn(3, x, y, r, from, to, 0, c, 0); }
RT void rt_line(double ax, double ay, double bx, double by, double w, int64_t c) { drawn(4, ax, ay, bx, by, w, 0, c, 0); }
RT void rt_label(double x, double y, double size, int64_t c, int64_t s) { drawn(5, x, y, size, 0, 0, 0, c, s); }
RT void rt_picture(int64_t s, double x, double y, double w, double h, double turn) { drawn(6, x, y, w, h, turn, 0, 0, s); }
RT void rt_tone(double from, double to, double seconds, double volume) { (void)from, (void)to, (void)seconds, (void)volume; }
#endif
#endif
#if !defined(JIT) && !(defined(__wasm__) && !defined(HOSTED))
RT void rt_clear(int64_t c) { (void)c; }
RT void rt_rect(double x, double y, double w, double h, int64_t c) { (void)x, (void)y, (void)w, (void)h, (void)c; }
RT void rt_circle(double x, double y, double r, int64_t c) { (void)x, (void)y, (void)r, (void)c; }
RT void rt_picture(int64_t s, double x, double y, double w, double h, double turn) { (void)s, (void)x, (void)y, (void)w, (void)h, (void)turn; }
RT void rt_pie(double x, double y, double r, double from, double to, int64_t c) { (void)x, (void)y, (void)r, (void)from, (void)to, (void)c; }
RT void rt_line(double ax, double ay, double bx, double by, double w, int64_t c) { (void)ax, (void)ay, (void)bx, (void)by, (void)w, (void)c; }
RT void rt_tone(double from, double to, double seconds, double volume) { (void)from, (void)to, (void)seconds, (void)volume; }
RT void rt_label(double x, double y, double size, int64_t c, int64_t s) { (void)x, (void)y, (void)size, (void)c, (void)s; }
#endif

#endif

// ---- Running compiled code inside a program in Rust ----

#ifdef HOSTED
// This has to run once before any code does, because many threads can share these.
void jit_chars(void) {
    for (int c = 0; c < 128; c++) make_char(c);
}
static LOCAL int64_t expect_left, expect_right;

COLD void rt_expect(int64_t loc) { expect_left = 0; rt_fail(EXPECT, loc); }
COLD void rt_expect_values(int64_t loc, int64_t a, int64_t b) {
    expect_left = a, expect_right = b;
    rt_fail(EXPECT, loc);
}

#ifdef JIT
#ifdef _WIN32
static LOCAL int trap_code;
// The thread goes on here instead of where it failed.
static void landed(void) {
    fail_loc = -1;
    if (in_rounds) JUMP(rounds_env, trap_code);
    JUMP(*thread.env, trap_code);
}
static LONG CALLBACK on_exception(EXCEPTION_POINTERS *e) {
    if (!thread.active && !in_rounds) return EXCEPTION_CONTINUE_SEARCH;
    switch (e->ExceptionRecord->ExceptionCode) {
    case EXCEPTION_ILLEGAL_INSTRUCTION: case EXCEPTION_INT_DIVIDE_BY_ZERO: case EXCEPTION_INT_OVERFLOW:
        trap_code = ARITHMETIC;
        thread.trap_address = (uintptr_t)e->ExceptionRecord->ExceptionAddress;
#ifdef __x86_64__
        arithmetic(e->ContextRecord->Rbp);
#else
        arithmetic(e->ContextRecord->Fp);
#endif
        break;
    case EXCEPTION_STACK_OVERFLOW: case EXCEPTION_ACCESS_VIOLATION: trap_code = STACK; break;
    default: return EXCEPTION_CONTINUE_SEARCH;
    }
#ifdef __x86_64__
    // As a call leaves it.
    e->ContextRecord->Rsp = ((e->ContextRecord->Rsp - 256) & ~(DWORD64)15) - 8;
    e->ContextRecord->Rip = (DWORD64)(uintptr_t)landed;
#else
    e->ContextRecord->Sp = (e->ContextRecord->Sp - 256) & ~(DWORD64)15;
    e->ContextRecord->Pc = (DWORD64)(uintptr_t)landed;
#endif
    return EXCEPTION_CONTINUE_EXECUTION;
}
void jit_init(int argc, char **argv, int timers) {
    arg_count = argc, arg_list = argv;
    add_alt_stack();
    (void)timers;
    AddVectoredExceptionHandler(1, on_exception);
}
static HANDLE timer;
// The code looks at this in each round of a loop.
static void CALLBACK time_is_up(void *unused, BOOLEAN fired) { (void)unused, (void)fired; first.run.steps = -1; }
static void set_timer(int64_t ms) {
    if (ms) CreateTimerQueueTimer(&timer, NULL, time_is_up, NULL, (DWORD)ms, 10, 0);
    else if (timer) DeleteTimerQueueTimer(NULL, timer, INVALID_HANDLE_VALUE), timer = NULL;
}
#else
static struct sigaction before[32];
// Whether these signals are ours. In a program in Rust they are not.
static int own_timers;
// A jump out of a handler leaves the signals blocked that this one, or one that it came in, had blocked. Without them, the time of the
// next test never runs out, and a profile gets no more samples.
static void unblock(void) {
    if (!own_timers) return;
    sigset_t s;
    sigemptyset(&s);
    sigaddset(&s, SIGALRM);
    sigaddset(&s, SIGPROF);
    pthread_sigmask(SIG_UNBLOCK, &s, NULL);
}
#ifdef __APPLE__
// A jump out of a handler would leave macOS believing that the thread still runs on the handler's stack. The next time the stack runs
// out, it would then have no other one. So the handler returns, and the thread goes on in here.
static LOCAL int end_code;
static _Noreturn void landed(void) {
    unblock();
    if (in_rounds) JUMP(rounds_env, end_code);
    JUMP(*thread.env, end_code);
}
static void end_with(int code, void *context) {
    end_code = code;
    // Where the stack ran out, what is above is free to use, because it all ends. Elsewhere, there is room below.
#define PLACE(sp) (((sp) + (code == STACK ? 64 * 1024 : -512)) & ~(uintptr_t)15)
#ifdef __aarch64__
    _STRUCT_ARM_THREAD_STATE64 *at = &((ucontext_t *)context)->uc_mcontext->__ss;
    __darwin_arm_thread_state64_set_sp(*at, PLACE(__darwin_arm_thread_state64_get_sp(*at)));
    __darwin_arm_thread_state64_set_pc_fptr(*at, landed);
#else
    _STRUCT_X86_THREAD_STATE64 *at = &((ucontext_t *)context)->uc_mcontext->__ss;
    // As a call leaves it.
    at->__rsp = PLACE(at->__rsp) - 8;
    at->__rip = (uintptr_t)landed;
#endif
}
#else
static void end_with(int code, void *context) {
    (void)context;
    unblock();
    if (in_rounds) JUMP(rounds_env, code);
    JUMP(*thread.env, code);
}
#endif
static void on_signal(int sig, siginfo_t *info, void *context) {
    if (sig == SIGALRM) {
        // After a second it is waiting for something that may never come, such as input.
        if (away && (thread.active || in_rounds) && late++ < 100) return;
        away = late = 0;
        if (sharing && !in_rounds) stop_helpers();
        else if (thread.active || in_rounds) {
            fail_loc = -1;
            end_with(TIMEOUT, context);
        }
        return;
    }
    if (thread.active || in_rounds) {
        fail_loc = -1;
        away = late = 0;
        int code = STACK;
        if (sig != SIGSEGV && sig != SIGBUS) {
            // For these two, the address is that of the instruction.
            thread.trap_address = (uintptr_t)info->si_addr;
#if defined(__APPLE__) && defined(__aarch64__)
            arithmetic(((ucontext_t *)context)->uc_mcontext->__ss.__fp);
#elif defined(__APPLE__)
            arithmetic(((ucontext_t *)context)->uc_mcontext->__ss.__rbp);
#elif defined(__linux__) && defined(__x86_64__)
            arithmetic(((ucontext_t *)context)->uc_mcontext.gregs[REG_RBP]);
#elif defined(__linux__) && defined(__aarch64__)
            arithmetic(((ucontext_t *)context)->uc_mcontext.regs[29]);
#endif
            code = ARITHMETIC;
        }
        end_with(code, context);
        return;
    }
    // It isn't ours, so it goes to whoever was here before.
    sigaction(sig, &before[sig], NULL);
    raise(sig);
}
void jit_init(int argc, char **argv, int timers) {
    arg_count = argc, arg_list = argv;
    add_alt_stack();
    struct sigaction sa;
    memset(&sa, 0, sizeof sa);
    sa.sa_sigaction = on_signal;
    sa.sa_flags = SA_ONSTACK | SA_SIGINFO | SA_NODEFER;
    int sigs[] = {SIGILL, SIGFPE, SIGSEGV, SIGBUS};
    own_timers = timers;
    if (timers) sigaction(SIGALRM, &sa, &before[SIGALRM]);
    for (unsigned i = 0; i < sizeof sigs / sizeof *sigs; i++) sigaction(sigs[i], &sa, &before[sigs[i]]);
}
static void set_timer(int64_t ms) {
    struct itimerval t = {{0, ms ? 10000 : 0}, {ms / 1000, (ms % 1000) * 1000}};
    setitimer(ITIMER_REAL, &t, 0);
}
#endif
#endif
typedef struct {
    int64_t loc;
    uint64_t trap;
    const char *reason, *left, *right;
    int64_t left_len, right_len, leaked, value;
} Report;

static void report(int code, Report *out) {
    memset(out, 0, sizeof *out);
    if (code == 0) return;
    out->loc = fail_loc;
#ifndef __wasm__
    out->trap = thread.trap_address;
#endif
    out->reason = rt_reason(code);
    if (code == EXPECT && expect_left) {
        out->left = BYTES(OBJ(expect_left)), out->left_len = OBJ(expect_left)->len;
        out->right = BYTES(OBJ(expect_right)), out->right_len = OBJ(expect_right)->len;
    }
}
#ifndef __wasm__
// How far down the stack of this thread the code may go. What it calls in Rust and here needs
// some room below that.
static uintptr_t stack_end(void) {
    uintptr_t here = (uintptr_t)__builtin_frame_address(0);
    // Asking the system is slow, and the answer stays the same.
    if (here < thread.low || here >= thread.high) {
#ifdef _WIN32
        ULONG_PTR from, to;
        GetCurrentThreadStackLimits(&from, &to);
        thread.low = from, thread.high = to;
#elif defined(__APPLE__)
        thread.high = (uintptr_t)pthread_get_stackaddr_np(pthread_self());
        thread.low = thread.high - pthread_get_stacksize_np(pthread_self());
#elif defined(__linux__)
        pthread_attr_t attr;
        if (pthread_getattr_np(pthread_self(), &attr) == 0) {
            void *at;
            size_t size;
            if (pthread_attr_getstack(&attr, &at, &size) == 0) thread.low = (uintptr_t)at, thread.high = thread.low + size;
            pthread_attr_destroy(&attr);
        }
#endif
        // A program can also run on a stack that it made itself.
        if (here < thread.low || here >= thread.high) return here - 128 * 1024;
    }
    uintptr_t left = here - thread.low;
    return thread.low + (left / 2 < 128 * 1024 ? left / 2 : 128 * 1024);
}
#endif
// Makes a heap for a script, or returns NULL.
Heap *jit_heap(void) {
    Heap *h = host_memory(sizeof(Heap));
    if (!h) return NULL;
    memset(h, 0, sizeof *h);
    h->next_region = (size_t)1 << 18;
    return h;
}
void jit_heap_limit(Heap *h, size_t bytes) { h->remaining = bytes; }
void jit_heap_free(Heap *h) {
    for (Full *r = h->full; r;) {
        Full *next = r->next;
        host_memory_back(r, r->size);
        r = next;
    }
    if (h->region) host_memory_back(h->region, ((Full *)h->region)->size);
    host_memory_back(h, sizeof *h);
}
// Makes this the heap that everything on this thread uses, and returns the one before.
Heap *jit_enter(Heap *h) {
    Heap *before = HEAP;
    HEAP = h;
    return before;
}
// A batch enters the ordinary failure guard once. The calls stay in C so a
// failure never has to jump over a Rust frame. Each row has its own budget.
typedef struct {
    Call call;
    int64_t steps;
    const uint8_t *input;
    size_t len, in_bytes, out_bytes;
    size_t *index;
} RowsToCall;
static void call_rows(const int64_t *args, int64_t *result, Run *run) {
    const RowsToCall *rows = (const RowsToCall *)args;
    const uint8_t *from = rows->input;
    uint8_t *to = (uint8_t *)result;
    for (size_t i = 0; i < rows->len; i++) {
        *rows->index = i;
        run->steps = rows->steps, run->place = -1, run->call++;
        rows->call((const int64_t *)from, (int64_t *)to, run);
        from += rows->in_bytes;
        to += rows->out_bytes;
    }
}

// Calls f for a program that has values of its own in the heap that this thread uses.
int jit_call(Call f, int64_t steps, const int64_t *given, const int64_t *args, int64_t *result, Report *out) {
    Run *run = &HEAP->run;
    run->given = given;
    run->steps = steps, run->place = -1, run->call++;
#ifdef __wasm__
    void *stack;
    __asm__("global.get __stack_pointer\nlocal.set %0" : "=r"(stack));
    // A function in Rust around this one may still fail after it dealt with our failure.
    int64_t code_before = fail_code, loc_before = fail_loc;
    fail_code = 0, fail_loc = -1;
    int code = 0;
    if (host_guard(f, args, result, run)) {
        // Nothing on the way put this back.
        __asm__("local.get %0\nglobal.set __stack_pointer" : : "r"(stack));
        code = fail_code ? fail_code : STACK;
    }
#else
#ifdef JIT
    add_alt_stack();
#endif
    thread.trap_address = 0;
    run->stack_end = stack_end();
    Jump mine, *before = thread.env;
    int was_active = thread.active;
    thread.env = &mine;
    int code = JUMP_HERE(mine);
    if (code == 0) {
        thread.active = 1;
        f(args, result, run);
    }
    thread.active = was_active;
    thread.env = before;
#endif
    if (code) report(code, out);
#ifdef __wasm__
    fail_code = code_before, fail_loc = loc_before;
#else
    // The call around this one may fail for another reason.
    thread.trap_address = 0;
#endif
    return code;
}
// Whether there was no memory for something since the last time that Rust asked.
int jit_short(void) {
    int was = thread.short_of_memory;
    thread.short_of_memory = 0;
    return was;
}
int jit_batch(Call call, int64_t steps, const int64_t *given, const uint8_t *input, uint8_t *output,
              size_t len, size_t in_bytes, size_t out_bytes, size_t *index, Report *out) {
    RowsToCall rows = {call, steps, input, len, in_bytes, out_bytes, index};
    return jit_call(call_rows, steps, given, (const int64_t *)&rows, (int64_t *)output, out);
}

// The pointer and length of each slice stay on this stack. They are never
// registered with the heap and never stored in Run, even on a longjmp.
typedef struct {
    Call call;
    int64_t steps, data, len, width, first;
    const int64_t *indices;
    size_t count, *item;
} Borrow;
static void borrow(const int64_t *args, int64_t *result, Run *run) {
    const Borrow *b = (const Borrow *)args;
    int64_t input[] = {b->data, 0, 0, b->len, b->width, b->steps};
    for (size_t i = 0; i < b->count; i++) {
        input[1] = VAL(b->width ? b->indices + i * b->width : b->indices);
        input[2] = b->first + (int64_t)i;
        *b->item = i;
        run->steps = b->steps, run->place = -1, run->call++;
        b->call(input, result + i, run);
    }
}
int jit_borrow(Call call, int64_t steps, const uint8_t *rows, size_t len, const int64_t *indices, size_t width,
               int64_t first, int64_t *output, size_t count, size_t *item, Report *out) {
    Borrow b = {call, steps, VAL(rows), len, width, first, indices, count, item};
    return jit_call(borrow, steps, NULL, (const int64_t *)&b, output, out);
}

// Calls a function in Rust. The caller made sure that what it takes and returns fits.
extern int64_t given_call(int64_t f, const int64_t *args, int64_t *result);
RT void rt_given(int64_t f, int64_t args, int64_t result, int64_t loc) {
#ifdef __wasm__
    // A panic in Rust goes straight back to JavaScript there.
    fail_code = GIVEN, fail_loc = loc;
#endif
    int failed = given_call(f, (const int64_t *)(uintptr_t)args, (int64_t *)(uintptr_t)result), full = jit_short();
    if (failed) rt_fail(failed == 2 ? BAD_CASE : GIVEN, loc);
    if (full) rt_fail(MEMORY, loc);
#ifdef __wasm__
    fail_code = 0, fail_loc = -1;
#endif
}
// What Rust makes in a heap. A failure must not jump from here, as it would leave out what the functions in Rust still have
// to do, such as unlocking the heap. So these give an empty text or list if there is no memory, or the list itself, and
// `jit_short` says so. Whoever calls them has to ask for that before the heap is unlocked.
static int has_room(uint64_t payload) {
    if (payload > (INT64_C(1) << 40) - sizeof(Obj)) return 0;
    int k = block_size(payload + sizeof(Obj));
    if (k >= 8 * sizeof(size_t)) return 0;
    Heap *h = HEAP;
    size_t n = (size_t)1 << k;
    return h->free_lists[k] || n <= (size_t)(h->region_end - h->region_next) || try_region(h, n);
}
int64_t jit_text(const char *s, int64_t len) {
    if (len && !has_room(len)) return thread.short_of_memory = 1, VAL(&rt_empty);
    return text_from(s, len);
}
int64_t jit_list(int64_t d, int64_t len) {
    uint64_t bytes;
    if (__builtin_mul_overflow((uint64_t)len, (uint64_t)((const Desc *)(uintptr_t)d)->size, &bytes) || (len && !has_room(bytes)))
        return thread.short_of_memory = 1, VAL(&rt_empty);
    return rt_list(d, len);
}
int64_t jit_unique(int64_t x, int64_t d) {
    Obj *o = OBJ(x);
    if (o->count != 1 && !has_room(o->len * ((const Desc *)(uintptr_t)d)->size)) return thread.short_of_memory = 1, x;
    return rt_unique(x, d);
}
int64_t jit_live(void) { return HEAP->live; }
#endif

#ifdef JIT
static void empty_heap(void) {
    memset(first.free_lists, 0, sizeof first.free_lists);
    if (first.region) first.region_next = first.region, first.region_end = first.region + region_limit;
#if defined(_WIN32) || defined(__linux__)
    first.region_end = first.region_next;
#endif
    first.live = 0;
}
Run *jit_first(void) { return &first.run; }
// Where this thread keeps the number of the call that runs, for a profile.
int64_t *rt_call_place(void) { return (int64_t *)&thread.call; }
// Runs f from a clean start, with 0 for `memory` if it may use what a program may. `fakes` holds a flag and a starting value for each effect.
int jit_run(int64_t (*f)(void), const int64_t *fakes, int64_t timeout_ms, int64_t memory, Report *out, const void *map, Record visit, Trace *calls) {
    lines = map;
    record = visit;
    run_frame = (uintptr_t)__builtin_frame_address(0);
    trace.count = 0;
    for (int i = 0; i < 8; i++) fake[i] = fakes[2 * i], fake_state[i] = fakes[2 * i + 1];
    fake_file_count = 0;
    seeded = fake[1];
    if (seeded) seed = (uint64_t)fake_state[1] ^ 0x5bd1e995;
    limit_of_test = memory != 0, over_limit = 0;
    region_limit = memory ? (size_t)memory : most_memory();
    empty_heap();
    first.run.steps = INT64_MAX;
    HEAP = &first;
    thread.trap_address = 0;
    static int64_t value;
    static Jump mine;
    thread.env = &mine;
    int code = JUMP_HERE(mine);
    if (code == 0) {
        thread.active = 1;
        if (timeout_ms) set_timer(timeout_ms);
        value = f();
    } else no_call();
    thread.active = 0;
    if (timeout_ms) set_timer(0);
    if (code == STACK) after_overflow();
    run_frame = 0;
    // Where time or stack runs out is chance, and only a loop that cores share knows its calls then.
    if (code == TIMEOUT || code == STACK) trace.count = 0;
    if (code) *calls = trace;
    report(code, out);
    if (code == 0) {
        for (int i = 0; i < 2 * fake_file_count; i++) rt_release(fake_files[i]);
        out->leaked = first.live;
        out->value = value;
    }
    // What is left refers to code that is about to go. The texts in the report stay as they are
    // until the next call.
    empty_heap();
    // A program that prints little finds out only here that nobody could read it.
    if (!code) write_out();
    else fflush(stdout);
    return code;
}

#define F(name) {"rt_" #name, (void *)rt_##name}
static const struct { const char *name; void *address; } table[] = {
    F(empty_list), F(find_int), F(find_text), F(known), F(insert), F(sort_by), F(fail), F(fail_index), F(out_of_steps), F(out_of_stack), F(free), F(retain), F(release), F(keep), F(leave), F(copy_words), F(list), F(reuse), F(cut), F(extend), F(fits_extend), F(fits_lists), F(cores), F(call_place), F(given), F(unique), F(push), F(remove), F(shorten), F(last),
    F(concat), F(text_eq), F(text_cmp), F(slice), F(slice_eq), F(char), F(int_text), F(bool_text), F(show), F(is_int),
    F(append), F(slice_list), F(reverse), F(find), F(char_at), F(fmod), F(parse_int), F(parse_int_or), F(float_text), F(single_text), F(is_float), F(parse_float), F(checked_float), F(parse_single), F(checked_single), F(list_eq), F(rows_eq), F(hash_int), F(hash_float),
    F(hash_text), F(hash_list), F(sort), F(to_int), F(sin), F(cos), F(atan2), F(exp), F(ln), F(pow), F(noise),
    F(now), F(sleep), F(random), F(print), F(read_input), F(read_line), F(args), F(read_file), F(write_file),
    F(file_exists), F(text_file), F(list_files), F(print_error), F(clear), F(rect), F(circle), F(pie), F(picture), F(line), F(tone), F(label), F(play_game), F(play_step), F(play_sample), F(play_record), F(play_picture), F(expect), F(expect_values),
};
const char *jit_symbol(int64_t i, void **address) {
    if (i >= (int64_t)(sizeof table / sizeof *table)) return NULL;
    *address = table[i].address;
    return table[i].name;
}
#endif
