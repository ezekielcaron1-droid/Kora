fn mix4(a: i64, b: i64, c: i64, d: i64) -> i64 {
    let t1 = a * 3 + b * 5;
    let t2 = c * 7 - d * 11;
    (t1 + t2) % 1000000007
}

fn deep(a: i64, b: i64, c: i64, d: i64) -> i64 {
    if a <= 0 {
        return mix4(b, c, d, 1);
    }
    let r1 = mix4(a, b, c, d);
    deep(a - 1, (b + r1) % 1009, (c + d) % 1009, (d + a) % 1009)
}

fn main() {
    println!("{}", deep(std::hint::black_box(50_000), 3, 5, 7));
}
