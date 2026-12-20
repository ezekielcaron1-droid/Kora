fn main() {
    let mut acc: i64 = 0;
    let n = std::hint::black_box(1_000_000i64);
    for i in 0..n {
        let x = i - 500_000;
        acc += x / 3;
        acc += x % 3;
        acc += x / 7;
        acc += x % 7;
        acc += x / 1009;
        acc += x % 1009;
        acc += x / 16;
        acc += x % 16;
        acc += x / 2;
        acc += x % 2;
    }
    println!("{}", acc);
}
