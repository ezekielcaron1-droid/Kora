fn sum_to(n: i64) -> i64 {
    let mut s: i64 = 0;
    for i in 0..n {
        s = s.wrapping_add(i);
    }
    s
}

fn main() {
    let res = sum_to(std::hint::black_box(50_000_000));
    println!("{}", res);
}
