/* slices.c with the checks that .dov does: + panics on overflow, % panics on a zero divisor,
 * xs[i] panics out of bounds, and a failed allocation stops the program.
 * Memory differs: this version frees the old buffer when it grows (realloc) and frees the last one.
 * .dov never frees memory, so every outgrown buffer stays allocated. */
#include <stdio.h>
#include <stdint.h>
#include <stdlib.h>
_Noreturn static void fail(const char *msg) { fprintf(stderr, "panic: %s\n", msg); exit(101); }
static inline int64_t add(int64_t a, int64_t b) { int64_t r; if (__builtin_add_overflow(a, b, &r)) fail("integer overflow in +"); return r; }
static inline int64_t rem(int64_t a, int64_t b) { if (b == 0) fail("remainder by zero"); if (b == -1) return 0; return a % b; }
static inline int64_t at(const int64_t *xs, int64_t len, int64_t i) { if (i < 0 || i >= len) fail("index out of bounds"); return xs[i]; }
static int64_t *grow(int64_t *xs, int64_t cap) {
    size_t bytes;
    if (__builtin_mul_overflow((size_t)cap, sizeof *xs, &bytes)) fail("slice too long");
    xs = realloc(xs, bytes);
    if (!xs) fail("out of memory");
    return xs;
}
int main(void) {
    int64_t cap = 4, len = 0; int64_t *xs = grow(NULL, cap);
    for (int64_t i = 0; i < 2000000; i = add(i, 1)) { if (len == cap) { cap *= 2; xs = grow(xs, cap); } xs[len++] = rem(i, 1000); }
    int64_t sum = 0; for (int64_t i = 0; i < len; i = add(i, 1)) sum = add(sum, at(xs, len, i));
    printf("%lld %lld\n", (long long)len, (long long)sum); free(xs); return 0;
}
