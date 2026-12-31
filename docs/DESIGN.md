# .dov pLang — design (v0.1, still current for v0.2)

This file explains *why* the language is the way it is. The normative rules (full EBNF grammar,
semantics, panics, diagnostics, canonical format) are in [SPEC.md](SPEC.md). If the two differ,
SPEC.md is correct.

## Goals
A modern rewrite of C/C++ for agentic systems: C-level output and C interop, with immutability,
memory safety and message-passing concurrency as defaults, not add-ons.

## Grammar sketch (see SPEC.md §2 for the full EBNF)
```
program  = item*
item     = fn | extern | agent
fn       = "fn" IDENT "(" params? ")" ("->" type)? block
extern   = "extern" "\"C\"" "fn" IDENT "(" params? ")" ("->" type)? ";"
agent    = "agent" IDENT "{" (field | handler)* "}"
field    = ("let" | "var") IDENT (":" type)? "=" expr ";"
handler  = "on" IDENT "(" params? ")" block
type     = "i64" | "bool" | "str" | "()" | IDENT        (IDENT = agent handle)
stmt     = ("let"|"var") IDENT (":" type)? "=" expr ";"
         | IDENT "=" expr ";"
         | "if" expr block ("else" (if | block))?
         | "while" expr block
         | "return" expr? ";"
         | "send" primary "." IDENT "(" args? ")" ";"
         | expr ";"
expr     = binary with precedence  || < && < == != < < <= > >= < + - < * / %  ; unary - !
primary  = INT | STRING | true | false | IDENT | IDENT "(" args ")" | "spawn" IDENT | "(" expr ")"
```
Comments: `// ...`. Integers allow `_` separators.

## Immutability
- `let` bindings, parameters and `let` agent fields cannot be reassigned. The checker rejects it.
  For local bindings, codegen also emits `const`, so the C compiler checks them again. Agent fields have no `const`.
- `var` opts in to mutation. Agent `var` fields can change only inside that agent's own handlers.
- All v0.1 values (`i64`, `bool`, `str` literals, agent handles) are immutable values, so every
  message is immutable by construction.

## Agents
- `spawn A` allocates agent state and returns a handle (type `A`).
- `send h.m(args)` copies the arguments into a message and appends it to one global FIFO queue.
- After `main` returns, the runtime delivers messages in order, one at a time, each to completion.
- Result: no locks, no data races, and a fixed delivery order. SPEC.md §11 says when the output is
  the same on every run.
- v0.3 plan: N worker threads, one mailbox per agent, same per-agent ordering guarantee.

## Safety
- `+ - *` and unary `-` panic on overflow; `/` and `%` panic on zero (exit code 101, line number).
- No null and no raw pointers in safe code (v0.1 has no pointer types at all).
- Ownership: v0.1 has no heap values, so there is nothing to move yet. Later phases add structs and
  heap values with single ownership, moves, and `&` / `&var` borrows checked at compile time.

## C interop
- `extern "C" fn name(...) -> T;` emits a C prototype and a direct call. Allowed types: `i64`
  (C `long`), `bool`, `str` (`const char *`), `()` (void).
- Generated code includes only `dov_rt.h`, which declares no libc functions, so extern
  declarations cannot clash with headers.
- C gets and returns copies of strings, so a C call cannot change a `let` string.
- v0.1 targets LP64 platforms (macOS, Linux 64-bit). A static assert enforces it.

## Known v0.1 limits
- Call arguments and binary operands followed the C order of evaluation, which is unspecified. This limit
  is gone: they now run left to right (SPEC.md §8).
- Strings are literals only; no concatenation or heap strings yet.
- One file per program; no modules.
- `extern "C"` prototypes are trusted: `i64` maps to C `long`. Declaring a C function with the wrong
  types (e.g. `abs`, which takes `int`) is undefined behavior, as in C. v0.4 imports real headers.
- Very deep recursion overflows the native stack (crash, no panic message). No stack guard yet.
- The literal `-9223372036854775808` is rejected; write `-9223372036854775807 - 1`.
