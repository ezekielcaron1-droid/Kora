fn run_bsearch(n: i64, queries: i64) -> i64 {
    let mut arr = vec![0i64; n as usize];
    for i in 0..n {
        arr[i as usize] = i * 3 + 7;
    }
    let mut found: i64 = 0;
    let mut q: i64 = 1;
    let max_v = n * 3 + 7;
    for _k in 0..queries {
        let target = q % max_v;
        let mut lo: i64 = 0;
        let mut hi: i64 = n - 1;
        while lo <= hi {
            let mid = (lo + hi) / 2;
            let val = arr[mid as usize];
            if val == target {
                found += 1;
                break;
            } else if val < target {
                lo = mid + 1;
            } else {
                hi = mid - 1;
            }
        }
        q = (q + 971) % 2147483647;
    }
    found
}

fn main() {
    let res = run_bsearch(std::hint::black_box(500_000), std::hint::black_box(500_000));
    println!("{}", res);
}
