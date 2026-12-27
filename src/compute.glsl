#version 450
#extension GL_EXT_shader_explicit_arithmetic_types_int64 : require
layout(local_size_x = 64) in;

struct Outcome { int64_t margin; uint error; uint line; };
layout(std430, binding = 0) buffer Scores { Outcome scores[]; };

// Private to the invocation. Never use a bad index, even on the error path.
uint problem = 0u;
uint where = 0u;
void fail(uint kind, uint line) {
    if (problem == 0u) { problem = kind; where = line; }
}

int checkedIndex(int64_t i, int n, uint line) {
    if (i < 0L || i >= n) { fail(1u, line); return 0; }
    return int(i);
}

int64_t add(int64_t a, int64_t b, uint line) {
    int64_t r = int64_t(uint64_t(a) + uint64_t(b));
    if (((a ^ r) & (b ^ r)) < 0L) fail(2u, line);
    return r;
}

int64_t sub(int64_t a, int64_t b, uint line) {
    int64_t r = int64_t(uint64_t(a) - uint64_t(b));
    if (((a ^ r) & (a ^ b)) < 0L) fail(2u, line);
    return r;
}

uint64_t magnitude(int64_t a) {
    return a < 0L ? 0UL - uint64_t(a) : uint64_t(a);
}

int64_t mul(int64_t a, int64_t b, uint line) {
    if (b == 0L) return 0L;
    uint64_t limit = (a ^ b) < 0L ? 0x8000000000000000UL : 0x7fffffffffffffffUL;
    if (magnitude(a) > limit / magnitude(b)) fail(2u, line);
    return int64_t(uint64_t(a) * uint64_t(b));
}

// Signed SPIR-V modulo with negative operands is not portable.
int64_t rem(int64_t a, int64_t b, uint line) {
    if (b == 0L) { fail(3u, line); return 0L; }
    if (a == int64_t(0x8000000000000000UL) && b == -1L) fail(2u, line);
    int64_t r = int64_t(magnitude(a) % magnitude(b));
    return a < 0L ? -r : r;
}

// Never execute OpSDiv with an undefined result.
int64_t quotient(int64_t a, int64_t b, uint line) {
    if (b == 0L) { fail(4u, line); return 0L; }
    if (a == int64_t(0x8000000000000000UL) && b == -1L) {
        fail(2u, line);
        return 0L;
    }
    return a / b;
}
