/* fib.c with the checks that .dov does: every + and - panics on overflow. */
#include <stdio.h>
#include <stdint.h>
#include <stdlib.h>
_Noreturn static void fail(const char *msg) { fprintf(stderr, "panic: %s\n", msg); exit(101); }
static inline int64_t add(int64_t a, int64_t b) { int64_t r; if (__builtin_add_overflow(a, b, &r)) fail("integer overflow in +"); return r; }
static inline int64_t sub(int64_t a, int64_t b) { int64_t r; if (__builtin_sub_overflow(a, b, &r)) fail("integer overflow in -"); return r; }
static int64_t fib(int64_t n) { return n < 2 ? n : add(fib(sub(n, 1)), fib(sub(n, 2))); }
int main(void) { printf("%lld\n", (long long)fib(32)); return 0; }
