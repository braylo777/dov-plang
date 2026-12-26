// Same work as slices.dov. bench/run.py builds it with overflow checks on; xs[i] is bounds-checked.
// Memory differs: Vec frees the old buffer when it grows and frees the last one at the end.
// .dov never frees memory, so every outgrown buffer stays allocated.
fn main() {
    let mut xs: Vec<i64> = Vec::new();
    let mut i: i64 = 0;
    while i < 2_000_000 {
        xs.push(i % 1000);
        i += 1;
    }
    let mut sum: i64 = 0;
    let mut j: usize = 0;
    while j < xs.len() {
        sum += xs[j];
        j += 1;
    }
    println!("{} {}", xs.len(), sum);
}
