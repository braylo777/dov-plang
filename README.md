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
make examples                                         # runs all 12 examples against snapshots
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
warm-up run it does 30 rounds. Each round runs all 4 versions, one after the other. It reports the
median time, the ratio to plain C with a 95% bootstrap interval, and the peak memory. All raw samples
are in [`results/bench.json`](results/bench.json). In `slices`, `.dov` never frees memory; the C and Rust
versions do.

<!-- numbers:start -->
![tests](https://img.shields.io/badge/tests-398%20passing-brightgreen) ![examples](https://img.shields.io/badge/examples-12-blue) ![deps](https://img.shields.io/badge/dependencies-0-blue) ![version](https://img.shields.io/badge/version-0.3.0-informational)

| Metric | Value |
|---|---|
| Tests passing (`cargo test`) | 398 |
| Golden cases (run / fail / fmt) | 140 / 150 / 25 |
| Examples (`make examples`) | 12 |
| Crate dependencies | 0 |
| Rust lines (non-blank, non-comment) | 5320 |
| Compile time, `dovc emit-c` | 2.61 ms per 1,000 lines (10068 lines) |

Kernels: median of 30 runs, ratio to plain C, and its 95% bootstrap interval.

| Kernel | Plain C | .dov | Checked C | Rust | Peak memory, .dov / plain C |
|---|---|---|---|---|---|
| `fib` | 11.5 ms | 14.1 ms, 1.23x [1.22, 1.25] | 13.8 ms, 1.20x [1.19, 1.21] | 14.5 ms, 1.26x [1.25, 1.27] | 1392 KB / 1360 KB |
| `primes` | 17.8 ms | 17.6 ms, 0.99x [0.98, 1.01] | 17.6 ms, 0.99x [0.98, 1.00] | 18.1 ms, 1.02x [1.01, 1.04] | 1376 KB / 1360 KB |
| `collatz` | 81.4 ms | 112.0 ms, 1.38x [1.37, 1.38] | 114.8 ms, 1.41x [1.40, 1.42] | 108.4 ms, 1.33x [1.32, 1.34] | 1376 KB / 1344 KB |
| `slices` | 7.0 ms | 18.4 ms, 2.64x [2.56, 2.81] | 8.1 ms, 1.16x [1.09, 1.24] | 9.8 ms, 1.41x [1.36, 1.47] | 33696 KB / 19184 KB |

Measured 2026-12-25T23:46:13Z at `b8ce911` on Darwin arm64 Apple M2 Pro with Apple clang version 21.0.0 (clang-2100.5.3.3) and rustc 1.100.0 (0ef1bc386 2026-11-09). Source: [`results/metrics.json`](results/metrics.json).
<!-- numbers:end -->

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
