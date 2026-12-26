/* Gives the .dov function a C name that Rust can call. dovc makes each function `static`, so this file includes
 * the generated C. The `main` of the example is never used here and the compiler drops it. */
#define main(args) static DOV_UNUSED dov_example_main(args)
#include "escrow_split.c"
#undef main

int64_t seller_cents(int64_t total, int64_t fee) { return dov_fn_seller_cents(total, fee); }
