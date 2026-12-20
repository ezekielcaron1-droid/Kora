fn collatz_len(start: i64) -> i64 {
    let mut n = start;
    let mut steps = 0i64;
    while n > 1 {
        if n % 2 == 0 {
            n /= 2;
        } else {
            n = 3 * n + 1;
        }
        steps += 1;
    }
    steps
}

fn main() {
    let mut total = 0i64;
    for i in 1..=std::hint::black_box(200_000) {
        total += collatz_len(i);
    }
    println!("{}", total);
}
