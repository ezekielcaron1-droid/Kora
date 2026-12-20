"""Extended benchmark suite: Kora vs Rust -O3 vs Python 3.11.

Covers workloads not present in run_academic_bench.py:
  1. CLBG nbody            (f64, sqrt, 5-body physics)
  2. SciMark-like FFT      (f64, sin/cos, arrays, iterative radix-2)
  3. SciMark-like LU       (f64, dense matrix, partial pivoting)
  4. Sparse mat-vec        (f64, indirection, 200k nonzeros)
  5. Dense matmul f64      (i-k-j, 256x256)
  6. Quicksort 200k i64    (Kora custom vs Rust/Python standard sort)
  7. Sieve of Eratosthenes 5M (integer, memory + branches)
  8. N-Queens 12           (recursive backtracking, 5-arg calls)

Outputs are compared exactly for integer benchmarks and with a relative
tolerance for floating-point benchmarks (transcendental implementations differ).
"""
import ctypes
import ctypes.wintypes as wt
import math
import os
import statistics
import subprocess
import tempfile
import time
from decimal import Decimal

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
        o, e = p.communicate(timeout=180)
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


def plain(x):
    """Shortest round-trip decimal literal without exponent (Kora lexer has no `e` notation)."""
    s = repr(float(x))
    if "e" in s or "E" in s:
        s = format(Decimal(s), "f")
    if "." not in s:
        s += ".0"
    return s


# ---------------------------------------------------------------------------
# 1. CLBG nbody
# ---------------------------------------------------------------------------
SOLAR_MASS = 4.0 * math.pi * math.pi
DAYS_PER_YEAR = 365.24
BODIES = [
    (0.0, 0.0, 0.0, 0.0, 0.0, 0.0, SOLAR_MASS),
    (
        4.84143144246472090e00,
        -1.16032004402742839e00,
        -1.03622044471123109e-01,
        1.66007664274403694e-03 * DAYS_PER_YEAR,
        7.69901118419740425e-03 * DAYS_PER_YEAR,
        -6.90460016972063023e-05 * DAYS_PER_YEAR,
        9.54791938424326609e-04 * SOLAR_MASS,
    ),
    (
        8.34336671824457987e00,
        4.12479856412430479e00,
        -4.03523417114321381e-01,
        -2.76742510726862411e-03 * DAYS_PER_YEAR,
        4.99852801234917238e-03 * DAYS_PER_YEAR,
        2.30417297573763929e-05 * DAYS_PER_YEAR,
        2.85885980666130812e-04 * SOLAR_MASS,
    ),
    (
        1.28943695621391310e01,
        -1.51111514016986312e01,
        -2.23307578892655734e-01,
        2.96460137564761618e-03 * DAYS_PER_YEAR,
        2.37847173959480950e-03 * DAYS_PER_YEAR,
        -2.96589568540237556e-05 * DAYS_PER_YEAR,
        4.36624404335156298e-05 * SOLAR_MASS,
    ),
    (
        1.53796971148509165e01,
        -2.59193146099879641e01,
        1.79258772950371181e-01,
        2.68067772490389322e-03 * DAYS_PER_YEAR,
        1.62824170038242295e-03 * DAYS_PER_YEAR,
        -9.51592254519715870e-05 * DAYS_PER_YEAR,
        5.15138902046611451e-05 * SOLAR_MASS,
    ),
]
NBODY_STEPS = 2000000


def nbody_kora():
    inits = []
    for i, (x, y, z, vx, vy, vz, m) in enumerate(BODIES):
        inits.append(f"    x[{i}] = {plain(x)}")
        inits.append(f"    y[{i}] = {plain(y)}")
        inits.append(f"    z[{i}] = {plain(z)}")
        inits.append(f"    vx[{i}] = {plain(vx)}")
        inits.append(f"    vy[{i}] = {plain(vy)}")
        inits.append(f"    vz[{i}] = {plain(vz)}")
        inits.append(f"    m[{i}] = {plain(m)}")
    return (
        """fn main() !io
    let mut x = vec[f64](5, 0.0)
    let mut y = vec[f64](5, 0.0)
    let mut z = vec[f64](5, 0.0)
    let mut vx = vec[f64](5, 0.0)
    let mut vy = vec[f64](5, 0.0)
    let mut vz = vec[f64](5, 0.0)
    let mut m = vec[f64](5, 0.0)
"""
        + "\n".join(inits)
        + f"""
    let sol = m[0]
    let mut px = 0.0
    let mut py = 0.0
    let mut pz = 0.0
    for i in 0..5
        px += m[i] * vx[i]
        py += m[i] * vy[i]
        pz += m[i] * vz[i]
    vx[0] = -px / sol
    vy[0] = -py / sol
    vz[0] = -pz / sol
    let dt = 0.01
    let mut step = 0
    let mut i = 0
    while step < {NBODY_STEPS}
        i = 0
        while i < 5
            let mut j = i + 1
            while j < 5
                let dx = x[i] - x[j]
                let dy = y[i] - y[j]
                let dz = z[i] - z[j]
                let d2 = dx * dx + dy * dy + dz * dz
                let mag = dt / (d2 * sqrt(d2))
                let mi = m[i]
                let mj = m[j]
                vx[i] = vx[i] - dx * mj * mag
                vy[i] = vy[i] - dy * mj * mag
                vz[i] = vz[i] - dz * mj * mag
                vx[j] = vx[j] + dx * mi * mag
                vy[j] = vy[j] + dy * mi * mag
                vz[j] = vz[j] + dz * mi * mag
                j += 1
            i += 1
        i = 0
        while i < 5
            x[i] = x[i] + dt * vx[i]
            y[i] = y[i] + dt * vy[i]
            z[i] = z[i] + dt * vz[i]
            i += 1
        step += 1
    let mut e = 0.0
    i = 0
    while i < 5
        let mut j = i + 1
        while j < 5
            let dx = x[i] - x[j]
            let dy = y[i] - y[j]
            let dz = z[i] - z[j]
            let d2 = dx * dx + dy * dy + dz * dz
            e = e - (m[i] * m[j]) / sqrt(d2)
            j += 1
        i += 1
    i = 0
    while i < 5
        e = e + 0.5 * m[i] * (vx[i] * vx[i] + vy[i] * vy[i] + vz[i] * vz[i])
        i += 1
    print(e)
"""
    )


def nbody_rust():
    inits = []
    for i, (x, y, z, vx, vy, vz, m) in enumerate(BODIES):
        inits.append(f"    x[{i}] = {plain(x)};")
        inits.append(f"    y[{i}] = {plain(y)};")
        inits.append(f"    z[{i}] = {plain(z)};")
        inits.append(f"    vx[{i}] = {plain(vx)};")
        inits.append(f"    vy[{i}] = {plain(vy)};")
        inits.append(f"    vz[{i}] = {plain(vz)};")
        inits.append(f"    m[{i}] = {plain(m)};")
    return (
        """fn main() {
    let mut x = [0.0_f64; 5];
    let mut y = [0.0_f64; 5];
    let mut z = [0.0_f64; 5];
    let mut vx = [0.0_f64; 5];
    let mut vy = [0.0_f64; 5];
    let mut vz = [0.0_f64; 5];
    let mut m = [0.0_f64; 5];
"""
        + "\n".join(inits)
        + f"""
    let sol = m[0];
    let mut px = 0.0_f64;
    let mut py = 0.0_f64;
    let mut pz = 0.0_f64;
    for i in 0..5 {{
        px += m[i] * vx[i];
        py += m[i] * vy[i];
        pz += m[i] * vz[i];
    }}
    vx[0] = -px / sol;
    vy[0] = -py / sol;
    vz[0] = -pz / sol;
    let dt = 0.01_f64;
    for _ in 0..{NBODY_STEPS} {{
        for i in 0..5 {{
            for j in (i + 1)..5 {{
                let dx = x[i] - x[j];
                let dy = y[i] - y[j];
                let dz = z[i] - z[j];
                let d2 = dx * dx + dy * dy + dz * dz;
                let mag = dt / (d2 * d2.sqrt());
                let mi = m[i];
                let mj = m[j];
                vx[i] -= dx * mj * mag;
                vy[i] -= dy * mj * mag;
                vz[i] -= dz * mj * mag;
                vx[j] += dx * mi * mag;
                vy[j] += dy * mi * mag;
                vz[j] += dz * mi * mag;
            }}
        }}
        for i in 0..5 {{
            x[i] += dt * vx[i];
            y[i] += dt * vy[i];
            z[i] += dt * vz[i];
        }}
    }}
    let mut e = 0.0_f64;
    for i in 0..5 {{
        for j in (i + 1)..5 {{
            let dx = x[i] - x[j];
            let dy = y[i] - y[j];
            let dz = z[i] - z[j];
            let d2 = dx * dx + dy * dy + dz * dz;
            e -= (m[i] * m[j]) / d2.sqrt();
        }}
    }}
    for i in 0..5 {{
        e += 0.5 * m[i] * (vx[i] * vx[i] + vy[i] * vy[i] + vz[i] * vz[i]);
    }}
    println!("{{:.6}}", e);
}}
"""
    )


def nbody_py():
    lines = ["import math", "x=[0.0]*5", "y=[0.0]*5", "z=[0.0]*5", "vx=[0.0]*5", "vy=[0.0]*5", "vz=[0.0]*5", "m=[0.0]*5"]
    for i, (bx, by, bz, bvx, bvy, bvz, bm) in enumerate(BODIES):
        lines += [
            f"x[{i}]={plain(bx)}", f"y[{i}]={plain(by)}", f"z[{i}]={plain(bz)}",
            f"vx[{i}]={plain(bvx)}", f"vy[{i}]={plain(bvy)}", f"vz[{i}]={plain(bvz)}",
            f"m[{i}]={plain(bm)}",
        ]
    return "\n".join(lines) + f"""
sol = m[0]
px = py = pz = 0.0
for i in range(5):
    px += m[i] * vx[i]
    py += m[i] * vy[i]
    pz += m[i] * vz[i]
vx[0] = -px / sol
vy[0] = -py / sol
vz[0] = -pz / sol
dt = 0.01
for _ in range({NBODY_STEPS}):
    for i in range(5):
        for j in range(i + 1, 5):
            dx = x[i] - x[j]
            dy = y[i] - y[j]
            dz = z[i] - z[j]
            d2 = dx * dx + dy * dy + dz * dz
            mag = dt / (d2 * math.sqrt(d2))
            mi = m[i]
            mj = m[j]
            vx[i] -= dx * mj * mag
            vy[i] -= dy * mj * mag
            vz[i] -= dz * mj * mag
            vx[j] += dx * mi * mag
            vy[j] += dy * mi * mag
            vz[j] += dz * mi * mag
    for i in range(5):
        x[i] += dt * vx[i]
        y[i] += dt * vy[i]
        z[i] += dt * vz[i]
e = 0.0
for i in range(5):
    for j in range(i + 1, 5):
        dx = x[i] - x[j]
        dy = y[i] - y[j]
        dz = z[i] - z[j]
        d2 = dx * dx + dy * dy + dz * dz
        e -= (m[i] * m[j]) / math.sqrt(d2)
for i in range(5):
    e += 0.5 * m[i] * (vx[i] * vx[i] + vy[i] * vy[i] + vz[i] * vz[i])
print(f"{{e:.6f}}")
"""


# ---------------------------------------------------------------------------
# 2. FFT (radix-2 iterative, forward + inverse per iteration)
# ---------------------------------------------------------------------------
FFT_N = 1024
FFT_ITERS = 100

FFT_KORA = f"""fn main() !io
    let n = {FFT_N}
    let half_n = n / 2
    let pi = 3.141592653589793
    let mut cos_t = vec[f64](half_n, 0.0)
    let mut sin_t = vec[f64](half_n, 0.0)
    for k in 0..half_n
        let ang = 2.0 * pi * (k as f64) / (n as f64)
        cos_t[k] = cos(ang)
        sin_t[k] = sin(ang)
    let mut base_re = vec[f64](n, 0.0)
    let mut base_im = vec[f64](n, 0.0)
    for i in 0..n
        base_re[i] = ((i % 7) as f64) - 3.0
        base_im[i] = ((i % 5) as f64) * 0.25 - 0.5
    let mut rev = vec[i64](n, 0)
    let mut r = 0
    for i in 0..n
        rev[i] = r
        let mut bit = n / 2
        while bit > 0 and r >= bit
            r -= bit
            bit = bit / 2
        if bit > 0
            r += bit
    let mut re = vec[f64](n, 0.0)
    let mut im = vec[f64](n, 0.0)
    let mut total = 0.0
    let mut it = 0
    while it < {FFT_ITERS}
        let mut pass = 0
        while pass < 2
            let mut dir = 1.0
            if pass == 1
                dir = -1.0
            for i in 0..n
                let p = rev[i]
                re[p] = base_re[i]
                im[p] = base_im[i]
            let mut length = 2
            while length <= n
                let half = length / 2
                let step = n / length
                let mut start = 0
                while start < n
                    let mut k = 0
                    while k < half
                        let wr = cos_t[k * step]
                        let wi = dir * sin_t[k * step]
                        let a = start + k
                        let b = a + half
                        let tr = re[b] * wr - im[b] * wi
                        let ti = re[b] * wi + im[b] * wr
                        re[b] = re[a] - tr
                        im[b] = im[a] - ti
                        re[a] = re[a] + tr
                        im[a] = im[a] + ti
                        k += 1
                    start += length
                length = length * 2
            if pass == 0
                let mut mag = 0.0
                for i in 0..n
                    mag += abs_f64(re[i]) + abs_f64(im[i])
                total += mag
            pass += 1
        it += 1
    print(total)
"""

FFT_RUST = f"""fn main() {{
    let n = {FFT_N}_usize;
    let half_n = n / 2;
    let pi = std::f64::consts::PI;
    let mut cos_t = vec![0.0_f64; half_n];
    let mut sin_t = vec![0.0_f64; half_n];
    for k in 0..half_n {{
        let ang = 2.0 * pi * (k as f64) / (n as f64);
        cos_t[k] = ang.cos();
        sin_t[k] = ang.sin();
    }}
    let mut base_re = vec![0.0_f64; n];
    let mut base_im = vec![0.0_f64; n];
    for i in 0..n {{
        base_re[i] = ((i % 7) as f64) - 3.0;
        base_im[i] = ((i % 5) as f64) * 0.25 - 0.5;
    }}
    let mut rev = vec![0_usize; n];
    let mut r = 0_usize;
    for i in 0..n {{
        rev[i] = r;
        let mut bit = n / 2;
        while bit > 0 && r >= bit {{
            r -= bit;
            bit /= 2;
        }}
        if bit > 0 {{
            r += bit;
        }}
    }}
    let mut re = vec![0.0_f64; n];
    let mut im = vec![0.0_f64; n];
    let mut total = 0.0_f64;
    for _ in 0..{FFT_ITERS} {{
        for pass in 0..2 {{
            let dir = if pass == 0 {{ 1.0 }} else {{ -1.0 }};
            for i in 0..n {{
                let p = rev[i];
                re[p] = base_re[i];
                im[p] = base_im[i];
            }}
            let mut length = 2_usize;
            while length <= n {{
                let half = length / 2;
                let step = n / length;
                let mut start = 0_usize;
                while start < n {{
                    for k in 0..half {{
                        let wr = cos_t[k * step];
                        let wi = dir * sin_t[k * step];
                        let a = start + k;
                        let b = a + half;
                        let tr = re[b] * wr - im[b] * wi;
                        let ti = re[b] * wi + im[b] * wr;
                        re[b] = re[a] - tr;
                        im[b] = im[a] - ti;
                        re[a] = re[a] + tr;
                        im[a] = im[a] + ti;
                    }}
                    start += length;
                }}
                length *= 2;
            }}
            if pass == 0 {{
                let mut mag = 0.0_f64;
                for i in 0..n {{
                    mag += re[i].abs() + im[i].abs();
                }}
                total += mag;
            }}
        }}
    }}
    println!("{{:.6}}", total);
}}
"""

FFT_PY = f"""import math
n = {FFT_N}
half_n = n // 2
pi = math.pi
cos_t = [0.0] * half_n
sin_t = [0.0] * half_n
for k in range(half_n):
    ang = 2.0 * pi * k / n
    cos_t[k] = math.cos(ang)
    sin_t[k] = math.sin(ang)
base_re = [float((i % 7) - 3) for i in range(n)]
base_im = [((i % 5) * 0.25 - 0.5) for i in range(n)]
rev = [0] * n
r = 0
for i in range(n):
    rev[i] = r
    bit = n // 2
    while bit > 0 and r >= bit:
        r -= bit
        bit //= 2
    if bit > 0:
        r += bit
re = [0.0] * n
im = [0.0] * n
total = 0.0
for _ in range({FFT_ITERS}):
    for passage in range(2):
        direction = 1.0 if passage == 0 else -1.0
        for i in range(n):
            p = rev[i]
            re[p] = base_re[i]
            im[p] = base_im[i]
        length = 2
        while length <= n:
            half = length // 2
            step = n // length
            start = 0
            while start < n:
                for k in range(half):
                    wr = cos_t[k * step]
                    wi = direction * sin_t[k * step]
                    a = start + k
                    b = a + half
                    tr = re[b] * wr - im[b] * wi
                    ti = re[b] * wi + im[b] * wr
                    re[b] = re[a] - tr
                    im[b] = im[a] - ti
                    re[a] = re[a] + tr
                    im[a] = im[a] + ti
                start += length
            length *= 2
        if passage == 0:
            mag = 0.0
            for i in range(n):
                mag += abs(re[i]) + abs(im[i])
            total += mag
print(f"{{total:.6f}}")
"""


# ---------------------------------------------------------------------------
# 3. LU decomposition with partial pivoting
# ---------------------------------------------------------------------------
LU_N = 100
LU_ITERS = 60

LU_KORA = f"""fn main() !io
    let n = {LU_N}
    let mut a = vec[f64](n * n, 0.0)
    let mut it = 0
    while it < {LU_ITERS}
        for i in 0..n
            for j in 0..n
                let mut v = (((i * 17 + j * 31 + it * 13) % 1000) as f64) / 1000.0 - 0.5
                if i == j
                    v += 1.5
                a[i * n + j] = v
        let mut k = 0
        while k < n
            let mut p = k
            let mut maxv = abs_f64(a[k * n + k])
            let mut i = k + 1
            while i < n
                let v = abs_f64(a[i * n + k])
                if v > maxv
                    maxv = v
                    p = i
                i += 1
            if p != k
                let mut j = 0
                while j < n
                    let tmp = a[k * n + j]
                    a[k * n + j] = a[p * n + j]
                    a[p * n + j] = tmp
                    j += 1
            let diag = a[k * n + k]
            i = k + 1
            while i < n
                let factor = a[i * n + k] / diag
                a[i * n + k] = factor
                let mut j = k + 1
                while j < n
                    a[i * n + j] = a[i * n + j] - factor * a[k * n + j]
                    j += 1
                i += 1
            k += 1
        it += 1
    let mut s = 0.0
    for i in 0..n * n
        s += a[i]
    print(s)
"""

LU_RUST = f"""fn main() {{
    let n = {LU_N}_usize;
    let mut a = vec![0.0_f64; n * n];
    for it in 0..{LU_ITERS}_i64 {{
        for i in 0..n {{
            for j in 0..n {{
                let mut v = (((i * 17 + j * 31 + (it as usize) * 13) % 1000) as f64) / 1000.0 - 0.5;
                if i == j {{
                    v += 1.5;
                }}
                a[i * n + j] = v;
            }}
        }}
        for k in 0..n {{
            let mut p = k;
            let mut maxv = a[k * n + k].abs();
            for i in (k + 1)..n {{
                let v = a[i * n + k].abs();
                if v > maxv {{
                    maxv = v;
                    p = i;
                }}
            }}
            if p != k {{
                for j in 0..n {{
                    a.swap(k * n + j, p * n + j);
                }}
            }}
            let diag = a[k * n + k];
            for i in (k + 1)..n {{
                let factor = a[i * n + k] / diag;
                a[i * n + k] = factor;
                for j in (k + 1)..n {{
                    a[i * n + j] -= factor * a[k * n + j];
                }}
            }}
        }}
    }}
    let mut s = 0.0_f64;
    for i in 0..n * n {{
        s += a[i];
    }}
    println!("{{:.6}}", s);
}}
"""

LU_PY = f"""n = {LU_N}
a = [0.0] * (n * n)
for it in range({LU_ITERS}):
    for i in range(n):
        base = i * n
        for j in range(n):
            v = ((i * 17 + j * 31 + it * 13) % 1000) / 1000.0 - 0.5
            if i == j:
                v += 1.5
            a[base + j] = v
    for k in range(n):
        p = k
        maxv = abs(a[k * n + k])
        for i in range(k + 1, n):
            v = abs(a[i * n + k])
            if v > maxv:
                maxv = v
                p = i
        if p != k:
            for j in range(n):
                a[k * n + j], a[p * n + j] = a[p * n + j], a[k * n + j]
        diag = a[k * n + k]
        for i in range(k + 1, n):
            factor = a[i * n + k] / diag
            a[i * n + k] = factor
            row_i = i * n
            row_k = k * n
            for j in range(k + 1, n):
                a[row_i + j] -= factor * a[row_k + j]
s = sum(a)
print(f"{{s:.6f}}")
"""


# ---------------------------------------------------------------------------
# 4. Sparse matrix-vector product (10 nonzeros per row)
# ---------------------------------------------------------------------------
SP_N = 20000
SP_NNZ_ROW = 10
SP_ITERS = 100

SPARSE_KORA = f"""fn main() !io
    let n = {SP_N}
    let nnz_row = {SP_NNZ_ROW}
    let mut col = vec[i64](n * nnz_row, 0)
    let mut val = vec[f64](n * nnz_row, 0.0)
    let mut x = vec[f64](n, 0.0)
    let mut y = vec[f64](n, 0.0)
    for i in 0..n
        x[i] = ((i % 97) as f64) / 97.0
        for k in 0..nnz_row
            let idx = i * nnz_row + k
            col[idx] = (i * 7919 + k * 104729) % n
            val[idx] = (((i * 31 + k * 17) % 100) as f64) / 100.0
    let mut it = 0
    while it < {SP_ITERS}
        for i in 0..n
            let mut sum = 0.0
            let base = i * nnz_row
            for k in 0..nnz_row
                sum += val[base + k] * x[col[base + k]]
            y[i] = sum
        for i in 0..n
            x[i] = y[i] * 0.01 + 0.5
        it += 1
    let mut s = 0.0
    for i in 0..n
        s += x[i] + y[i]
    print(s)
"""

SPARSE_RUST = f"""fn main() {{
    let n = {SP_N}_usize;
    let nnz_row = {SP_NNZ_ROW}_usize;
    let mut col = vec![0_usize; n * nnz_row];
    let mut val = vec![0.0_f64; n * nnz_row];
    let mut x = vec![0.0_f64; n];
    let mut y = vec![0.0_f64; n];
    for i in 0..n {{
        x[i] = ((i % 97) as f64) / 97.0;
        for k in 0..nnz_row {{
            let idx = i * nnz_row + k;
            col[idx] = (i * 7919 + k * 104729) % n;
            val[idx] = (((i * 31 + k * 17) % 100) as f64) / 100.0;
        }}
    }}
    for _ in 0..{SP_ITERS} {{
        for i in 0..n {{
            let mut sum = 0.0_f64;
            let base = i * nnz_row;
            for k in 0..nnz_row {{
                sum += val[base + k] * x[col[base + k]];
            }}
            y[i] = sum;
        }}
        for i in 0..n {{
            x[i] = y[i] * 0.01 + 0.5;
        }}
    }}
    let mut s = 0.0_f64;
    for i in 0..n {{
        s += x[i] + y[i];
    }}
    println!("{{:.6}}", s);
}}
"""

SPARSE_PY = f"""n = {SP_N}
nnz_row = {SP_NNZ_ROW}
col = [0] * (n * nnz_row)
val = [0.0] * (n * nnz_row)
x = [0.0] * n
y = [0.0] * n
for i in range(n):
    x[i] = (i % 97) / 97.0
    base = i * nnz_row
    for k in range(nnz_row):
        idx = base + k
        col[idx] = (i * 7919 + k * 104729) % n
        val[idx] = ((i * 31 + k * 17) % 100) / 100.0
for _ in range({SP_ITERS}):
    for i in range(n):
        s = 0.0
        base = i * nnz_row
        for k in range(nnz_row):
            s += val[base + k] * x[col[base + k]]
        y[i] = s
    for i in range(n):
        x[i] = y[i] * 0.01 + 0.5
s = 0.0
for i in range(n):
    s += x[i] + y[i]
print(f"{{s:.6f}}")
"""


# ---------------------------------------------------------------------------
# 5. Dense matrix multiplication f64 (i-k-j order)
# ---------------------------------------------------------------------------
MM_N = 256

MATMUL_KORA = f"""fn main() !io
    let n = {MM_N}
    let mut a = vec[f64](n * n, 0.0)
    let mut b = vec[f64](n * n, 0.0)
    let mut c = vec[f64](n * n, 0.0)
    for i in 0..n
        for j in 0..n
            a[i * n + j] = ((i * 7 + j * 3) % 17) as f64 - 8.0
            b[i * n + j] = ((i * 5 + j * 11) % 13) as f64 - 6.0
    for i in 0..n
        for k in 0..n
            let aik = a[i * n + k]
            for j in 0..n
                c[i * n + j] += aik * b[k * n + j]
    let mut s = 0.0
    for i in 0..n * n
        s += c[i]
    print(s as i64)
"""

MATMUL_RUST = f"""fn main() {{
    let n = {MM_N}_usize;
    let mut a = vec![0.0_f64; n * n];
    let mut b = vec![0.0_f64; n * n];
    let mut c = vec![0.0_f64; n * n];
    for i in 0..n {{
        for j in 0..n {{
            a[i * n + j] = ((i * 7 + j * 3) % 17) as f64 - 8.0;
            b[i * n + j] = ((i * 5 + j * 11) % 13) as f64 - 6.0;
        }}
    }}
    for i in 0..n {{
        for k in 0..n {{
            let aik = a[i * n + k];
            for j in 0..n {{
                c[i * n + j] += aik * b[k * n + j];
            }}
        }}
    }}
    let mut s = 0.0_f64;
    for i in 0..n * n {{
        s += c[i];
    }}
    println!("{{}}", s as i64);
}}
"""

MATMUL_PY = f"""n = {MM_N}
a = [0.0] * (n * n)
b = [0.0] * (n * n)
c = [0.0] * (n * n)
for i in range(n):
    for j in range(n):
        a[i * n + j] = float((i * 7 + j * 3) % 17 - 8)
        b[i * n + j] = float((i * 5 + j * 11) % 13 - 6)
for i in range(n):
    for k in range(n):
        aik = a[i * n + k]
        row = i * n
        row_b = k * n
        for j in range(n):
            c[row + j] += aik * b[row_b + j]
print(int(sum(c)))
"""


# ---------------------------------------------------------------------------
# 6. Sort 200k i64: Kora custom iterative quicksort vs idiomatic std sorts
# ---------------------------------------------------------------------------
SORT_N = 200000

SORT_KORA = f"""fn main() !io
    let n = {SORT_N}
    let mut arr = vec[i64](n, 0)
    let mut s = 1234567
    for i in 0..n
        s = (s * 1664525 + 1013904223) % 1000000007
        if s < 0
            s = -s
        arr[i] = s % 1000000
    let mut stack_lo = vec[i64](n, 0)
    let mut stack_hi = vec[i64](n, 0)
    let mut top = 0
    stack_lo[top] = 0
    stack_hi[top] = n - 1
    top += 1
    while top > 0
        top -= 1
        let lo = stack_lo[top]
        let hi = stack_hi[top]
        if lo >= hi
            continue
        let pivot = arr[(lo + hi) / 2]
        let mut i = lo
        let mut j = hi
        while i <= j
            while arr[i] < pivot
                i += 1
            while arr[j] > pivot
                j -= 1
            if i <= j
                let tmp = arr[i]
                arr[i] = arr[j]
                arr[j] = tmp
                i += 1
                j -= 1
        if lo < j
            stack_lo[top] = lo
            stack_hi[top] = j
            top += 1
        if i < hi
            stack_lo[top] = i
            stack_hi[top] = hi
            top += 1
    let mut sum = 0
    for i in 0..n
        sum = (sum + arr[i] * ((i % 97) + 1)) % 1000000007
    print(sum)
"""

SORT_RUST = f"""fn main() {{
    let n = {SORT_N}_usize;
    let mut arr = vec![0_i64; n];
    let mut s = 1234567_i64;
    for i in 0..n {{
        s = (s * 1664525 + 1013904223) % 1000000007;
        if s < 0 {{
            s = -s;
        }}
        arr[i] = s % 1000000;
    }}
    arr.sort_unstable();
    let mut sum = 0_i64;
    for i in 0..n {{
        sum = (sum + arr[i] * (((i % 97) + 1) as i64)) % 1000000007;
    }}
    println!("{{}}", sum);
}}
"""

SORT_PY = f"""n = {SORT_N}
arr = [0] * n
s = 1234567
for i in range(n):
    s = (s * 1664525 + 1013904223) % 1000000007
    if s < 0:
        s = -s
    arr[i] = s % 1000000
arr.sort()
total = 0
for i in range(n):
    total = (total + arr[i] * ((i % 97) + 1)) % 1000000007
print(total)
"""


# ---------------------------------------------------------------------------
# 7. Sieve of Eratosthenes (5,000,000)
# ---------------------------------------------------------------------------
SIEVE_N = 5000000

SIEVE_KORA = f"""fn main() !io
    let limit = {SIEVE_N}
    let mut is_prime = vec[i64](limit, 1)
    is_prime[0] = 0
    is_prime[1] = 0
    let mut p = 2
    while p * p < limit
        if is_prime[p] == 1
            let mut m = p * p
            while m < limit
                is_prime[m] = 0
                m += p
        p += 1
    let mut count = 0
    for i in 2..limit
        count += is_prime[i]
    print(count)
"""

SIEVE_RUST = f"""fn main() {{
    let limit = {SIEVE_N}_usize;
    let mut is_prime = vec![1_u8; limit];
    is_prime[0] = 0;
    is_prime[1] = 0;
    let mut p = 2_usize;
    while p * p < limit {{
        if is_prime[p] == 1 {{
            let mut m = p * p;
            while m < limit {{
                is_prime[m] = 0;
                m += p;
            }}
        }}
        p += 1;
    }}
    let mut count = 0_i64;
    for i in 2..limit {{
        count += is_prime[i] as i64;
    }}
    println!("{{}}", count);
}}
"""

SIEVE_PY = f"""limit = {SIEVE_N}
s = bytearray(b"\\x01") * limit
s[0] = s[1] = 0
p = 2
while p * p < limit:
    if s[p]:
        start = p * p
        s[start::p] = bytes(((limit - 1 - start) // p) + 1)
    p += 1
print(sum(s))
"""


# ---------------------------------------------------------------------------
# 8. N-Queens 12 (recursive backtracking)
# ---------------------------------------------------------------------------
NQ_N = 12

NQUEENS_KORA = f"""fn nqueens(row: i64, n: i64, mut cols: vec[i64], mut d1: vec[i64], mut d2: vec[i64]) -> i64
    if row == n
        return 1
    let mut count = 0
    let mut c = 0
    while c < n
        let a = row + c
        let b = row - c + n
        if cols[c] == 0 and d1[a] == 0 and d2[b] == 0
            cols[c] = 1
            d1[a] = 1
            d2[b] = 1
            count += nqueens(row + 1, n, cols, d1, d2)
            cols[c] = 0
            d1[a] = 0
            d2[b] = 0
        c += 1
    return count

fn main() !io
    let n = {NQ_N}
    let mut cols = vec[i64](n, 0)
    let mut d1 = vec[i64](2 * n, 0)
    let mut d2 = vec[i64](2 * n, 0)
    print(nqueens(0, n, cols, d1, d2))
"""

NQUEENS_RUST = f"""fn nqueens(row: i64, n: i64, cols: &mut [i64], d1: &mut [i64], d2: &mut [i64]) -> i64 {{
    if row == n {{
        return 1;
    }}
    let mut count = 0_i64;
    for c in 0..n {{
        let a = (row + c) as usize;
        let b = (row - c + n) as usize;
        let cu = c as usize;
        if cols[cu] == 0 && d1[a] == 0 && d2[b] == 0 {{
            cols[cu] = 1;
            d1[a] = 1;
            d2[b] = 1;
            count += nqueens(row + 1, n, cols, d1, d2);
            cols[cu] = 0;
            d1[a] = 0;
            d2[b] = 0;
        }}
    }}
    count
}}
fn main() {{
    let n = {NQ_N}_i64;
    let mut cols = vec![0_i64; n as usize];
    let mut d1 = vec![0_i64; (2 * n) as usize];
    let mut d2 = vec![0_i64; (2 * n) as usize];
    println!("{{}}", nqueens(0, n, &mut cols, &mut d1, &mut d2));
}}
"""

NQUEENS_PY = f"""n = {NQ_N}
cols = [0] * n
d1 = [0] * (2 * n)
d2 = [0] * (2 * n)
def nqueens(row):
    if row == n:
        return 1
    count = 0
    for c in range(n):
        a = row + c
        b = row - c + n
        if cols[c] == 0 and d1[a] == 0 and d2[b] == 0:
            cols[c] = 1
            d1[a] = 1
            d2[b] = 1
            count += nqueens(row + 1)
            cols[c] = 0
            d1[a] = 0
            d2[b] = 0
    return count
print(nqueens(0))
"""


BENCHES = [
    # (name, kora, rust, python, tol_rel, py_runs, kora_runs)
    ("CLBG nbody (2M steps)", nbody_kora(), nbody_rust(), nbody_py(), 1e-9, 1, 5),
    ("FFT radix-2 (1024 x100)", FFT_KORA, FFT_RUST, FFT_PY, 1e-4, 1, 5),
    ("LU dense (100^3 x60)", LU_KORA, LU_RUST, LU_PY, 1e-9, 1, 5),
    ("Sparse matvec (200k x100)", SPARSE_KORA, SPARSE_RUST, SPARSE_PY, 1e-9, 1, 5),
    ("Matmul f64 (256^3)", MATMUL_KORA, MATMUL_RUST, MATMUL_PY, None, 1, 5),
    ("Quicksort 200k i64", SORT_KORA, SORT_RUST, SORT_PY, None, 1, 5),
    ("Sieve 5M", SIEVE_KORA, SIEVE_RUST, SIEVE_PY, None, 1, 5),
    ("N-Queens 12", NQUEENS_KORA, NQUEENS_RUST, NQUEENS_PY, None, 1, 5),
]


def outputs_match(ko, ro, po, tol):
    if tol is None:
        return ko == ro == po
    try:
        k, r, p = float(ko), float(ro), float(po)
    except ValueError:
        return False
    for a, b in ((k, r), (k, p)):
        scale = max(1.0, abs(a), abs(b))
        if abs(a - b) / scale > tol:
            return False
    return True


def main():
    print("=== EXTENDED BENCHMARKS: Kora vs Rust -O3 vs Python 3.11 ===")
    print(f"{'Benchmark':<28} | {'Kora':>9} | {'Rust -O3':>9} | {'Py 3.11':>10} | {'K/R':>5} | {'vs Py':>7} | {'RAM K/R':>11} | {'Size K/R':>13} | Status")
    print("-" * 125)
    with tempfile.TemporaryDirectory() as d:
        for name, ksrc, rsrc, psrc, tol, py_runs, kora_runs in BENCHES:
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
                print(f"{name:<28} | COMPILE FAIL: {ck.stderr.strip()}")
                continue
            cr = subprocess.run(["rustc", "-C", "opt-level=3", rf, "-o", re_], capture_output=True, text=True)
            if cr.returncode != 0:
                print(f"{name:<28} | RUST FAIL: {cr.stderr.strip()[:300]}")
                continue

            try:
                km, kr, ko = measure([ke], runs=kora_runs)
                rm, rr, ro = measure([re_], runs=5)
                pm, pr, po = measure(["python", pf], runs=py_runs)
            except Exception as exc:
                print(f"{name:<28} | RUN FAIL: {exc}")
                continue

            ok = outputs_match(ko, ro, po, tol)
            status = "MATCH" if ok else f"DIFF(k={ko},r={ro},p={po})"
            ks, rs = os.path.getsize(ke), os.path.getsize(re_)
            print(
                f"{name:<28} | {km:6.2f} ms | {rm:6.2f} ms | {pm:7.1f} ms | {km/rm:4.2f}x | {pm/km:5.1f}x  | {kr:4.2f}/{rr:4.2f}MB | {ks/1024:4.1f}/{rs/1024:5.1f}KB | {status}"
            )


if __name__ == "__main__":
    main()
