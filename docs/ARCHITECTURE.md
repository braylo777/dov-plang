# .dov pLang — Architecture (v0.3)

This document explains why .dov exists, what the language is, and how `dovc` turns it into C.
The normative rules are in [SPEC.md](SPEC.md); the design reasons in [DESIGN.md](DESIGN.md).
Every number below comes from [`results/metrics.json`](../results/metrics.json).

Chapters: 1 Why .dov · 2 Grammar (EBNF) · 3 Types and immutability · 4 Ownership and values ·
5 The agent model · 6 C11 lowering, a worked example · 7 The compiler pipeline · 8 Diagnostics ·
9 Limits and roadmap · 10 Related work · 11 Threat model

---

## 1. Why .dov

C and C++ give direct control and direct output, but three of their defaults cause many
bugs in concurrent systems code: mutable by default, shared memory between threads, and undefined
behavior on simple mistakes such as integer overflow or an out-of-range index.

.dov keeps the C output and the C interop, and flips those defaults:

- **Immutable by default.** `let` never changes. `var` must be written to allow change. .dov code
  cannot change heap data (string bytes, slice items) after it is made. C code gets copies of strings,
  so a C call that stays inside its buffers cannot change it either.
- **Agents, not threads.** State lives inside an `agent`. Other code reaches it only by `send`ing a
  message that holds copies of values. No program variable is ever shared, so there are no data races
  and no locks.
- **Checked arithmetic and indexing.** Overflow, division by zero and out-of-bounds indexes stop the
  program with a clear panic. There is no null: absence is `Option<T>`, failure is `Result<T, E>`.
  Deep recursion can overflow the native stack. That crashes the program without a panic message
  ([SPEC.md §16](SPEC.md#16-known-limits-v03)). C code that the program calls follows the rules of C.

The compiler emits readable C11 that any C compiler builds, and `extern "C"` calls libc or any C
library directly. The compiler is Rust with zero crate dependencies.

## 2. Grammar (EBNF)

The full grammar is in [SPEC.md §2](SPEC.md#2-grammar-ebnf); this is its outline.

```ebnf
program   = item* EOF ;
item      = fn_decl | extern_decl | agent_decl | struct_decl | enum_decl | import ;
fn_decl   = "fn" IDENT tparams? params ("->" type)? block ;
struct_decl = "struct" IDENT tparams? "{" fields "}" ;
enum_decl = "enum" IDENT tparams? "{" variant ("," variant)* ","? "}" ;
agent_decl= "agent" IDENT "{" (field | handler)* "}" ;
type      = "i64" | "bool" | "str" | "(" ")" | "[" type "]" | IDENT ("<" type ("," type)* ">")? ;
stmt      = let | assign | if | while | return | send | match | defer | expr ";" ;
expr      = precedence climbing over || && == != < <= > >= + - * / % and unary - ! ;
postfix   = primary ( "." IDENT | "[" expr "]" | "[" expr ".." expr "]" )* ;
```

The parser is hand-written recursive descent (`parser.rs`). One context flag handles the classic
ambiguity of `if x { … }` versus a struct literal `x { … }`: in the head of `if`, `while` and
`match`, a `{` after a name always starts the block.

## 3. Types and immutability

![The .dov type lattice](img/types.svg)

There is no subtyping and no implicit conversion. Two types are equal when their names and type
arguments are equal. The checker (`check.rs`) works in two passes:

1. **Declarations.** It registers every struct, enum and agent name first, so any type can mention
   any other. It resolves every written type, checks arity (`Option<i64>`, not `Option`), rejects a
   struct or enum that contains itself by value, and records function signatures.
2. **Bodies.** Each body is checked once. Expressions are checked against an *expected type*
   (from an annotation, a parameter, a return type, a field), and unknown types become inference
   variables that are solved by unification. At the end of each body every variable must be
   solved, or the error says which expression needs an annotation.

Generic bodies are checked once with their type parameters opaque, so a generic function cannot
use an operator on a `T`. Each call records its solved type arguments (`Info.targs`) for codegen.

Immutability is checked at every assignment. The root of an assignment target (`x` in `x.f.g = v`)
must be a `var` binding or a `var` field of the current agent. Parameters, `let` bindings,
`let` fields and `match` bindings cannot be assigned, and slice or string items never can.
A local let is also a C const; an agent let field is checked by dovc only.
So the C compiler checks the rule a second time for locals, but not for agent fields.

`match` is checked for exhaustiveness (every variant, or `_`; `true` and `false`; `_` for `i64` and
`str`) and for unreachable arms. A `match` whose arms all return counts as returning.

## 4. Ownership and values

![Values and the heap](img/values.svg)

.dov has no borrow checker because it does not need one for safety in v0.3:

- Every value is **copied** on assignment, on a call and into a message. Structs and enums are plain
  C values and are copied whole.
- A `str` or a slice is a small descriptor (`{pointer, length}` / `{buffer, offset, length}`) that
  points at heap data. That heap data is **immutable** after it is written and is **never freed**
  in v0.3. So copying a descriptor is always safe: no one can change or free what it sees.
- `append(xs, x)` is amortized O(1). When `xs` ends exactly where its buffer's written items end,
  the new item goes into the next free slot. No existing view can reach that slot, so no visible
  value changes. Otherwise the items are copied to a new buffer. A range `xs[a..b]` shares the
  buffer and copies nothing.

The cost is memory: long-running programs grow. Region- or reference-counted freeing is on the
roadmap (chapter 9); because the data is immutable, adding it will not change program meaning.

## 5. The agent model

![Agent mailbox flow](img/mailbox.svg)

An `agent` declares fields and handlers. `spawn A` allocates one and runs its field initializers.
`send h.m(args);` copies the arguments into a message and appends it to the **single global FIFO
queue**; it never runs the handler. After `main` returns, the runtime pops messages one at a time
and runs each handler to completion. A handler's own sends go to the end of the queue.

Consequences:

- Handlers never run at the same time, so an agent's fields need no lock.
- No two agents share mutable state: a message holds copies, and heap data inside is immutable.
- Messages are delivered in the order they were sent, on every run. The output is the same too, unless
  C calls return other results.

The runtime is one thread, so the generated programs are data-race free by construction. CI also
builds the four agent examples with `-fsanitize=thread` and checks their output
(`make tsan`, `agent_examples_pass_thread_sanitizer`).
TSan on 1 thread is a smoke test.
There is no second thread to race with, so a clean run is weak evidence; the argument for no data
races is the single thread and the copied messages. A multi-threaded scheduler is later work; the
language rules above were chosen so that it can be added without changing program meaning. In the
runtime, `append` must change first: it writes into a buffer that two agents can share, and that is
safe only on one thread.

## 6. C11 lowering, a worked example

![Source to C, side by side](img/lowering.svg)

Input:

```dov
enum Shape {
    Circle(i64),
    Square(i64),
}

fn area(s: Shape) -> i64 {
    defer print("measured");
    match s {
        Shape::Circle(r) => {
            return 3 * r * r;
        }
        Shape::Square(a) => {
            return a * a;
        }
    }
}

fn main() {
    let x = area(Shape::Circle(2));
    print(x);
}
```

Output of `dovc emit-c` (prelude items that are not used are left out of the C):

```c
typedef struct dov_t_5Shape dov_t_5Shape;
struct dov_t_5Shape { /* Shape */
    int32_t tag;
    union {
        struct { int64_t a0; } v_Circle;
        struct { int64_t a0; } v_Square;
    } u;
};
DOV_UNUSED static int64_t dov_fn_area(dov_t_5Shape v_s);
DOV_UNUSED static void dov_fn_main(void);
static int64_t dov_fn_area(dov_t_5Shape v_s) {
    (void)v_s;
    {
        const dov_t_5Shape dov_m1 = v_s;
        (void)dov_m1;
        switch (dov_m1.tag) {
        case 0: {
            const int64_t v_r = dov_m1.u.v_Circle.a0;
            (void)v_r;
            {
                const int64_t dov_ret2 = dov_mul(dov_mul(INT64_C(3), v_r, 10), v_r, 10);
                {
                    (void)((dov_print_str(DOV_S("measured", 8)), dov_print_nl()));
                }
                return dov_ret2;
            }
            break;
        }
        case 1: { /* same shape as case 0 */ }
        }
    }
    {
        (void)((dov_print_str(DOV_S("measured", 8)), dov_print_nl()));
    }
    dov_panic("missing return in `area`", 6);
}
static void dov_fn_main(void) {
    const int64_t v_x = dov_fn_area(((dov_t_5Shape){ .tag = 0, .u.v_Circle = { .a0 = INT64_C(2) } }));
    (void)v_x;
    (void)((dov_print_i64(v_x), dov_print_nl()));
}
```

What to notice:

- **Enum → tagged union.** The tag is the variant index; each payload variant is a union member.
  The type name `dov_t_5Shape` is a length-prefixed mangling, so generic instances such as
  `Option<[i64]>` get unique names (`dov_t_6OptionISlE`).
- **`match` → `switch`.** The scrutinee is evaluated once into a `const` temporary. Each binder
  becomes a `const` local read from the payload.
- **`defer`.** The return value is computed into `dov_ret2` first, then every active deferred
  block runs (innermost and latest first), then the function returns. The fall-through copy at the
  end handles leaving the block normally.
- **Checked arithmetic.** `*` becomes `dov_mul(a, b, line)`, an inline function in `dov_rt.h` that
  panics on overflow with the source line. Index and range operations call similar inline checks.
- **Operand order.** C may evaluate the operands of one expression in any order; .dov goes left to right.
  When two or more operands can print, panic or call, each of these goes to a temporary first:
  `f(a(), b())` becomes `(dov_x1 = dov_fn_a(), dov_x2 = dov_fn_b(), dov_fn_f(dov_x1, dov_x2))`.
- **Strict C.** `(void)x;` lines and `DOV_UNUSED` keep `-Wall -Wextra -Werror` quiet for code that
  is legal .dov but unused. Every golden program's C is built that way, and with ASan/UBSan.

Generic functions are emitted once per concrete instance: `first<i64>` becomes `dov_gfn_5first_l`,
`first<str>` becomes `dov_gfn_5first_s`. The prefix `dov_gfn_` and the length of the name keep these names
apart from `dov_fn_<name>`, the name of each non-generic function. Codegen keeps a work queue of instances that the reachable
code calls, starting from every non-generic function and handler. A generic item that uses itself with a
larger type would fill the queue without end, so codegen stops with an error at fixed limits
([SPEC.md §19](SPEC.md#19-generics)). `dovc check` runs codegen too, so it finds the same error.

## 7. The compiler pipeline

![dovc pipeline](img/pipeline.svg)

| Stage | File | Job |
|---|---|---|
| Load | `lib.rs` | prelude (file 0), the main file (file 1), then each import once (by canonical path) |
| Lex | `lexer.rs` | tokens with `Pos { file, line, col }`; comments kept for the formatter |
| Parse | `parser.rs` | recursive descent to the AST (`ast.rs`); layout facts for `fmt` |
| Check | `check.rs` | declarations, types, inference, generics, exhaustiveness, immutability |
| Codegen | `codegen.rs` | monomorphization, type definitions in dependency order, C11 text |
| Build | `lib.rs` | write `prog.c` + `dov_rt.{h,c}`, run `$CC -std=c11 -O2` |
| Format | `fmt.rs` | token-stream layout; re-lexes its output to prove nothing changed |

Imports merge all items into one namespace. Each item keeps the file id in its positions, so a
diagnostic in an imported file names that file. Measured compile speed of the front end plus C
generation is in the README table (`bench/run.py`, a generated 10,000-line program).

## 8. Diagnostics

Every error is a `Diag { pos, msg, hint }`. The renderer prints the classic `file:line:col:` head
that editors parse, then the source line, a caret under the column (tabs kept so it lines up) and
a one-line hint:

```text
tests/golden/fail/struct_assign_field_of_let.dov:7:5: error: cannot assign to a field of immutable binding `p`
  |
7 |     p.x = 2;
  |     ^
  = hint: declare it with `var p` instead of `let p` to allow mutation
```

Unknown names get a "did you mean" hint (edit distance ≤ 2). Every error kind has a golden test in
`tests/golden/fail/` whose `.err` file holds the exact output; the harness also checks that every
diagnostic has a position, a caret and a hint. `dovc check --json` prints the same error as JSON
(`Sources::json`), and the harness compares the two for every case. `dovc` reports the first error only.

## 9. Limits and roadmap

Limits of v0.3 (see [SPEC.md §16](SPEC.md#16-known-limits-v03)):

- heap data and agents are never freed;
- no methods, traits, closures, nested patterns, `for`, `break` or `continue`; `match` is a statement;
- `==` only on `i64`, `bool`, `str`;
- imports share one namespace (no qualified names yet);
- one scheduler thread;
- the first error only.

Roadmap ([MASTERPLAN.md](MASTERPLAN.md)): memory reclamation that keeps the immutable-heap rule,
a multi-threaded agent scheduler with the same message semantics, qualified module names,
methods and traits, `for` loops, and more than one diagnostic per run.

## 10. Related work

- **[Deny Capabilities for Safe, Fast Actors](https://doi.org/10.1145/2824815.2824816)** (Clebsch,
  Drossopoulou, Blessing, McNeil, 2015) gives the actor language Pony a type system in which a
  reference states what other aliases are denied, so actors can share memory and still have no data
  races, checked at compile time. .dov has no reference capabilities: it copies message values, shares
  only immutable heap data, and runs all agents on one thread.
- **[Tracking Capabilities for Safer Agents](https://arxiv.org/abs/2603.00991)** (Odersky, Zhao, Xu,
  Bračevac, Pham, 2026) has AI agents write their tool calls as Scala 3 code with capture checking, so
  the type system tracks which effects and resources the code can use. In .dov an agent is a state
  container, not an AI model, and the only effect control is a list of allowed C function names
  (`--allow-extern`); .dov types do not track effects.
- **[Verified Low-Level Programming Embedded in F*](https://arxiv.org/abs/1703.00053)** (Protzenko and
  others, 2017) presents Low\*, a small subset of C embedded in the proof language F\*. Typing gives
  memory safety, programmers can prove functional correctness, and the translation to C is proved to
  keep the meaning. .dov also
  compiles to C, but it has no proofs: it uses run-time checks and tests.
- **[A Formal Model of Checked C](https://arxiv.org/abs/2201.13394)** (Li, Liu, Postol, Lampropoulos,
  Van Horn, Hicks, 2022) models Checked C, a C dialect for spatial memory safety, in Coq and proves
  that a spatial safety error can be blamed on code marked unchecked. .dov is a separate language, not
  a C dialect; it checks every index at run time, and it has no formal model.
- **[Towards Understanding the Runtime Performance of Rust](https://par.nsf.gov/biblio/10429295)**
  (Zhang, Zhang, Portokalidis, Xu, 2023) compares matched Rust and C micro benchmarks and traces most of
  Rust's extra time to run-time checks and language restrictions. The .dov benchmark is
  only a few small kernels: `bench/run.py` compares .dov with plain C, C with the same checks, and Rust.

## 11. Threat model

The goal is to stop common mistakes in .dov code from becoming silent memory corruption or data races.
.dov is not a sandbox: do not use it to run code that you do not trust.

Trusted parts: `dovc`, the C compiler (`cc`) and the system C library, the runtime (`dov_rt.c`,
`dov_rt.h`), and every C function that the program calls. A bug in one of these can break each control
below.

| Threat | Control | Not covered |
|---|---|---|
| Integer overflow, division by zero | Checked operations; the program panics and exits with 101 | The panic stops the whole program, with all its agents and queued messages |
| Out-of-bounds index or range | Bounds check on every `x[i]` and `x[a..b]` | Reads and writes inside C functions |
| Use after free, double free | .dov code has no `free`; heap data and agents are never freed | Memory grows without limit; C functions can free their own pointers wrongly |
| Data race between agents | One thread, messages hold copies, shared heap data is immutable | Threads that a C function starts |
| Change of immutable data | `dovc` rejects the assignment; a local `let` is also a C `const`; C gets copies of strings | An agent `let` field has no C `const`; a C function that writes outside its copy |
| Harmful or unexpected C call | `dovc externs` lists the calls; `--allow-extern` limits the names | What an allowed C function does; a prototype that does not match the C function |
| Stack exhaustion | A nesting limit for source code in `dovc` | Deep recursion at run time crashes without a panic message |
| Endless loop or message flood | Loops are kept as written; no time limit | A handler that does not return blocks all agents; the message queue has no limit |
| Source text that displays in a different order than it compiles | `dovc` rejects bidirectional control characters | Names that look alike; identifiers are ASCII only, but `l` and `1` still look alike |
| Wrong C from a compiler bug | Golden tests build the C with `-Wall -Wextra -Werror` and run it with ASan and UBSan | No proof that the C has the meaning of the .dov source |
