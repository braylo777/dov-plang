//! A loop that never ends must stay in the binary.
//!
//! C11 6.8.5p6 lets the C compiler assume that a loop ends when its condition is not a constant
//! and its body has no side effects. `cc` then deletes the loop and the program goes on with a
//! wrong result. `dovc` emits `while (true)` with a `break`, which that rule does not cover.
//!
//! The test builds 3 programs at -O1 and -O2 and runs all 6 at the same time. Each one must
//! still run after 3 seconds, and its output must be exactly "before". Then the test stops it.
//!
//! stdout goes to a pipe, so C keeps "before" in a buffer and a stopped program would lose it.
//! Each binary therefore links one more C file that turns the buffer off. The C code under test
//! does not change.

use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const RUN_FOR: Duration = Duration::from_secs(3);

const UNBUFFERED: &str = "#include <stdio.h>
__attribute__((constructor)) static void unbuffered(void) { setvbuf(stdout, NULL, _IONBF, 0); }
";

const LOOPS: [(&str, &str); 3] = [
    (
        "loop1",
        r#"fn spin(x: i64) -> i64 {
    var i = x;
    while i != 0 {
        i = i % 7 + 1;
    }
    return i;
}

fn main() {
    print("before");
    let r = spin(3);
    print("after ", r);
}
"#,
    ),
    (
        "loop2",
        r#"fn main() {
    var go = true;
    print("before");
    while go {
    }
    print("after");
}
"#,
    ),
    (
        "loop3",
        r#"fn wait(flag: bool) {
    while flag {
    }
}

fn main() {
    print("before");
    wait(true);
    print("after");
}
"#,
    ),
];

/// Build and run one program. `Err` says what went wrong.
fn check(name: &str, src: &str, opt: &str) -> Result<(), String> {
    let c = dovc::compile_file(src, name)?;
    let dir = dovc::scratch_dir()?;
    let unbuffered = dir.join("unbuffered.c");
    std::fs::write(&unbuffered, UNBUFFERED).map_err(|e| e.to_string())?;
    let exe = dir.join("prog");
    dovc::build_c(&c, &exe, &[opt, unbuffered.to_str().unwrap()])?;

    let mut child = Command::new(&exe)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    let start = Instant::now();
    let mut ended = None;
    while ended.is_none() && start.elapsed() < RUN_FOR {
        std::thread::sleep(Duration::from_millis(50));
        ended = child.try_wait().map_err(|e| e.to_string())?;
    }
    if ended.is_none() {
        let _ = child.kill();
    }
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    if let Some(status) = ended {
        return Err(format!("the loop ended ({status}), stdout {stdout:?}"));
    }
    if stdout != "before\n" {
        return Err(format!("still running, but stdout is {stdout:?}"));
    }
    Ok(())
}

#[test]
fn endless_loops_are_kept() {
    let failed: Vec<String> = std::thread::scope(|s| {
        let runs: Vec<_> = LOOPS
            .iter()
            .flat_map(|&(name, src)| ["-O1", "-O2"].map(|opt| (name, src, opt)))
            .map(|(name, src, opt)| {
                s.spawn(move || {
                    let r = check(name, src, opt);
                    eprintln!("{name} {opt}: {}", if r.is_ok() { "alive" } else { "FAIL" });
                    r.err().map(|e| format!("{name} {opt}: {e}"))
                })
            })
            .collect();
        assert_eq!(runs.len(), 6);
        runs.into_iter().filter_map(|h| h.join().unwrap()).collect()
    });
    assert!(
        failed.is_empty(),
        "{} of 6 failed:\n{}",
        failed.len(),
        failed.join("\n")
    );
}
