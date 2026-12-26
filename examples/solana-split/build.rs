//! .dov -> C (dovc) -> Solana object files (the clang of cargo-build-sbf, which sets CC) -> linked into the program.
use std::{env, path::PathBuf, process::Command};

fn run(c: &mut Command) -> Vec<u8> {
    let out = c
        .output()
        .unwrap_or_else(|e| panic!("cannot run {c:?}: {e}"));
    assert!(
        out.status.success(),
        "{c:?}\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    out.stdout
}

fn main() {
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("solana") {
        return; // a host build (cargo check) links nothing
    }
    let dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("cargo sets it"));
    let root = dir.join("../..");
    let out = PathBuf::from(env::var("OUT_DIR").expect("cargo sets it"));
    let cc = env::var("CC")
        .expect("CC = the clang of the Solana platform tools (cargo build-sbf sets it)");
    let dovc = env::var("DOVC").map_or(root.join("target/release/dovc"), PathBuf::from);
    let dov = root.join("examples/escrow_split.dov");
    std::fs::write(
        out.join("escrow_split.c"),
        run(Command::new(dovc).arg("emit-c").arg(&dov)),
    )
    .expect("write C");
    for (name, src) in [
        ("dov_rt_sbf", root.join("runtime/dov_rt_sbf.c")),
        ("glue", dir.join("src/glue.c")),
    ] {
        let obj = out.join(name).with_extension("o");
        run(Command::new(&cc)
            .args([
                "--target=sbf",
                "-std=c11",
                "-O2",
                "-Wall",
                "-Wextra",
                "-Werror",
                "-fPIC",
                "-ffreestanding",
            ])
            .arg("-I")
            .arg(root.join("runtime"))
            .arg("-I")
            .arg(&out)
            .arg("-c")
            .arg(&src)
            .arg("-o")
            .arg(&obj));
        println!("cargo:rustc-link-arg-cdylib={}", obj.display());
        println!("cargo:rerun-if-changed={}", src.display());
    }
    println!("cargo:rerun-if-changed={}", dov.display());
    println!(
        "cargo:rerun-if-changed={}",
        root.join("runtime/dov_rt.h").display()
    );
    println!("cargo:rerun-if-env-changed=DOVC");
}
