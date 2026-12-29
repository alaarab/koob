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
static size_t moves;
static void *move_items(void *to, const void *from, size_t n) {
    moves++;
    return memmove(to, from, n);
}
static size_t histograms;
static void *zero(void *p, int byte, size_t n) {
    if (n == 8 * 256 * sizeof(long long) && !byte) histograms++;
    return memset(p, byte, n);
}
#define memset zero
#define memcmp compare
#define memmove move_items
#include "../src/runtime.c"
#undef memmove
#undef memcmp
#undef memset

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

static void hash_rows(void) {
    // Order matters, including each length and the incoming hash. A shared row
    // is visited twice and costs the same number of steps each time.
    const SlotKind fields[] = {{0, 0, {NULL}}, {0, 8, {NULL}}};
    const Desc pair = {2, 0, 16, fields};
    const SlotKind child[] = {{3, 0, {&pair}}};
    const Desc rows = {1, 1, 8, child};
    int64_t row = rt_list(VAL(&pair), 3), table = rt_list(VAL(&rows), 3);
    for (int i = 0; i < 6; i++) SLOTS(OBJ(row))[i] = i - 4;
    rt_retain(row);
    SLOTS(OBJ(table))[0] = SLOTS(OBJ(table))[2] = row;
    SLOTS(OBJ(table))[1] = rt_empty_list();
    int64_t want = rt_hash_int(17, 3);
    for (int i = 0; i < 3; i++) {
        want = rt_hash_int(want, i == 1 ? 0 : 3);
        if (i != 1) for (int j = 0; j < 6; j++) want = rt_hash_int(want, j - 4);
    }
    int64_t left = 13;
    assert(walk_lists(OBJ(table), NULL, 17, 1, &left) == want && left == 0);
    left = 12;
    walk_lists(OBJ(table), NULL, 17, 1, &left);
    assert(left < 0);
    rt_release(table);

    // The same stride as a pair of ints, but one byte comes first in
    // declaration order. Neither storage order nor padding belongs in the hash.
    const SlotKind packed[] = {{4, 8, {NULL}}, {0, 0, {NULL}}};
    const Desc flags = {2, 0, 16, packed};
    row = rt_list(VAL(&flags), 1);
    SLOTS(OBJ(row))[0] = 42;
    memset(BYTES(OBJ(row)) + 8, 1, 8);
    want = rt_hash_int(rt_hash_int(rt_hash_int(17, 1), 1), 42);
    assert(rt_hash_list(17, row) == want);
    rt_release(row);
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

static void sorted_ints(void) {
    const SlotKind number[] = {{0, 0, {NULL}}};
    const Desc ints = {1, 0, 8, number};
    for (int n = FEW; n <= FEW + 1; n++) {
        int64_t x = rt_list(VAL(&ints), n);
        int64_t *a = SLOTS(OBJ(x));
        for (int i = 0; i < n; i++) a[i] = i / 2 - 10;
        a[0] = INT64_MIN;
        a[n - 1] = INT64_MAX;
        rt_retain(x);
        histograms = 0;
        int64_t y = rt_sort(x);
        assert(!histograms && x != y);
        assert(!memcmp(a, SLOTS(OBJ(y)), n * sizeof *a));
        SLOTS(OBJ(y))[n - 1] = INT64_MIN;
        assert(a[n - 1] == INT64_MAX);
        y = rt_sort(y);
        assert(histograms == 1);
        assert(SLOTS(OBJ(y))[0] == INT64_MIN && SLOTS(OBJ(y))[1] == INT64_MIN);
        assert(!memcmp(a + 1, SLOTS(OBJ(y)) + 2, (n - 2) * sizeof *a));
        SLOTS(OBJ(y))[n / 2] = INT64_MAX;
        y = rt_sort(y);
        assert(histograms == 2 && SLOTS(OBJ(y))[n - 1] == INT64_MAX);
        rt_release(x);
        rt_release(y);
    }
}

static void taking_last(void) {
    const SlotKind number[] = {{0, 0, {NULL}}};
    const Desc ints = {1, 0, 8, number};
    const SlotKind row[] = {{3, 0, {&ints}}};
    const Desc rows = {1, 1, 8, row};
    Obj *xs = OBJ(rt_list(VAL(&ints), 3)), *outer = OBJ(rt_list(VAL(&rows), 1));
    for (int i = 0; i < 3; i++) SLOTS(xs)[i] = i;
    rt_retain(VAL(xs));
    SLOTS(outer)[0] = VAL(xs);
    moves = 0;
    rt_remove(VAL(outer), rt_last(VAL(outer)), 0);
    assert(outer->len == 0 && xs->count == 1);
    rt_remove(VAL(xs), rt_last(VAL(xs)), 0);
    assert(xs->len == 2 && moves == 0);
    rt_remove(VAL(xs), 0, 0);
    assert(xs->len == 1 && SLOTS(xs)[0] == 1);
    rt_release(VAL(outer));
    rt_release(VAL(xs));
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

// A process can be kept to fewer processors than the computer has.
static void allowed_cores(void) {
#ifdef __linux__
    cpu_set_t before, one;
    assert(sched_getaffinity(0, sizeof before, &before) == 0);
    int k = 0;
    while (!CPU_ISSET(k, &before)) k++;
    CPU_ZERO(&one);
    CPU_SET(k, &one);
    assert(sched_setaffinity(0, sizeof one, &one) == 0);
    assert(core_count() == 1);
    assert(sched_setaffinity(0, sizeof before, &before) == 0);
    assert(core_count() == CPU_COUNT(&before));
#elif defined(_WIN32)
    DWORD_PTR before, all;
    assert(GetProcessAffinityMask(GetCurrentProcess(), &before, &all));
    // Without a mask, the process has processors of several groups.
    if (before) {
        assert(SetProcessAffinityMask(GetCurrentProcess(), before & (0 - before)));
        assert(core_count() == 1);
        assert(SetProcessAffinityMask(GetCurrentProcess(), before));
    }
#endif
    assert(core_count() >= 1);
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
    // A process can be restricted to fewer CPUs than the machine has.
    cpu_set_t allowed;
    if (sched_getaffinity(0, sizeof allowed, &allowed) == 0)
        assert(core_count() == CPU_COUNT(&allowed));
#endif
    allowed_cores();
    short_loop();
    hash_rows();
    many_loops();
    retained_sort();
    sorted_ints();
    taking_last();
    searches();
    assert(first.live == 0);
    puts("runtime work stays bounded");
}
