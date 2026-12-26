// Same work as collatz.dov. bench/run.py builds it with overflow checks on.
fn steps(start: i64) -> i64 {
    let mut n = start;
    let mut s: i64 = 0;
    while n != 1 {
        n = if n % 2 == 0 { n / 2 } else { 3 * n + 1 };
        s += 1;
    }
    s
}

fn main() {
    let mut best: i64 = 0;
    let mut arg: i64 = 0;
    let mut i: i64 = 1;
    while i < 500_000 {
        let s = steps(i);
        if s > best {
            best = s;
            arg = i;
        }
        i += 1;
    }
    println!("{arg} {best}");
}
