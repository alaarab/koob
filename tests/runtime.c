// Check the amount of work directly, so the tests don't depend on machine speed.
#define _GNU_SOURCE
// Some compilers leave out `assert` when they optimize.
#undef NDEBUG
#include <assert.h>
#include <string.h>
static size_t compared;
static int compare(const void *a, const void *b, size_t n) {
    compared += n;
    return memcmp(a, b, n);
}
#define memcmp compare
#include "../src/runtime.c"
#undef memcmp

static void searches(void) {
    Obj *s = text_new(8192), *t = text_new(4096);
    memset(BYTES(s), 'a', s->len);
    memset(BYTES(t), 'a', t->len);
    BYTES(t)[t->len - 1] = 'b';
    compared = 0;
    assert(rt_find(VAL(s), VAL(t), 0) == -1);
    assert(compared <= 4 * s->len);
    BYTES(s)[s->len - 1] = 'b';
    assert(rt_find(VAL(s), VAL(t), 17) == s->len - t->len);

    // Include periods, overlapping matches, zero bytes and non-ASCII bytes.
    unsigned state = 42;
    for (int n = 17; n <= 96; n++) {
        t->len = n;
        for (int p = 1; p <= n; p++) {
            for (int i = 0; i < 256; i++) {
                state = state * 1664525u + 1013904223u;
                BYTES(s)[i] = (char)((state >> 30) * 85);
            }
            for (int i = 0; i < n; i++) BYTES(t)[i] = BYTES(s)[i % p];
            memcpy(BYTES(s) + 150, BYTES(t), n);
            int from = p % 6, want = from;
            while (want < 150 && memcmp(BYTES(s) + want, BYTES(t), n)) want++;
            assert(rt_find(VAL(s), VAL(t), from) == want);
        }
    }
    rt_put(s);
    rt_put(t);
}

static void retained_sort(void) {
    const SlotKind number[] = {{0, 0, {NULL}}};
    const Desc ints = {1, 0, 8, number};
    const SlotKind fields[] = {{0, 0, {NULL}}, {3, 8, {&ints}}};
    const Desc rows = {2, 1, 16, fields};
    Obj *input = OBJ(rt_list(VAL(&rows), 3)), *keys = OBJ(rt_list(VAL(&ints), 3));
    for (int i = 0; i < 3; i++) {
        SLOTS(keys)[i] = i == 0;
        SLOTS(input)[2*i] = i;
        SLOTS(input)[2*i+1] = rt_list(VAL(&ints), 1);
    }
    rt_retain(VAL(input));
    char *before = first.region_next;
    Obj *sorted = OBJ(rt_sort_by(VAL(input), VAL(&rows), VAL(keys)));
    // One block for the pairs and one for the result, each rounded up to 128 bytes.
    assert(first.region_next - before == 256);
    for (int i = 0; i < 3; i++) {
        int j = (i + 1) % 3;
        assert(SLOTS(input)[2*i] == i && SLOTS(sorted)[2*i] == j);
        assert(SLOTS(sorted)[2*i+1] == SLOTS(input)[2*j+1]);
        assert(OBJ(SLOTS(input)[2*i+1])->count == 2);
    }
    rt_release(VAL(input));
    rt_release(VAL(keys));
    rt_release(VAL(sorted));
}

static void count_rounds(int64_t at, int64_t from, int64_t to) {
    Slot *args = (Slot *)(uintptr_t)at;
    args[0].i = to - from;
    args[1].f = to - from;
}
static void short_loop(void) {
#ifdef _WIN32
    _putenv_s("MAX_CORES", "2");
    _putenv_s("SHARE_ALL", "");
#else
    setenv("MAX_CORES", "2", 1);
    unsetenv("SHARE_ALL");
#endif
    Slot sums[2] = {0};
    rt_cores(VAL(count_rounds), VAL(sums), 0, 2, 5, 6, 0);
    assert(sums[0].i == 1 && sums[1].f == 1);
    assert(helper_count == 0);
}

// Switch between short and long jobs with the arguments on the caller's
// stack. A late arrival must never pick up the previous job's arguments.
static void mark_rounds(int64_t at, int64_t from, int64_t to) {
    Slot *args = (Slot *)(uintptr_t)at;
    _Atomic(int) *hits = (_Atomic(int) *)(uintptr_t)args[0].i;
    assert(0 <= from && from < to && to <= args[1].i);
    for (int64_t k = from; k < to; k++) hits[k]++;
}
static void many_loops(void) {
    _Atomic(int) hits[257] = {0};
    helper_limit = 7;
    share_all = 1;
    for (int k = 0; k < 1000; k++) {
        int n = k % 2 ? 257 : 1;
        Slot args[2] = {{.i = VAL(hits)}, {.i = n}};
        rt_cores(VAL(mark_rounds), VAL(args), 2, 0, 0, n, 0);
        for (int j = 0; j < n; j++) {
            assert(hits[j] == 1);
            hits[j] = 0;
        }
        rt_cores(VAL(count_rounds), VAL(args), 0, 2, 0, n, 0);
        assert(args[0].i == n && args[1].f == n);
    }
}

int main(int argc, char **argv) {
#ifdef __linux__
    if (argc == 4) {
        uint64_t want = strtoull(argv[3], NULL, 10);
        assert(group_memory(argv[1], argv[2], (uint64_t)8 << 30) == want);
        assert(group_memory(argv[1], argv[2], want / 2) == want / 2);
        return 0;
    }
#endif
    short_loop();
    many_loops();
    retained_sort();
    searches();
    assert(first.live == 0);
    puts("runtime work stays bounded");
}
