// Check the amount of work directly, so the tests don't depend on machine speed.
#define _GNU_SOURCE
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
    rt_cores(VAL(count_rounds), VAL(sums), 0, 2, 5, 6);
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

int main(void) {
    allowed_cores();
    short_loop();
    retained_sort();
    searches();
    assert(first.live == 0);
    puts("runtime work stays bounded");
}
