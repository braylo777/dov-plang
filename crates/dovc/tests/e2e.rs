//! End-to-end: compile real `.dov` files with the `dovc` binary and run them.

use std::path::{Path, PathBuf};
use std::process::Command;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn dovc(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_dovc"))
        .args(args)
        .current_dir(root())
        .output()
        .unwrap()
}

fn run_ok(file: &str) -> String {
    let o = dovc(&["run", file]);
    assert!(
        o.status.success(),
        "{file} failed: {}",
        String::from_utf8_lossy(&o.stderr)
    );
    String::from_utf8(o.stdout).unwrap()
}

fn temp_src(name: &str, src: &str) -> String {
    let f = dovc::scratch_dir().unwrap().join(name);
    std::fs::write(&f, src).unwrap();
    f.to_str().unwrap().to_string()
}

#[test]
fn hello_world() {
    assert_eq!(run_ok("examples/hello.dov"), "Hello, .dov!\n");
}

#[test]
fn agent_counter() {
    assert_eq!(
        run_ok("examples/agent_counter.dov"),
        "[1] counter total = 42\n"
    );
}

#[test]
fn ffi_and_loops() {
    assert_eq!(
        run_ok("examples/ffi.dov"),
        "labs(-42) = 42\nfib(50) = 12586269025\n"
    );
}

#[test]
fn agent_messages_are_fifo_and_deterministic() {
    let f = temp_src(
        "fifo.dov",
        r#"
agent Echo { on say(n: i64) { print(n); } }
agent Relay {
    on fwd(to: Echo, n: i64) { send to.say(n * 10); }
}
fn main() {
    let e = spawn Echo;
    let r = spawn Relay;
    send r.fwd(e, 1);
    send e.say(2);
    send r.fwd(e, 3);
}
"#,
    );
    let first = run_ok(&f);
    // Global FIFO: fwd(1), say(2), fwd(3), then the relayed say(10), say(30).
    assert_eq!(first, "2\n10\n30\n");
    for _ in 0..3 {
        assert_eq!(run_ok(&f), first);
    }
}

#[test]
fn overflow_panics_instead_of_wrapping() {
    let f = temp_src(
        "ovf.dov",
        "fn main() {\n  var x = 9223372036854775807;\n  x = x + 1;\n}\n",
    );
    let o = dovc(&["run", &f]);
    assert_eq!(o.status.code(), Some(101));
    assert!(String::from_utf8_lossy(&o.stderr).contains("integer overflow in `+` (line 3)"));
}

#[test]
fn division_by_zero_panics() {
    let f = temp_src(
        "div.dov",
        "fn d(a: i64, b: i64) -> i64 { return a / b; }\nfn main() { print(d(1, 0)); }\n",
    );
    let o = dovc(&["run", &f]);
    assert_eq!(o.status.code(), Some(101));
    assert!(String::from_utf8_lossy(&o.stderr).contains("division by zero"));
}

#[test]
fn strings_bools_and_branches() {
    let f = temp_src(
        "misc.dov",
        r#"
fn sign(n: i64) -> str {
    if n < 0 { return "neg"; } else if n == 0 { return "zero"; } else { return "pos"; }
}
fn main() {
    print(sign(-5), " ", sign(0), " ", sign(7));
    print("a" == "a", " ", "a" != "b", " ", !(1 > 2) && true);
    print("tab\there \"quoted\" é");
}
"#,
    );
    assert_eq!(
        run_ok(&f),
        "neg zero pos\ntrue true true\ntab\there \"quoted\" é\n"
    );
}

fn strict_cc(file: &Path) {
    let o = Command::new("cc")
        .args(["-std=c11", "-Wall", "-Wextra", "-Werror", "-fsyntax-only"])
        .arg(file)
        .output()
        .unwrap();
    assert!(
        o.status.success(),
        "{}: {}",
        file.display(),
        String::from_utf8_lossy(&o.stderr)
    );
}

/// Generated C and the runtime must pass a strict compile, not only `-w`.
#[test]
fn generated_c_is_warning_free() {
    let dir = dovc::scratch_dir().unwrap();
    std::fs::write(dir.join("dov_rt.h"), dovc::RUNTIME_H).unwrap();
    std::fs::write(dir.join("dov_rt.c"), dovc::RUNTIME_C).unwrap();
    for ex in ["hello", "agent_counter", "ffi"] {
        let src = std::fs::read_to_string(root().join(format!("examples/{ex}.dov"))).unwrap();
        let c = dir.join(format!("{ex}.c"));
        std::fs::write(&c, dovc::compile_to_c(&src).unwrap()).unwrap();
        strict_cc(&c);
    }
    let extra = "fn f(n: i64) -> i64 { if n == 0 { return 0; } return n + f(n - 1); }\n\
                 fn unused(x: i64, y: bool) {}\n\
                 fn main() { while f(1) != 1 { } unused(1, true); print(f(3)); }\n";
    let c = dir.join("extra.c");
    std::fs::write(&c, dovc::compile_to_c(extra).unwrap()).unwrap();
    strict_cc(&c);
    strict_cc(&dir.join("dov_rt.c"));
}

#[test]
fn fmt_cli_check_and_rewrite() {
    let f = temp_src("messy.dov", "fn main(){print(1);}\n");
    let o = dovc(&["fmt", "--check", &f]);
    assert_eq!(o.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&o.stderr).contains("is not formatted"));
    assert!(dovc(&["fmt", &f]).status.success());
    assert_eq!(
        std::fs::read_to_string(&f).unwrap(),
        "fn main() {\n    print(1);\n}\n"
    );
    assert!(dovc(&["fmt", "--check", &f]).status.success());
    let bad = temp_src("bad.dov", "fn main( {\n");
    let o = dovc(&["fmt", &bad]);
    assert_eq!(o.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&o.stderr).contains("= hint: "));
}

#[test]
fn examples_are_formatted() {
    for ex in ["hello", "agent_counter", "ffi"] {
        let o = dovc(&["fmt", "--check", &format!("examples/{ex}.dov")]);
        assert!(
            o.status.success(),
            "{ex}: {}",
            String::from_utf8_lossy(&o.stderr)
        );
    }
}

#[test]
fn build_errors_render_full_diagnostics() {
    let f = temp_src("err.dov", "fn main() {\n    let x = 1;\n    x = 2;\n}\n");
    let o = dovc(&["run", &f]);
    assert_eq!(o.status.code(), Some(1));
    let e = String::from_utf8_lossy(&o.stderr);
    assert!(
        e.contains(":3:5: error: cannot assign to immutable binding `x`"),
        "{e}"
    );
    assert!(
        e.contains("3 |     x = 2;\n  |     ^\n  = hint: declare it with `var x`"),
        "{e}"
    );
}

#[test]
fn version_and_usage() {
    let o = dovc(&["--version"]);
    assert!(
        String::from_utf8_lossy(&o.stdout).starts_with(concat!("dovc ", env!("CARGO_PKG_VERSION")))
    );
    assert_eq!(dovc(&[]).status.code(), Some(2));
}

/// Each example must print exactly `examples/expected/NAME.stdout`, and its C must
/// compile with `-std=c11 -Wall -Wextra -Werror`.
fn example(name: &str) {
    let file = format!("examples/{name}.dov");
    let want =
        std::fs::read_to_string(root().join(format!("examples/expected/{name}.stdout"))).unwrap();
    assert_eq!(run_ok(&file), want, "{file}");
    let src = std::fs::read_to_string(root().join(&file)).unwrap();
    let c = dovc::compile_file(&src, root().join(&file).to_str().unwrap()).unwrap();
    let dir = dovc::scratch_dir().unwrap();
    std::fs::write(dir.join("dov_rt.h"), dovc::RUNTIME_H).unwrap();
    std::fs::write(dir.join("dov_rt.c"), dovc::RUNTIME_C).unwrap();
    std::fs::write(dir.join("prog.c"), c).unwrap();
    strict_cc(&dir.join("prog.c"));
}

macro_rules! examples {
    ($($name:ident),*) => { $( #[test] fn $name() { example(stringify!($name).trim_start_matches("example_")); } )* };
}

examples!(
    example_hello,
    example_agent_counter,
    example_ffi,
    example_shapes,
    example_generics,
    example_wordfreq,
    example_defer,
    example_sieve,
    example_json,
    example_agent_pipeline,
    example_agent_bank,
    example_agent_pingpong,
    example_escrow_split
);

#[test]
fn there_are_thirteen_examples() {
    let n = std::fs::read_dir(root().join("examples"))
        .unwrap()
        .filter(|e| {
            let n = e.as_ref().unwrap().file_name();
            let n = n.to_string_lossy();
            n.ends_with(".dov") && !n.starts_with("._")
        })
        .count();
    assert_eq!(n, 13);
}

/// The agent examples also run under ThreadSanitizer (skipped where TSan is unavailable,
/// unless DOV_REQUIRE_SAN is set).
#[test]
fn agent_examples_pass_thread_sanitizer() {
    let probe_dir = dovc::scratch_dir().unwrap();
    let probe = probe_dir.join("p.c");
    std::fs::write(&probe, "int main(void) { return 0; }\n").unwrap();
    let cc = std::env::var("CC").unwrap_or_else(|_| "cc".into());
    let ok = Command::new(&cc)
        .args(["-fsanitize=thread", "-o"])
        .arg(probe_dir.join("p"))
        .arg(&probe)
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
        && Command::new(probe_dir.join("p"))
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
    if !ok {
        assert!(
            std::env::var_os("DOV_REQUIRE_SAN").is_none(),
            "TSan required but unavailable"
        );
        eprintln!("note: -fsanitize=thread unavailable; skipping");
        return;
    }
    for name in [
        "agent_counter",
        "agent_pipeline",
        "agent_bank",
        "agent_pingpong",
    ] {
        let file = root().join(format!("examples/{name}.dov"));
        let src = std::fs::read_to_string(&file).unwrap();
        let c = dovc::compile_file(&src, file.to_str().unwrap()).unwrap();
        let exe = dovc::scratch_dir().unwrap().join(name);
        dovc::build_c(&c, &exe, &["-g", "-fsanitize=thread"]).unwrap();
        let out = Command::new(&exe).output().unwrap();
        assert!(
            out.status.success(),
            "{name}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let want = std::fs::read_to_string(root().join(format!("examples/expected/{name}.stdout")))
            .unwrap();
        assert_eq!(
            String::from_utf8_lossy(&out.stdout),
            want,
            "{name} under TSan"
        );
    }
}

/// Deep source gives a diagnostic with a position (exit 1), not a native stack overflow.
#[test]
fn deep_nesting_is_a_diagnostic() {
    let check = |cmd: &str, src: &str| {
        let o = dovc(&[cmd, &temp_src("deep.dov", src)]);
        let err = String::from_utf8_lossy(&o.stderr).to_string();
        (o.status.code(), err)
    };
    // Source `a open*n b close*n c`, and the largest n that compiles.
    let shapes = [
        ("fn main() { let x = ", "(", "1", ")", "; }", 126),
        ("fn main() { let x = ", "- ", "1", "", "; }", 126),
        ("fn main() { ", "if true { ", "", "}", " }", 127),
        ("fn main() { ", "defer ", "print(1);", "", " }", 125),
        (
            "fn main() { if true {}",
            " else if true {}",
            "",
            "",
            " }",
            126,
        ),
        ("fn f(a: ", "[", "i64", "]", ") {} fn main() {}", 128),
        ("fn main() { let x = 1", " + 1", "", "", "; }", 255),
        ("fn main() { let x = \"a\"", "[0..1]", "", "", "; }", 255),
    ];
    for (a, open, b, close, c, max) in shapes {
        let src = |n| format!("{a}{}{b}{}{c}", open.repeat(n), close.repeat(n));
        for n in [20_000, max + 1] {
            for cmd in ["check", "fmt"] {
                let (code, err) = check(cmd, &src(n));
                assert_eq!(code, Some(1), "{n} x `{open}`: {err}");
                assert!(err.contains("nested too deeply"), "{err}");
                assert!(err.contains("deep.dov:1:"), "{err}");
            }
        }
        let (code, err) = check("emit-c", &src(max));
        assert_eq!(code, Some(0), "{max} x `{open}`: {err}");
    }
    // Chains in parentheses add up: the tree is deep, the source is not.
    let e = (0..100).fold("1".to_string(), |e, _| {
        format!("({e}{})", " + 1".repeat(200))
    });
    let (code, err) = check("check", &format!("fn main() {{ let x = {e}; }}"));
    assert_eq!(code, Some(1), "{err}");
    // Statements side by side do not add up.
    let sends = "send e.say(1); ".repeat(1000);
    let src = format!("agent E {{ on say(n: i64) {{}} }} fn main() {{ let e = spawn E; {sends}}}");
    assert_eq!(check("check", &src), (Some(0), String::new()));
}

#[test]
fn generic_instance_limits() {
    let check = |src: &str| {
        let o = dovc(&["check", &temp_src("limits.dov", src)]);
        (
            o.status.code(),
            String::from_utf8_lossy(&o.stderr).into_owned(),
        )
    };
    // The type argument of `id` nests 64 levels, then 65.
    let deep = |n: usize| {
        let t = format!("{}i64{}", "[".repeat(n - 1), "]".repeat(n - 1));
        format!("fn id<T>(x: T) -> T {{ return x; }} fn main() {{ let x: {t} = id([]); }}")
    };
    assert_eq!(check(&deep(64)), (Some(0), String::new()));
    let (code, err) = check(&deep(65));
    assert_eq!(code, Some(1), "{err}");
    assert!(err.contains("nest more than 64 levels deep"), "{err}");
    // Functions without type parameters do not count.
    let plain: String = (0..10_050).map(|i| format!("fn f{i}() {{}}\n")).collect();
    let src = format!("{plain}fn main() {{ let x = Some(1); }}");
    assert_eq!(check(&src), (Some(0), String::new()));
}

/// C may evaluate the arguments of a call in any order, and clang goes left to right. These macros
/// swap the parameters, so here clang takes the operands right to left. The output must not change.
#[test]
fn operand_order_does_not_depend_on_cc() {
    let case = root().join("tests/golden/run/eval_order");
    let read = |ext: &str| std::fs::read_to_string(case.with_extension(ext)).unwrap();
    let c = dovc::compile_file(&read("dov"), "eval_order.dov").unwrap();
    let mut swap = String::from("#include \"dov_rt.h\"\n");
    for (ret, name, ty, last) in [
        ("int64_t", "dov_add", "int64_t", "int32_t"),
        ("int64_t", "dov_sub", "int64_t", "int32_t"),
        ("dov_slice", "dov_concat", "dov_slice", "size_t"),
    ] {
        swap += &format!(
            "static inline {ret} {name}_r({last} z, {ty} b, {ty} a) {{ return {name}(a, b, z); }}\n\
             #define {name}(a, b, z) {name}_r(z, b, a)\n"
        );
    }
    // Swaps the prototype and the definition too.
    swap += "#define dov_fn_three(a, b, c) dov_fn_three_r(c, b, a)\n";
    let exe = dovc::scratch_dir().unwrap().join("swapped");
    dovc::build_c(&c.replace("#include \"dov_rt.h\"\n", &swap), &exe, &[]).unwrap();
    let o = std::process::Command::new(&exe).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&o.stdout), read("stdout"));
    assert_eq!(String::from_utf8_lossy(&o.stderr), read("stderr"));
}

/// (exit code, stdout, stderr) of one `dovc` call.
fn outcome(args: &[&str]) -> (Option<i32>, String, String) {
    let o = dovc(args);
    let text = |b: &[u8]| String::from_utf8_lossy(b).to_string();
    (o.status.code(), text(&o.stdout), text(&o.stderr))
}

/// Line 5 calls `labs`; line 6 calls `system`, then `labs`; `srand` is declared, never called.
const TWO_C_FNS: &str = r#"extern "C" fn labs(x: i64) -> i64;
extern "C" fn system(cmd: str) -> i64;
extern "C" fn srand(seed: i64);
fn main() {
    print(labs(-1));
    print(system("echo ran"), labs(-2));
}
"#;

#[test]
fn externs_lists_each_c_function_with_its_calls() {
    let f = temp_src("two.dov", TWO_C_FNS);
    let want = format!("labs: {f}:5:11, {f}:6:31\nsystem: {f}:6:11\n");
    assert_eq!(outcome(&["externs", &f]), (Some(0), want, String::new()));
    let none = outcome(&["externs", "examples/hello.dov"]);
    assert_eq!(none, (Some(0), String::new(), String::new()));
}

/// Calls in imported files, generic functions that nothing calls, `defer` and agents all count.
#[test]
fn externs_finds_calls_everywhere() {
    let lib = temp_src(
        "lib.dov",
        "extern \"C\" fn labs(x: i64) -> i64;\nfn unused<T>(t: T) { labs(1); }\n",
    );
    let main = Path::new(&lib).with_file_name("main.dov");
    let src = r#"import "lib.dov";
extern "C" fn getenv(k: str) -> str;
extern "C" fn srand(n: i64);
extern "C" fn rand() -> i64;
agent A {
    let home = getenv("HOME");
    on go() { srand(1); }
}
fn main() { defer rand(); }
"#;
    std::fs::write(&main, src).unwrap();
    let main = main.to_str().unwrap();
    let want =
        format!("getenv: {main}:6:16\nlabs: {lib}:2:22\nrand: {main}:9:19\nsrand: {main}:7:15\n");
    assert_eq!(outcome(&["externs", main]), (Some(0), want, String::new()));
    let (code, _, err) = outcome(&["check", main, "--allow-extern", "getenv,rand,srand"]);
    assert_eq!(code, Some(1));
    assert!(err.starts_with(&format!("{lib}:2:22: error: ")), "{err}");
}

#[test]
fn externs_reports_errors() {
    let bad = temp_src("bad.dov", "fn main( {\n");
    let (code, out, err) = outcome(&["externs", &bad]);
    assert_eq!((code, out.as_str()), (Some(1), ""));
    assert!(err.contains("bad.dov:1:10: error: "), "{err}");
    assert_eq!(outcome(&["externs", "no/such.dov"]).0, Some(2));
    assert_eq!(outcome(&["externs"]).0, Some(2));
}

#[test]
fn allow_extern_stops_the_compile() {
    let f = temp_src("two.dov", TWO_C_FNS);
    let exe = Path::new(&f).with_file_name("exe");
    let exe = exe.to_str().unwrap();
    for cmd in [&["check"][..], &["emit-c"], &["build", "-o", exe], &["run"]] {
        let (code, out, err) = outcome(&[cmd, &["--allow-extern", "labs", &f]].concat());
        assert_eq!((code, out.as_str()), (Some(1), ""), "{cmd:?}: {err}");
        let head = format!("{f}:6:11: error: C function `system` is not allowed\n");
        assert!(err.starts_with(&head), "{cmd:?}: {err}");
        assert!(err.contains(" = hint: remove the call, or add `system`"));
    }
    assert!(!Path::new(exe).exists());
    let (code, out, _) = outcome(&["check", "--json", "--allow-extern", "labs", &f]);
    assert_eq!(code, Some(1));
    assert!(out.contains(r#""line":6,"column":11,"message":"C function `system` is not"#));
}

#[test]
fn allow_extern_accepts_a_complete_list() {
    let f = temp_src("two.dov", TWO_C_FNS);
    // `system` writes through its own stdout; the order against `print` is not fixed.
    let (code, out, err) = outcome(&["run", &f, "--allow-extern", "labs,system"]);
    assert_eq!((code, err.as_str()), (Some(0), ""));
    assert!(out.contains("ran\n") && out.contains("02\n"), "{out}");
    // A name that the program does not call is fine: the list is an upper limit.
    let ok = outcome(&["check", "--allow-extern", "labs,strlen", "examples/ffi.dov"]);
    assert_eq!(ok.0, Some(0));
}

#[test]
fn empty_allow_extern_list_allows_no_c_call() {
    let (code, _, err) = outcome(&["check", "--allow-extern", "", "examples/ffi.dov"]);
    assert_eq!(code, Some(1));
    assert!(err.contains("C function `labs` is not allowed"), "{err}");
    let ok = outcome(&["check", "--allow-extern", "", "examples/hello.dov"]);
    assert_eq!(ok.0, Some(0));
}

#[test]
fn bad_options_exit_2() {
    let f = "examples/ffi.dov";
    for (args, want) in [
        (&["check", f, "--allow-extern"][..], "needs a list"),
        (&["check", "--allow-extern", "labs,", f], "`` is not a C"),
        (
            &["check", "--allow-extern", "labs, abs", f],
            "` abs` is not",
        ),
        (&["check", "--allow-extern", "1x", f], "`1x` is not a C"),
        (&["check", "--allow-extern", f], "is not a C function name"),
        (
            &["check", "--allow-extern", "a", "--allow-extern", "b", f],
            "given twice",
        ),
        (&["check", "--allow-extern=labs", f], "unknown option"),
        (&["run", f, "--alow-extern", "labs"], "unknown option"),
        (&["build", "--json", f], "unknown option `--json`"),
        (&["externs", "--allow-extern", "labs", f], "unknown option"),
        (&["check", f, "examples/hello.dov"], "unexpected argument"),
        (&["check", "--json"], "usage:"),
        (&["frob", f], "usage:"),
    ] {
        let (code, out, err) = outcome(args);
        assert_eq!((code, out.as_str()), (Some(2), ""), "{args:?}: {err}");
        assert!(err.contains(want), "{args:?}: {err}");
    }
    assert_eq!(outcome(&["build", f, "-o"]).0, Some(1));
}

/// The golden `fail` cases check the JSON of every error; this checks the other outcomes.
#[test]
fn check_json_without_a_compile_error() {
    let ok = outcome(&["check", "--json", "examples/ffi.dov"]);
    assert_eq!(ok, (Some(0), "[]\n".into(), String::new()));
    let (code, out, err) = outcome(&["check", "--json", "no/such.dov"]);
    assert_eq!((code, out.as_str()), (Some(2), ""));
    assert!(err.contains("cannot read no/such.dov"), "{err}");
}
