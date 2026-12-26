/* collatz.c with the checks that .dov does: + and * panic on overflow, / and % panic on a zero
 * divisor, and / panics on INT64_MIN / -1. */
#include <stdio.h>
#include <stdint.h>
#include <stdlib.h>
_Noreturn static void fail(const char *msg) { fprintf(stderr, "panic: %s\n", msg); exit(101); }
static inline int64_t add(int64_t a, int64_t b) { int64_t r; if (__builtin_add_overflow(a, b, &r)) fail("integer overflow in +"); return r; }
static inline int64_t mul(int64_t a, int64_t b) { int64_t r; if (__builtin_mul_overflow(a, b, &r)) fail("integer overflow in *"); return r; }
static inline int64_t quo(int64_t a, int64_t b) { if (b == 0) fail("division by zero"); if (a == INT64_MIN && b == -1) fail("integer overflow in /"); return a / b; }
static inline int64_t rem(int64_t a, int64_t b) { if (b == 0) fail("remainder by zero"); if (b == -1) return 0; return a % b; }
static int64_t steps(int64_t n) { int64_t s = 0; while (n != 1) { n = (rem(n, 2) == 0) ? quo(n, 2) : add(mul(3, n), 1); s = add(s, 1); } return s; }
int main(void) { int64_t best = 0, arg = 0; for (int64_t i = 1; i < 500000; i = add(i, 1)) { int64_t s = steps(i); if (s > best) { best = s; arg = i; } } printf("%lld %lld\n", (long long)arg, (long long)best); return 0; }
