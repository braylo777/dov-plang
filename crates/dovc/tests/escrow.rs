//! `examples/escrow_split.dov` against the same rule in Rust: 10,000 seeded cases, and 6 wrong fees that must panic.

use std::path::Path;
use std::process::Command;

const CASES: usize = 10_000;
/// The generated C with its `main` renamed, and a driver that splits each `total fee` pair of a file.
const DRIVER: &str = "#include <stdio.h>\n#define main dov_example_main\n#include \"split.c\"\n#undef main\n\
    int main(int argc, char **argv) {\n    long long t, f;\n    FILE *in = argc == 2 ? fopen(argv[1], \"r\") : NULL;\n\
    if (!in) return 2;\n    while (fscanf(in, \"%lld %lld\", &t, &f) == 2)\n\
        printf(\"%lld\\n\", (long long)dov_fn_seller_cents(t, f));\n    return 0;\n}\n";

fn seller_cents(total: i64, fee: i64) -> Option<i64> {
    (0..total).contains(&fee).then(|| total - fee)
}

/// SplitMix64: a fixed seed gives the same cases on each computer.
fn next(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let z = (*state ^ (*state >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    let z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

#[test]
fn escrow_split_equals_rust_and_refuses_a_wrong_fee() {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/escrow_split.dov");
    let c = dovc::compile_file(
        &std::fs::read_to_string(&file).unwrap(),
        file.to_str().unwrap(),
    );
    let dir = dovc::scratch_dir().unwrap();
    std::fs::write(dir.join("dov_rt.h"), dovc::RUNTIME_H).unwrap();
    std::fs::write(dir.join("split.c"), c.unwrap()).unwrap();
    let (bin, pairs, include) = (
        dir.join("split"),
        dir.join("pairs"),
        format!("-I{}", dir.display()),
    );
    dovc::build_c(DRIVER, &bin, &[&include]).unwrap();
    let run = |cases: &[(i64, i64)]| {
        let text: String = cases.iter().map(|(t, f)| format!("{t} {f}\n")).collect();
        std::fs::write(&pairs, text).unwrap();
        Command::new(&bin).arg(&pairs).output().unwrap()
    };

    let mut seed = 0xe5c2_0777;
    let cases: Vec<(i64, i64)> = (0..CASES)
        .map(|_| {
            // Totals of 1 to 63 bits, so small and very large prices are both common.
            let bits = next(&mut seed) % 63 + 1;
            let total = (next(&mut seed) >> (64 - bits)).max(1);
            (total as i64, (next(&mut seed) % total) as i64)
        })
        .collect();
    let out = run(&cases);
    assert_eq!(out.status.code(), Some(0));
    let got: Vec<i64> = String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .map(|l| l.parse().unwrap())
        .collect();
    let want: Vec<i64> = cases
        .iter()
        .map(|&(t, f)| seller_cents(t, f).unwrap())
        .collect();
    assert_eq!(got.len(), CASES);
    assert_eq!(got, want);

    let wrong = [
        (1_385_000, 1_385_001),
        (1_385_000, 1_385_000),
        (1_385_000, -1),
        (0, 0),
        (-5, -9),
        (i64::MIN, i64::MAX),
    ];
    for case in wrong {
        assert_eq!(seller_cents(case.0, case.1), None);
        let out = run(&[case]);
        assert_eq!(
            (out.status.code(), out.stdout.len()),
            (Some(101), 0),
            "{case:?}"
        );
        assert!(String::from_utf8_lossy(&out.stderr).contains("the fee must be 0 or more"));
    }
}
