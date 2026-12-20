fn sort_and_checksum(n: usize) -> i64 {
    let mut arr = vec![0i64; n];
    let mut s: i64 = 1234567;
    for i in 0..n {
        s = s.wrapping_mul(1664525).wrapping_add(1013904223) % 1000000007;
        if s < 0 {
            s = s.wrapping_neg();
        }
        arr[i] = s % 100000;
    }
    for i in 1..n {
        let key = arr[i];
        let mut j: i64 = (i as i64) - 1;
        while j >= 0 && arr[j as usize] > key {
            arr[(j + 1) as usize] = arr[j as usize];
            j -= 1;
        }
        arr[(j + 1) as usize] = key;
    }
    let mut sum: i64 = 0;
    for i in 0..n {
        sum = (sum + arr[i] * ((i as i64) + 1)) % 1000000007;
    }
    sum
}

fn main() {
    let res = sort_and_checksum(std::hint::black_box(12_000));
    println!("{}", res);
}
