fn stress_big(n: i64) -> i64 {
    let mut v = vec![0i64; n as usize];
    for i in 0..n {
        v[i as usize] = (i * 17 + 31) % 1000003;
    }
    let mut sum: i64 = 0;
    let mut idx = n - 1;
    while idx >= 0 {
        sum = (sum + v[idx as usize]) % 1000000007;
        idx -= 7;
    }
    sum
}

fn main() {
    println!("{}", stress_big(std::hint::black_box(5_000_000)));
}
