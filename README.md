# .dov pLang

[![ci](https://github.com/braylo777/dov-plang/actions/workflows/ci.yml/badge.svg)](https://github.com/braylo777/dov-plang/actions/workflows/ci.yml)

> **Braylo = creator of .dov pLang; a rewritten C/C++ for modern-day agentic immutability.**

.dov is a new language. Its compiler is written in Rust and emits C11.

`.dov` is a systems language with C-level output and three defaults that C/C++ never had:

- **Immutable by default.** `let` cannot change. `var` can. Mutating a `let` is a compile error.
- **Agents, not threads.** State lives inside an `agent`. Other code talks to it only by `send`ing immutable messages. No locks, no shared mutation, no data races by construction.
- **Safe arithmetic, no null.** Overflow, divide-by-zero and out-of-bounds indexes stop the program with a clear panic instead of undefined behavior. (Deep recursion can still overflow the native stack.) Absence is `Option<T>`, failure is `Result<T, E>`.

It still talks to C directly: `extern "C" fn` calls libc or any C library, and the compiler emits plain C11.

```dov
agent Counter {
    var total: i64 = 0;
    on add(n: i64) { total = total + n; }
    on report() { print("total = ", total); }
}

fn main() {
    let c = spawn Counter;
    send c.add(5);
    send c.add(37);
    send c.report();      // total = 42
}
```

**Try it in the browser:** [dov.braylo.si](https://dov.braylo.si/) — the real
`dovc` front end and C generator compiled to WebAssembly (6 presets; shows diagnostics and the generated C).

## Quick start

Needs Rust (stable) and a C compiler (`cc`/clang/gcc). No npm, no LLVM install, zero crate dependencies.

```bash
cargo build --release
./target/release/dovc run examples/hello.dov          # Hello, .dov!
./target/release/dovc run examples/json.dov           # a JSON parser and printer in .dov
make examples                                         # runs all 13 examples against snapshots
```

Commands: `dovc check <file.dov>`, `dovc emit-c <file.dov>`, `dovc build <file.dov> [-o out]`,
`dovc run <file.dov>`, `dovc externs <file.dov>`, `dovc fmt [--check] <file.dov>...`.

See and limit the C calls of a program, and read errors from a script:

```bash
dovc externs examples/ffi.dov                         # labs: examples/ffi.dov:18:27
dovc run --allow-extern labs examples/ffi.dov         # a call to any other C function is an error
dovc check --json examples/ffi.dov                    # [] or [{"file","line","column","message","hint"}]
```

`--allow-extern` checks names only: an allowed C function can still do anything.

## The language in one screen (v0.3)

```dov
struct Point { x: i64, y: i64 }            // value types, copied
enum Shape { Circle(Point, i64), Dot }     // tagged unions

fn first<T>(xs: [T]) -> Option<T> {        // generics: inferred, monomorphized
    if len(xs) == 0 {
        return None;
    }
    return Some(xs[0]);                    // bounds-checked
}

fn main() {
    var p = Point { x: 1, y: 2 };
    p.x = 10;                              // `var` allows field updates; `let` does not
    defer print("bye");                    // runs when main's block ends
    match first([Shape::Circle(p, 3), Shape::Dot]) {
        Some(s) => {
            match s {                      // exhaustive: every variant or `_`
                Shape::Circle(c, r) => { print("circle at x=", c.x, " r=", r); }
                Shape::Dot => { print("dot"); }
            }
        }
        None => { print("empty"); }
    }
    let msg = concat("x = ", to_str(p.x)); // immutable strings with a length
    print(msg, " (", len(msg), " bytes)");
}
```

Modules: `import "other.dov";` (items merge into one namespace, each file loads once).

## Numbers

Generated from [`results/metrics.json`](results/metrics.json) by `scripts/readme_numbers.py`
(CI fails if they differ). Regenerate with `make bench metrics` and
`python3 scripts/readme_numbers.py --write`.

`bench/run.py` times 4 versions of each kernel: `.dov`, plain C, C with the same checks as `.dov`
(`*_checked.c`), and Rust (`-C opt-level=2 -C overflow-checks=on`). The C versions use `-O2`. After one
warm-up run it does 30 rounds. Each round runs all 4 versions, one after the other, and an empty C
program that shows the cost of a process start. It reports the
median time, the ratio to plain C with a 95% bootstrap interval, and the peak memory. All raw samples
are in [`results/bench.json`](results/bench.json). In `slices`, `.dov` never frees memory; the C and Rust
versions do.

<!-- numbers:start -->
![tests](https://img.shields.io/badge/tests-410%20passing-brightgreen) ![examples](https://img.shields.io/badge/examples-13-blue) ![deps](https://img.shields.io/badge/dependencies-0-blue) ![version](https://img.shields.io/badge/version-0.3.0-informational)

| Metric | Value |
|---|---|
| Tests passing (`cargo test`) | 410 |
| Golden cases (run / fail / fmt) | 142 / 154 / 25 |
| Examples (`make examples`) | 13 |
| Crate dependencies | 0 |
| Rust lines (non-blank, non-comment) | 5455 |
| Compile time, `dovc emit-c` | 2.51 ms per 1,000 lines (10068 lines) |

Kernels: median of 30 runs, ratio to plain C, and its 95% bootstrap interval.

| Kernel | Plain C | .dov | Checked C | Rust | Peak memory, .dov / plain C |
|---|---|---|---|---|---|
| `fib` | 10.6 ms | 12.9 ms, 1.22x [1.19, 1.26] | 12.9 ms, 1.22x [1.19, 1.25] | 13.4 ms, 1.27x [1.24, 1.30] | 1360 KB / 1344 KB |
| `primes` | 17.7 ms | 17.2 ms, 0.97x [0.95, 0.98] | 17.2 ms, 0.97x [0.96, 0.99] | 17.9 ms, 1.01x [1.00, 1.02] | 1360 KB / 1328 KB |
| `collatz` | 80.2 ms | 109.3 ms, 1.36x [1.35, 1.37] | 112.3 ms, 1.40x [1.39, 1.41] | 106.8 ms, 1.33x [1.32, 1.34] | 1376 KB / 1328 KB |
| `slices` | 5.9 ms | 8.9 ms, 1.50x [1.48, 1.53] | 6.9 ms, 1.16x [1.14, 1.18] | 8.6 ms, 1.46x [1.43, 1.49] | 33664 KB / 19152 KB |

Process start is in every time above. Ratio to plain C after the time of an empty C program is subtracted:

| Kernel | Empty C program | .dov | Checked C | Rust |
|---|---|---|---|---|
| `fib` | 2.8 ms | 1.30x [1.26, 1.36] | 1.30x [1.26, 1.35] | 1.37x [1.33, 1.42] |
| `primes` | 3.1 ms | 0.96x [0.94, 0.98] | 0.97x [0.96, 0.98] | 1.01x [1.00, 1.03] |
| `collatz` | 3.4 ms | 1.38x [1.37, 1.39] | 1.42x [1.40, 1.43] | 1.35x [1.33, 1.35] |
| `slices` | 2.8 ms | 1.95x [1.90, 2.01] | 1.30x [1.27, 1.34] | 1.86x [1.81, 1.93] |

Measured 2026-12-31T09:25:08Z at `871a73f` on Darwin arm64 Apple M2 Pro with Apple clang version 21.0.0 (clang-2100.5.3.3) and rustc 1.100.0 (0ef1bc386 2026-11-09). Source: [`results/metrics.json`](results/metrics.json).
<!-- numbers:end -->

## Example: a sale split on a local Solana validator (2026-12-26)
- **Result:** [escrow_split.dov](examples/escrow_split.dov) splits a sale in whole cents. It equals the Rust version on 10,000 cases, and 100 of 100 splits land on a local validator.
- **Cost:** 171 compute units, next to 170 for Rust. It is not faster.
- **Limit:** not audited, and not on devnet or mainnet. CI does not build `examples/solana-split`.
- **Build:** `cargo-build-sbf --tools-version v1.59`. Results: [results/solana.json](results/solana.json).

## Error messages

Every compile error shows where it is (including which imported file), the source line, a caret
and a short hint:

```text
demo.dov:3:5: error: cannot assign to immutable binding `x`
  |
3 |     x = 2;
  |     ^
  = hint: declare it with `var x` instead of `let x` to allow mutation
```

## Verify

```bash
cargo test                      # unit, e2e, property and golden tests
make examples tsan              # examples vs snapshots; agent examples under ThreadSanitizer
python3 scripts/readme_numbers.py --check
```

The golden suite (`tests/golden/`): `run/` programs must be fmt-clean and give the expected stdout
(or panic stderr); their C is built with `-std=c11 -Wall -Wextra -Werror` and with
`-fsanitize=address,undefined`. `fail/` programs must give the exact diagnostic. `fmt/` cases check
the formatter. The agent examples run on one thread, so ThreadSanitizer is only a smoke test there. `DOV_BLESS=1 cargo test --test golden` rewrites expected files (review the diff).
CI runs everything on macOS (Intel) and Ubuntu, plus coverage (≥ 90% lines). A daily run repeats the macOS tests on an Apple chip.

## Docs

- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) ([PDF](docs/ARCHITECTURE.pdf)): why .dov, grammar,
  types, values, agents, a worked C lowering, the pipeline, diagnostics, limits, related work, threat model.
- [playground/](playground/): the static playground (`python3 scripts/build_playground.py`, no npm).
- [docs/SPEC.md](docs/SPEC.md): the v0.3 language specification (grammar + semantics).
- [docs/DESIGN.md](docs/DESIGN.md), [docs/MASTERPLAN.md](docs/MASTERPLAN.md), [CHANGELOG.md](CHANGELOG.md).

## Status: v0.3 (Phase 1: the type core)

Working: `i64`/`bool`/`str`, structs, enums + `match`, generics, `Option`/`Result`, slices, string
operations, `defer`, `import`, functions, `let`/`var`, agents (`spawn`/`send`), `extern "C"`,
checked arithmetic and indexing, diagnostics with hints, `dovc fmt`.

Limits: heap data is never freed, one scheduler thread, no methods/traits/closures, `match` is a
statement. Roadmap: [docs/MASTERPLAN.md](docs/MASTERPLAN.md).

## License

Dual-licensed under [Apache-2.0](LICENSE-APACHE) or [MIT](LICENSE-MIT), at your option.
