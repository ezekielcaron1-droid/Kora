import ctypes
import ctypes.wintypes as wt
import os
import statistics
import subprocess
import tempfile
import time

# Compilateur : build local (cargo) d'abord, sinon binaire precompile dans bin/
# (lancer le script depuis la racine du depot : python bench/run_xxx.py)
KORA_EXE = next(
    (p for p in (r".\kora\target\release\kora.exe", r".\bin\kora.exe") if os.path.exists(p)),
    r".\kora\target\release\kora.exe",
)


class PMC(ctypes.Structure):
    _fields_ = [
        ("cb", wt.DWORD),
        ("pf", wt.DWORD),
        ("pws", ctypes.c_size_t),
        ("ws", ctypes.c_size_t),
        ("qpp", ctypes.c_size_t),
        ("qp", ctypes.c_size_t),
        ("qnp", ctypes.c_size_t),
        ("qn", ctypes.c_size_t),
        ("pu", ctypes.c_size_t),
        ("ppu", ctypes.c_size_t),
    ]


def measure(cmd, runs=5):
    ts, rams, out = [], [], ""
    for _ in range(runs):
        t0 = time.perf_counter()
        p = subprocess.Popen(cmd, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
        o, e = p.communicate(timeout=120)
        t1 = time.perf_counter()
        if p.returncode != 0:
            raise RuntimeError(f"cmd failed rc={p.returncode}: {e.decode(errors='replace')}")
        pmc = PMC()
        pmc.cb = ctypes.sizeof(pmc)
        ctypes.windll.psapi.GetProcessMemoryInfo(int(p._handle), ctypes.byref(pmc), pmc.cb)
        ts.append((t1 - t0) * 1000.0)
        rams.append(pmc.pws / (1024 * 1024))
        out = o.decode("utf-8", errors="replace").replace("\r\n", "\n").strip()
    return statistics.median(ts), max(rams), out


BENCHES = [
    # 1. CLBG: spectral-norm (N = 1000)
    (
        "CLBG spectral-norm (N=1000)",
        """fn eval_a(i: i64, j: i64) -> f64
    let ij = i + j
    return 1.0 / ((ij * (ij + 1) / 2 + i + 1) as f64)

fn eval_av(n: i64, u: vec[f64], mut out: vec[f64])
    let mut i = 0
    while i < n
        let mut s = 0.0
        let mut j = 0
        while j < n
            s += eval_a(i, j) * u[j]
            j += 1
        out[i] = s
        i += 1

fn eval_atv(n: i64, u: vec[f64], mut out: vec[f64])
    let mut i = 0
    while i < n
        let mut s = 0.0
        let mut j = 0
        while j < n
            s += eval_a(j, i) * u[j]
            j += 1
        out[i] = s
        i += 1

fn eval_atav(n: i64, u: vec[f64], mut tmp: vec[f64], mut out: vec[f64])
    eval_av(n, u, tmp)
    eval_atv(n, tmp, out)

fn main() !io
    let n = 1000
    let mut u = vec[f64](n, 1.0)
    let mut v = vec[f64](n, 0.0)
    let mut tmp = vec[f64](n, 0.0)
    let mut k = 0
    while k < 10
        eval_atav(n, u, tmp, v)
        eval_atav(n, v, tmp, u)
        k += 1
    let mut vBv = 0.0
    let mut vv = 0.0
    let mut i = 0
    while i < n
        vBv += u[i] * v[i]
        vv += v[i] * v[i]
        i += 1
    print(sqrt(vBv / vv))
""",
        """fn eval_a(i: i64, j: i64) -> f64 {
    let ij = i + j;
    1.0 / ((ij * (ij + 1) / 2 + i + 1) as f64)
}
fn eval_av(n: usize, u: &[f64], out: &mut [f64]) {
    for i in 0..n {
        let mut s = 0.0;
        for j in 0..n {
            s += eval_a(i as i64, j as i64) * u[j];
        }
        out[i] = s;
    }
}
fn eval_atv(n: usize, u: &[f64], out: &mut [f64]) {
    for i in 0..n {
        let mut s = 0.0;
        for j in 0..n {
            s += eval_a(j as i64, i as i64) * u[j];
        }
        out[i] = s;
    }
}
fn eval_atav(n: usize, u: &[f64], tmp: &mut [f64], out: &mut [f64]) {
    eval_av(n, u, tmp);
    eval_atv(n, tmp, out);
}
fn main() {
    let n = 1000usize;
    let mut u = vec![1.0_f64; n];
    let mut v = vec![0.0_f64; n];
    let mut tmp = vec![0.0_f64; n];
    for _ in 0..10 {
        eval_atav(n, &u, &mut tmp, &mut v);
        eval_atav(n, &v, &mut tmp, &mut u);
    }
    let mut vbv = 0.0;
    let mut vv = 0.0;
    for i in 0..n {
        vbv += u[i] * v[i];
        vv += v[i] * v[i];
    }
    println!("{:.6}", (vbv / vv).sqrt());
}
""",
        """import math
def eval_a(i, j):
    ij = i + j
    return 1.0 / (ij * (ij + 1) // 2 + i + 1)
def eval_av(n, u, out):
    for i in range(n):
        s = 0.0
        for j in range(n):
            s += eval_a(i, j) * u[j]
        out[i] = s
def eval_atv(n, u, out):
    for i in range(n):
        s = 0.0
        for j in range(n):
            s += eval_a(j, i) * u[j]
        out[i] = s
def eval_atav(n, u, tmp, out):
    eval_av(n, u, tmp)
    eval_atv(n, tmp, out)
n = 1000
u = [1.0] * n
v = [0.0] * n
tmp = [0.0] * n
for _ in range(10):
    eval_atav(n, u, tmp, v)
    eval_atav(n, v, tmp, u)
vbv = sum(u[i] * v[i] for i in range(n))
vv = sum(v[i] * v[i] for i in range(n))
print(f"{math.sqrt(vbv / vv):.6f}")
""",
        1,
    ),
    # 2. CLBG: mandelbrot (N = 1200, maxIter = 50)
    (
        "CLBG mandelbrot (1200x1200)",
        """fn main() !io
    let n = 1200
    let inv = 2.0 / (n as f64)
    let mut inside = 0
    let mut y = 0
    while y < n
        let ci = inv * (y as f64) - 1.0
        let mut x = 0
        while x < n
            let cr = inv * (x as f64) - 1.5
            let mut zr = 0.0
            let mut zi = 0.0
            let mut iter = 0
            let mut escaped = 0
            while iter < 50 and escaped == 0
                let tr = zr * zr - zi * zi + cr
                let ti = 2.0 * zr * zi + ci
                zr = tr
                zi = ti
                if zr * zr + zi * zi > 4.0
                    escaped = 1
                iter += 1
            if escaped == 0
                inside += 1
            x += 1
        y += 1
    print(inside)
""",
        """fn main() {
    let n = 1200usize;
    let inv = 2.0 / (n as f64);
    let mut inside = 0_i64;
    for y in 0..n {
        let ci = inv * (y as f64) - 1.0;
        for x in 0..n {
            let cr = inv * (x as f64) - 1.5;
            let mut zr = 0.0_f64;
            let mut zi = 0.0_f64;
            let mut escaped = false;
            for _ in 0..50 {
                let tr = zr * zr - zi * zi + cr;
                let ti = 2.0 * zr * zi + ci;
                zr = tr;
                zi = ti;
                if zr * zr + zi * zi > 4.0 {
                    escaped = true;
                    break;
                }
            }
            if !escaped {
                inside += 1;
            }
        }
    }
    println!("{}", inside);
}
""",
        """n = 1200
inv = 2.0 / n
inside = 0
for y in range(n):
    ci = inv * y - 1.0
    for x in range(n):
        cr = inv * x - 1.5
        zr = 0.0
        zi = 0.0
        escaped = False
        for _ in range(50):
            tr = zr * zr - zi * zi + cr
            ti = 2.0 * zr * zi + ci
            zr = tr
            zi = ti
            if zr * zr + zi * zi > 4.0:
                escaped = True
                break
        if not escaped:
            inside += 1
print(inside)
""",
        1,
    ),
    # 3. CLBG: fannkuch-redux (N = 9, official expected: checksum=8629, maxFlips=30)
    (
        "CLBG fannkuch-redux (N=9)",
        """fn main() !io
    let n = 9
    let mut perm1 = vec[i64](n, 0)
    let mut perm = vec[i64](n, 0)
    let mut count = vec[i64](n, 0)
    let mut i = 0
    while i < n
        perm1[i] = i
        i += 1
    let mut max_flips = 0
    let mut checksum = 0
    let mut perm_count = 0
    let mut r = n
    let mut done = 0
    while done == 0
        while r != 1
            count[r - 1] = r
            r -= 1
        i = 0
        while i < n
            perm[i] = perm1[i]
            i += 1
        let mut flips = 0
        let mut k = perm[0]
        while k != 0
            let k2 = (k + 1) / 2
            let mut j = 0
            while j < k2
                let tmp = perm[j]
                perm[j] = perm[k - j]
                perm[k - j] = tmp
                j += 1
            flips += 1
            k = perm[0]
        if flips > max_flips
            max_flips = flips
        if perm_count % 2 == 0
            checksum += flips
        else
            checksum -= flips
        let mut next_ok = 0
        while next_ok == 0 and done == 0
            if r == n
                done = 1
            else
                let perm0 = perm1[0]
                let mut m = 0
                while m < r
                    let m1 = m + 1
                    perm1[m] = perm1[m1]
                    m = m1
                perm1[r] = perm0
                count[r] = count[r] - 1
                if count[r] > 0
                    next_ok = 1
                else
                    r += 1
        if done == 0
            perm_count += 1
    print(checksum)
    print(max_flips)
""",
        """fn main() {
    let n = 9usize;
    let mut perm1: Vec<usize> = (0..n).collect();
    let mut perm = vec![0usize; n];
    let mut count = vec![0usize; n];
    let mut max_flips = 0_i64;
    let mut checksum = 0_i64;
    let mut perm_count = 0_i64;
    let mut r = n;
    loop {
        while r != 1 {
            count[r - 1] = r;
            r -= 1;
        }
        perm.copy_from_slice(&perm1);
        let mut flips = 0_i64;
        let mut k = perm[0];
        while k != 0 {
            let k2 = (k + 1) >> 1;
            for j in 0..k2 {
                perm.swap(j, k - j);
            }
            flips += 1;
            k = perm[0];
        }
        if flips > max_flips {
            max_flips = flips;
        }
        if perm_count % 2 == 0 {
            checksum += flips;
        } else {
            checksum -= flips;
        }
        loop {
            if r == n {
                println!("{}", checksum);
                println!("{}", max_flips);
                return;
            }
            let perm0 = perm1[0];
            for m in 0..r {
                perm1[m] = perm1[m + 1];
            }
            perm1[r] = perm0;
            count[r] -= 1;
            if count[r] > 0 {
                break;
            }
            r += 1;
        }
        perm_count += 1;
    }
}
""",
        """n = 9
perm1 = list(range(n))
count = [0] * n
max_flips = 0
checksum = 0
perm_count = 0
r = n
while True:
    while r != 1:
        count[r - 1] = r
        r -= 1
    perm = perm1[:]
    flips = 0
    k = perm[0]
    while k != 0:
        perm[:k + 1] = perm[:k + 1][::-1]
        flips += 1
        k = perm[0]
    if flips > max_flips:
        max_flips = flips
    checksum += flips if perm_count % 2 == 0 else -flips
    while True:
        if r == n:
            print(checksum)
            print(max_flips)
            raise SystemExit(0)
        perm0 = perm1[0]
        for m in range(r):
            perm1[m] = perm1[m + 1]
        perm1[r] = perm0
        count[r] -= 1
        if count[r] > 0:
            break
        r += 1
    perm_count += 1
""",
        2,
    ),
    # 4. NIST SciMark 2.0: SOR (100x100, 500 iterations, omega = 1.25)
    (
        "SciMark 2.0 SOR (100x100 x500)",
        """fn main() !io
    let n = 100
    let mut g = vec[f64](n * n, 0.0)
    let mut i = 0
    while i < n
        let mut j = 0
        while j < n
            g[i * n + j] = ((i * 31 + j * 17) % 100) as f64 / 100.0
            j += 1
        i += 1
    let omega_over_4 = 1.25 * 0.25
    let one_minus_omega = 1.0 - 1.25
    let mut it = 0
    while it < 500
        i = 1
        while i < n - 1
            let row = i * n
            let mut j = 1
            while j < n - 1
                let idx = row + j
                g[idx] = omega_over_4 * (g[idx - n] + g[idx + n] + g[idx - 1] + g[idx + 1]) + one_minus_omega * g[idx]
                j += 1
            i += 1
        it += 1
    let mut s = 0.0
    i = 0
    while i < n * n
        s += g[i]
        i += 1
    print(s)
""",
        """fn main() {
    let n = 100usize;
    let mut g = vec![0.0_f64; n * n];
    for i in 0..n {
        for j in 0..n {
            g[i * n + j] = ((i * 31 + j * 17) % 100) as f64 / 100.0;
        }
    }
    let omega_over_4 = 1.25 * 0.25;
    let one_minus_omega = 1.0 - 1.25;
    for _ in 0..500 {
        for i in 1..n - 1 {
            let row = i * n;
            for j in 1..n - 1 {
                let idx = row + j;
                g[idx] = omega_over_4 * (g[idx - n] + g[idx + n] + g[idx - 1] + g[idx + 1]) + one_minus_omega * g[idx];
            }
        }
    }
    let s: f64 = g.iter().sum();
    println!("{:.6}", s);
}
""",
        """n = 100
g = [((i * 31 + j * 17) % 100) / 100.0 for i in range(n) for j in range(n)]
omega_over_4 = 1.25 * 0.25
one_minus_omega = 1.0 - 1.25
for _ in range(500):
    for i in range(1, n - 1):
        row = i * n
        for j in range(1, n - 1):
            idx = row + j
            g[idx] = omega_over_4 * (g[idx - n] + g[idx + n] + g[idx - 1] + g[idx + 1]) + one_minus_omega * g[idx]
print(f"{sum(g):.6f}")
""",
        2,
    ),
    # 5. NIST SciMark 2.0: Monte Carlo Pi (2,000,000 samples)
    (
        "SciMark 2.0 MonteCarlo (2M)",
        """fn main() !io
    let n = 2000000
    let mut seed = 113
    let mut inside = 0
    let mut i = 0
    while i < n
        seed = (seed * 1103515245 + 12345) % 2147483647
        let x = (seed as f64) / 2147483647.0
        seed = (seed * 1103515245 + 12345) % 2147483647
        let y = (seed as f64) / 2147483647.0
        if x * x + y * y <= 1.0
            inside += 1
        i += 1
    print(4.0 * (inside as f64) / (n as f64))
""",
        """fn main() {
    let n = 2_000_000_i64;
    let mut seed = 113_i64;
    let mut inside = 0_i64;
    for _ in 0..n {
        seed = (seed.wrapping_mul(1103515245) + 12345) % 2147483647;
        let x = (seed as f64) / 2147483647.0;
        seed = (seed.wrapping_mul(1103515245) + 12345) % 2147483647;
        let y = (seed as f64) / 2147483647.0;
        if x * x + y * y <= 1.0 {
            inside += 1;
        }
    }
    println!("{:.6}", 4.0 * (inside as f64) / (n as f64));
}
""",
        """n = 2000000
seed = 113
inside = 0
for _ in range(n):
    seed = (seed * 1103515245 + 12345) % 2147483647
    x = seed / 2147483647.0
    seed = (seed * 1103515245 + 12345) % 2147483647
    y = seed / 2147483647.0
    if x * x + y * y <= 1.0:
        inside += 1
print(f"{4.0 * inside / n:.6f}")
""",
        2,
    ),
]


def main():
    print("=== REAL ACADEMIC BENCHMARKS: Kora vs Rust -O3 vs Python 3.11 ===")
    print(f"{'Benchmark':<32} | {'Kora':>9} | {'Rust -O3':>9} | {'Py 3.11':>10} | {'K/R':>5} | {'vs Py':>7} | {'RAM K/R':>11} | {'Size K/R':>13} | Status")
    print("-" * 128)
    with tempfile.TemporaryDirectory() as d:
        for name, ksrc, rsrc, psrc, py_runs in BENCHES:
            kf = os.path.join(d, "b.kora")
            ke = os.path.join(d, "bk.exe")
            rf = os.path.join(d, "b.rs")
            re_ = os.path.join(d, "br.exe")
            pf = os.path.join(d, "b.py")
            open(kf, "w", encoding="utf-8").write(ksrc)
            open(rf, "w", encoding="utf-8").write(rsrc)
            open(pf, "w", encoding="utf-8").write(psrc)

            ck = subprocess.run([KORA_EXE, "build", kf, "-o", ke], capture_output=True, text=True)
            if ck.returncode != 0:
                print(f"{name:<32} | COMPILE FAIL: {ck.stderr.strip()}")
                continue
            cr = subprocess.run(["rustc", "-C", "opt-level=3", rf, "-o", re_], capture_output=True, text=True)
            if cr.returncode != 0:
                print(f"{name:<32} | RUST FAIL: {cr.stderr.strip()}")
                continue

            km, kr, ko = measure([ke], runs=5)
            rm, rr, ro = measure([re_], runs=5)
            pm, pr, po = measure(["python", pf], runs=py_runs)

            status = "MATCH" if (ko == ro == po) else f"DIFF(k={ko},r={ro},p={po})"
            ks, rs = os.path.getsize(ke), os.path.getsize(re_)
            print(
                f"{name:<32} | {km:6.2f} ms | {rm:6.2f} ms | {pm:7.1f} ms | {km/rm:4.2f}x | {pm/km:5.1f}x  | {kr:4.2f}/{rr:4.2f}MB | {ks/1024:4.1f}/{rs/1024:5.1f}KB | {status}"
            )


if __name__ == "__main__":
    main()
