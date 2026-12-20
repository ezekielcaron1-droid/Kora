fn next_rand(s: i64) -> i64 {
    let mut x = s.wrapping_mul(1103515245).wrapping_add(12345);
    if x < 0 {
        x = x.wrapping_neg();
    }
    x % 2147483647
}

fn main() {
    let mut state: i64 = 42;
    let mut acc: i64 = 0;
    let n = std::hint::black_box(5_000_000i64);
    for _i in 0..n {
        state = next_rand(state);
        acc = (acc + (state % 1009)) % 1000000007;
    }
    println!("{}", acc);
}
