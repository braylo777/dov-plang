//! `dovc` command-line driver.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{exit, Command};

use dovc::codegen::generate;

const USAGE: &str = concat!(
    "dovc ",
    env!("CARGO_PKG_VERSION"),
    " — the .dov pLang compiler

usage:
  dovc check  <file.dov>              parse + type/immutability check
  dovc emit-c <file.dov>              print generated C11
  dovc build  <file.dov> [-o <out>]   compile to a native binary
  dovc run    <file.dov>              compile and run
  dovc externs <file.dov>             list the C functions the program calls
  dovc fmt    [--check] <file.dov>... format files in place (--check: only report)

options:
  --json                              check: print errors as a JSON array on stdout
  --allow-extern <a,b>                check, emit-c, build, run: calls to other C functions
                                      are errors (\"\" allows none)"
);

fn read(file: &str) -> String {
    std::fs::read_to_string(file).unwrap_or_else(|e| {
        eprintln!("dovc: cannot read {file}: {e}");
        exit(2)
    })
}

fn fail(msg: String) -> ! {
    eprintln!("{msg}");
    exit(1)
}

fn usage() -> ! {
    eprintln!("{USAGE}");
    exit(2)
}

fn bad_usage(msg: String) -> ! {
    eprintln!("dovc: {msg}");
    exit(2)
}

struct Options<'a> {
    file: &'a str,
    out: Option<&'a str>,
    json: bool,
    /// `None` = no limit. `Some` of an empty list = no C call at all.
    allow: Option<Vec<&'a str>>,
}

/// Read the arguments after `cmd`. An unknown one is an error: a typing mistake in
/// `--allow-extern` must not turn the limit off.
fn options<'a>(cmd: &str, args: &'a [String]) -> Options<'a> {
    let (mut file, mut out, mut json, mut allow) = (None, None, false, None);
    let mut args = args.iter().map(String::as_str);
    while let Some(a) = args.next() {
        match a {
            "-o" if cmd == "build" => {
                let path = args.next();
                out = Some(path.unwrap_or_else(|| fail("dovc: -o needs a path".into())));
            }
            "--json" if cmd == "check" => json = true,
            "--allow-extern" if cmd != "externs" => {
                if allow.is_some() {
                    bad_usage("--allow-extern is given twice; write one list".into());
                }
                let list = args.next().unwrap_or_else(|| {
                    bad_usage("--allow-extern needs a list, for example `labs,strlen`".into())
                });
                allow = Some(names(list));
            }
            _ if a.starts_with('-') => bad_usage(format!("unknown option `{a}` for `{cmd}`")),
            _ if file.is_some() => bad_usage(format!("unexpected argument `{a}`")),
            _ => file = Some(a),
        }
    }
    Options {
        file: file.unwrap_or_else(|| usage()),
        out,
        json,
        allow,
    }
}

/// Split `a,b` into C function names. `""` is the empty list.
fn names(list: &str) -> Vec<&str> {
    if list.is_empty() {
        return Vec::new();
    }
    let valid = |n: &str| {
        !n.is_empty()
            && !n.starts_with(|c: char| c.is_ascii_digit())
            && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    };
    let names: Vec<&str> = list.split(',').collect();
    if let Some(bad) = names.iter().find(|n| !valid(n)) {
        bad_usage(format!("--allow-extern: `{bad}` is not a C function name"));
    }
    names
}

/// `dovc externs`: one line for each C function, `name: file:line:col, ...` (every call).
fn externs(sources: &dovc::diag::Sources, ck: &dovc::check::Checked) {
    let mut calls: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    for (pos, name) in &ck.info.extern_calls {
        calls.entry(name).or_default().push(sources.place(*pos));
    }
    for (name, places) in calls {
        println!("{name}: {}", places.join(", "));
    }
}

/// `dovc fmt [--check] files...`: exit 0 if all files are (now) formatted,
/// 1 if `--check` found unformatted files or a file has a syntax error.
fn fmt(args: &[String]) -> ! {
    let check = args.iter().any(|a| a == "--check");
    let files: Vec<&String> = args.iter().filter(|a| *a != "--check").collect();
    if files.is_empty() {
        usage();
    }
    let mut bad = false;
    for file in files {
        let src = read(file);
        match dovc::fmt::format(&src) {
            Err(d) => {
                eprintln!("{}", d.render(file, &src));
                bad = true;
            }
            Ok(out) if out == src => {}
            Ok(_) if check => {
                eprintln!("dovc fmt: {file} is not formatted (run `dovc fmt {file}`)");
                bad = true;
            }
            Ok(out) => {
                if let Err(e) = std::fs::write(file, out) {
                    fail(format!("dovc: cannot write {file}: {e}"));
                }
                println!("formatted {file}");
            }
        }
    }
    exit(i32::from(bad))
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cmd = args.first().map(String::as_str).unwrap_or_else(|| usage());
    if cmd == "--version" || cmd == "-V" {
        println!("dovc {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    if cmd == "--help" || cmd == "-h" || cmd == "help" {
        println!("{USAGE}");
        return;
    }
    if cmd == "fmt" {
        fmt(&args[1..]);
    }
    if !matches!(cmd, "check" | "emit-c" | "build" | "run" | "externs") {
        usage();
    }
    let opts = options(cmd, &args[1..]);
    let src = read(opts.file);
    let (sources, r) = dovc::check_allowed(&src, opts.file, opts.allow.as_deref());
    // `check` generates the C too: only that finds a program with endless generic instances.
    let r = r.and_then(|ck| match cmd {
        "externs" => Ok((ck, String::new())),
        _ => generate(&ck).map(|c| (ck, c)),
    });
    if opts.json {
        match r {
            Ok(_) => println!("[]"),
            Err(d) => {
                println!("[{}]", sources.json(&d));
                exit(1);
            }
        }
        return;
    }
    let (ck, c) = r.unwrap_or_else(|d| fail(sources.render(&d)));
    match cmd {
        "check" => println!("ok: {}", opts.file),
        "externs" => externs(&sources, &ck),
        "emit-c" => print!("{c}"),
        "build" => {
            let out = opts.out.map(PathBuf::from).unwrap_or_else(|| {
                PathBuf::from(Path::new(opts.file).file_stem().unwrap_or_default())
            });
            dovc::build_c(&c, &out, &[]).unwrap_or_else(|e| fail(e));
        }
        "run" => {
            let dir = dovc::scratch_dir().unwrap_or_else(|e| fail(e));
            let out = dir.join("a.out");
            dovc::build_c(&c, &out, &[]).unwrap_or_else(|e| fail(e));
            let status = Command::new(&out)
                .status()
                .unwrap_or_else(|e| fail(format!("dovc: cannot run: {e}")));
            exit(status.code().unwrap_or(1));
        }
        _ => usage(),
    }
}
