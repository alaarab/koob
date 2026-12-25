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

int main(void) {
    searches();
    assert(first.live == 0);
    puts("runtime work stays bounded");
}
