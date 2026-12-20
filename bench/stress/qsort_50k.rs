fn qsort_checksum(n: usize) -> i64 {
    let mut arr = vec![0i64; n];
    let mut s: i64 = 987654321;
    for i in 0..n {
        s = s.wrapping_mul(1664525).wrapping_add(1013904223) % 1000000007;
        if s < 0 {
            s = s.wrapping_neg();
        }
        arr[i] = s % 1000000;
    }
    let mut stack_lo = vec![0i64; n];
    let mut stack_hi = vec![0i64; n];
    let mut top: usize = 0;
    stack_lo[top] = 0;
    stack_hi[top] = (n as i64) - 1;
    top += 1;
    while top > 0 {
        top -= 1;
        let lo = stack_lo[top];
        let hi = stack_hi[top];
        if lo >= hi {
            continue;
        }
        let pivot = arr[((lo + hi) / 2) as usize];
        let mut i = lo;
        let mut j = hi;
        while i <= j {
            while arr[i as usize] < pivot {
                i += 1;
            }
            while arr[j as usize] > pivot {
                j -= 1;
            }
            if i <= j {
                arr.swap(i as usize, j as usize);
                i += 1;
                j -= 1;
            }
        }
        if lo < j {
            stack_lo[top] = lo;
            stack_hi[top] = j;
            top += 1;
        }
        if i < hi {
            stack_lo[top] = i;
            stack_hi[top] = hi;
            top += 1;
        }
    }
    let mut sum: i64 = 0;
    for i in 0..n {
        sum = (sum + arr[i] * (((i % 97) + 1) as i64)) % 1000000007;
    }
    sum
}

fn main() {
    println!("{}", qsort_checksum(std::hint::black_box(50_000)));
}
