/* primes.c with the checks that .dov does: + and * panic on overflow, % panics on a zero divisor. */
#include <stdio.h>
#include <stdint.h>
#include <stdbool.h>
#include <stdlib.h>
_Noreturn static void fail(const char *msg) { fprintf(stderr, "panic: %s\n", msg); exit(101); }
static inline int64_t add(int64_t a, int64_t b) { int64_t r; if (__builtin_add_overflow(a, b, &r)) fail("integer overflow in +"); return r; }
static inline int64_t mul(int64_t a, int64_t b) { int64_t r; if (__builtin_mul_overflow(a, b, &r)) fail("integer overflow in *"); return r; }
static inline int64_t rem(int64_t a, int64_t b) { if (b == 0) fail("remainder by zero"); if (b == -1) return 0; return a % b; }
static bool is_prime(int64_t n) { if (n < 2) return false; for (int64_t d = 2; mul(d, d) <= n; d = add(d, 1)) if (rem(n, d) == 0) return false; return true; }
int main(void) { int64_t c = 0; for (int64_t n = 0; n < 300000; n = add(n, 1)) if (is_prime(n)) c = add(c, 1); printf("%lld\n", (long long)c); return 0; }
