fn matmul_checksum(n: usize) -> i64 {
    let mut a = vec![0i64; n * n];
    let mut b = vec![0i64; n * n];
    let mut c = vec![0i64; n * n];
    for i in 0..n {
        for j in 0..n {
            a[i * n + j] = ((i * 3 + j * 7 + 1) % 97) as i64;
            b[i * n + j] = ((i * 5 + j * 2 + 3) % 89) as i64;
        }
    }
    for i in 0..n {
        for j in 0..n {
            let mut acc = 0i64;
            for k in 0..n {
                acc += a[i * n + k] * b[k * n + j];
            }
            c[i * n + j] = acc;
        }
    }
    let mut sum = 0i64;
    for i in 0..(n * n) {
        sum = (sum + c[i] * (((i % 13) + 1) as i64)) % 1000000007;
    }
    sum
}

fn main() {
    println!("{}", matmul_checksum(std::hint::black_box(120)));
}
