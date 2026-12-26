/* .dov pLang runtime for a Solana program: panics only.
 * No stdio and no malloc. A panic logs its message and line, then calls the Solana `abort` syscall: the
 * transaction fails and its changes are undone (the sender still pays the network fee). Only checked arithmetic and `panic` work here. Code that prints,
 * makes strings or slices, or sends messages needs a function that is not in this file, so do not use it. */
#include "dov_rt.h"

/* Solana syscalls; the chain supplies them when it loads the program. */
_Noreturn void abort(void);
void sol_log_(const char *msg, uint64_t len);
void sol_log_64_(uint64_t a, uint64_t b, uint64_t c, uint64_t d, uint64_t line);

_Noreturn void dov_panic_str(dov_str msg, int32_t line) {
    sol_log_(msg.p, (uint64_t)msg.len);
    sol_log_64_(0, 0, 0, 0, (uint64_t)line);
    abort();
}

_Noreturn void dov_panic(const char *msg, int32_t line) {
    int64_t n = 0;
    while (msg[n]) n++;
    dov_panic_str((dov_str){msg, n}, line);
}
