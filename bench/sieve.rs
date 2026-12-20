fn count_primes(limit: usize) -> i64 {
    let mut is_prime = vec![1i64; limit];
    is_prime[0] = 0;
    is_prime[1] = 0;
    let mut p = 2usize;
    while p * p < limit {
        if is_prime[p] == 1 {
            let mut m = p * p;
            while m < limit {
                is_prime[m] = 0;
                m += p;
            }
        }
        p += 1;
    }
    let mut count = 0i64;
    for i in 2..limit {
        if is_prime[i] == 1 {
            count += 1;
        }
    }
    count
}

fn main() {
    let res = count_primes(std::hint::black_box(1_000_000));
    println!("{}", res);
}
