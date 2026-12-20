fn mix_hash(h: i64, v: i64) -> i64 {
    let mut x = (h.wrapping_mul(1315423911).wrapping_add(v.wrapping_mul(2654435761))) % 1000000007;
    if x < 0 {
        x = x.wrapping_neg();
    }
    x
}

fn lcg_next(s: i64) -> i64 {
    let mut x = (s.wrapping_mul(1103515245).wrapping_add(12345)) % 2147483647;
    if x < 0 {
        x = x.wrapping_neg();
    }
    x
}

fn clamp(v: i64, lo: i64, hi: i64) -> i64 {
    if v < lo { return lo; }
    if v > hi { return hi; }
    v
}

fn min2(a: i64, b: i64) -> i64 { if a < b { a } else { b } }
fn max2(a: i64, b: i64) -> i64 { if a > b { a } else { b } }
fn abs_diff(a: i64, b: i64) -> i64 { if a > b { a - b } else { b - a } }

fn run_heapsort_checksum(n: usize, seed: i64) -> i64 {
    let mut arr = vec![0i64; n];
    let mut s = seed;
    for i in 0..n {
        s = lcg_next(s);
        arr[i] = s % 1000000;
    }

    let mut start: i64 = (n as i64) / 2 - 1;
    while start >= 0 {
        let mut root = start as usize;
        while root * 2 + 1 < n {
            let left = root * 2 + 1;
            let mut best = root;
            if arr[left] > arr[best] { best = left; }
            let right = left + 1;
            if right < n && arr[right] > arr[best] { best = right; }
            if best == root { break; }
            arr.swap(root, best);
            root = best;
        }
        start -= 1;
    }

    let mut end = n - 1;
    while end > 0 {
        arr.swap(0, end);
        let mut root = 0usize;
        while root * 2 + 1 < end {
            let left = root * 2 + 1;
            let mut best = root;
            if arr[left] > arr[best] { best = left; }
            let right = left + 1;
            if right < end && arr[right] > arr[best] { best = right; }
            if best == root { break; }
            arr.swap(root, best);
            root = best;
        }
        end -= 1;
    }

    let mut h: i64 = 17;
    for i in 0..n {
        h = (h + arr[i] * (((i % 31) + 1) as i64)) % 1000000007;
    }
    h
}

fn run_dp_grid(n: usize, seed: i64) -> i64 {
    let sz = n * n;
    let mut cost = vec![0i64; sz];
    let mut dp = vec![0i64; sz];
    let mut s = seed;
    for i in 0..sz {
        s = lcg_next(s);
        cost[i] = (s % 50) + 1;
    }
    dp[0] = cost[0];
    for j in 1..n { dp[j] = dp[j - 1] + cost[j]; }
    for i in 1..n { dp[i * n] = dp[(i - 1) * n] + cost[i * n]; }
    for i in 1..n {
        for j in 1..n {
            let up = dp[(i - 1) * n + j];
            let left = dp[i * n + (j - 1)];
            let diag = dp[(i - 1) * n + (j - 1)];
            dp[i * n + j] = cost[i * n + j] + min2(up, min2(left, diag));
        }
    }
    dp[sz - 1]
}

fn run_dijkstra_dense(v: usize, seed: i64) -> i64 {
    let sz = v * v;
    let mut adj = vec![0i64; sz];
    let mut s = seed;
    for i in 0..v {
        for j in 0..v {
            if i == j {
                adj[i * v + j] = 0;
            } else {
                s = lcg_next(s);
                adj[i * v + j] = (s % 200) + 1;
            }
        }
    }
    let inf = 1_000_000_000i64;
    let mut dist = vec![inf; v];
    let mut vis = vec![0i64; v];
    dist[0] = 0;
    for _step in 0..v {
        let mut u: i64 = -1;
        let mut best_d = inf;
        for i in 0..v {
            if vis[i] == 0 && dist[i] < best_d {
                best_d = dist[i];
                u = i as i64;
            }
        }
        if u == -1 { break; }
        let uu = u as usize;
        vis[uu] = 1;
        for nb in 0..v {
            if vis[nb] == 0 {
                let cand = dist[uu] + adj[uu * v + nb];
                if cand < dist[nb] {
                    dist[nb] = cand;
                }
            }
        }
    }
    let mut sum: i64 = 0;
    for i in 0..v {
        sum = (sum + dist[i] * ((i + 1) as i64)) % 1000000007;
    }
    sum
}

fn run_stats_pipeline(n: usize, buckets: usize, seed: i64) -> i64 {
    let mut data = vec![0i64; n];
    let mut pref = vec![0i64; n];
    let mut hist = vec![0i64; buckets];
    let mut s = seed;
    for i in 0..n {
        s = lcg_next(s);
        let val = s % 10000;
        data[i] = val;
        pref[i] = if i == 0 { val } else { pref[i - 1] + val };
        let b = clamp(val / 100, 0, (buckets as i64) - 1) as usize;
        hist[b] += 1;
    }
    let win = 32usize;
    let mut best_win = 0i64;
    for i in win..n {
        best_win = max2(best_win, pref[i] - pref[i - win]);
    }
    let mut var_acc = 0i64;
    let mean = pref[n - 1] / (n as i64);
    for i in 0..n {
        let d = abs_diff(data[i], mean);
        var_acc = (var_acc + d * d) % 1000000007;
    }
    let mut hist_sum = 0i64;
    for b in 0..buckets {
        hist_sum = (hist_sum + hist[b] * ((b + 1) as i64)) % 1000000007;
    }
    (best_win + var_acc + hist_sum) % 1000000007
}

fn run_state_machine(steps: i64, a: i64, b: i64, c: i64) -> i64 {
    if steps <= 0 {
        return (a + b * 3 + c * 7) % 1000000007;
    }
    let next_a = (a * 31 + b + 17) % 1000003;
    let next_b = (b * 17 + c + 29) % 1000003;
    let next_c = (c * 13 + next_a + steps) % 1000003;
    run_state_machine(steps - 1, next_a, next_b, next_c)
}

fn run_ack(m: i64, n: i64) -> i64 {
    if m == 0 { return n + 1; }
    if n == 0 { return run_ack(m - 1, 1); }
    run_ack(m - 1, run_ack(m, n - 1))
}

fn main() {
    let r1 = run_heapsort_checksum(std::hint::black_box(40_000), 42);
    let r2 = run_dp_grid(std::hint::black_box(250), 1337);
    let r3 = run_dijkstra_dense(std::hint::black_box(220), 777);
    let r4 = run_stats_pipeline(std::hint::black_box(80_000), 100, 999);
    let r5 = run_state_machine(std::hint::black_box(100_000), 11, 22, 33);
    let r6 = run_ack(std::hint::black_box(3), 8);
    let mut final_h = 0i64;
    final_h = mix_hash(final_h, r1);
    final_h = mix_hash(final_h, r2);
    final_h = mix_hash(final_h, r3);
    final_h = mix_hash(final_h, r4);
    final_h = mix_hash(final_h, r5);
    final_h = mix_hash(final_h, r6);
    println!("{}", r1);
    println!("{}", r2);
    println!("{}", r3);
    println!("{}", r4);
    println!("{}", r5);
    println!("{}", r6);
    println!("{}", final_h);
}
