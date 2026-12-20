import ctypes
import ctypes.wintypes as wt
import os
import statistics
import subprocess
import sys
import time

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
# Localise le compilateur : build local (cargo) d'abord, sinon binaire precompile dans bin/
KORA = next(
    (p for p in (
        os.path.join(ROOT, "kora", "target", "release", "kora.exe"),
        os.path.join(ROOT, "bin", "kora.exe"),
    ) if os.path.exists(p)),
    os.path.join(ROOT, "kora", "target", "release", "kora.exe"),
)
BUILD = os.path.join(ROOT, "build", "bench")
os.makedirs(BUILD, exist_ok=True)


class PROCESS_MEMORY_COUNTERS(ctypes.Structure):
    _fields_ = [
        ("cb", wt.DWORD),
        ("PageFaultCount", wt.DWORD),
        ("PeakWorkingSetSize", ctypes.c_size_t),
        ("WorkingSetSize", ctypes.c_size_t),
        ("QuotaPeakPagedPoolUsage", ctypes.c_size_t),
        ("QuotaPagedPoolUsage", ctypes.c_size_t),
        ("QuotaPeakNonPagedPoolUsage", ctypes.c_size_t),
        ("QuotaNonPagedPoolUsage", ctypes.c_size_t),
        ("PagefileUsage", ctypes.c_size_t),
        ("PeakPagefileUsage", ctypes.c_size_t),
    ]


GetProcessMemoryInfo = ctypes.windll.psapi.GetProcessMemoryInfo
GetProcessMemoryInfo.argtypes = [wt.HANDLE, ctypes.POINTER(PROCESS_MEMORY_COUNTERS), wt.DWORD]
GetProcessMemoryInfo.restype = wt.BOOL


def run_and_measure(cmd, runs=3):
    times = []
    peaks_kb = []
    out_text = ""
    for _ in range(runs):
        t0 = time.perf_counter()
        p = subprocess.Popen(cmd, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
        # Poll peak RSS while alive, then once finished before handle closes
        pmc = PROCESS_MEMORY_COUNTERS()
        pmc.cb = ctypes.sizeof(pmc)
        out, err = p.communicate()
        t1 = time.perf_counter()
        if p.returncode != 0:
            raise RuntimeError(f"Failed {cmd}: rc={p.returncode} err={err.decode(errors='ignore')}")
        ok = GetProcessMemoryInfo(int(p._handle), ctypes.byref(pmc), pmc.cb)
        times.append((t1 - t0) * 1000.0)
        peaks_kb.append((pmc.PeakWorkingSetSize / 1024.0) if ok else 0.0)
        out_text = out.decode(errors="ignore").strip()
    return statistics.median(times), max(peaks_kb), out_text


def compile_timed(cmd):
    t0 = time.perf_counter()
    r = subprocess.run(cmd, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    t1 = time.perf_counter()
    if r.returncode != 0:
        raise RuntimeError(f"Compile failed {cmd}: {r.stderr.decode(errors='ignore')}")
    return (t1 - t0) * 1000.0


def main():
    benches = [
        ("hello", "hello.kora", "hello.rs", "hello.py", 5, 1, False),
        ("fib(38)", "fib.kora", "fib.rs", "fib.py", 3, 1, True),
        ("sum_50M", "sum_loop.kora", "sum_loop.rs", "sum_loop.py", 3, 1, True),
        ("sieve_1M", "sieve.kora", "sieve.rs", "sieve.py", 3, 1, True),
        ("collatz_200k", "collatz.kora", "collatz.rs", "collatz.py", 3, 1, True),
        ("particles_1M x100", "particles.kora", "particles.rs", "particles.py", 3, 100, True),
    ]

    print(f"{'Bench':<18} {'Lang':<10} {'Time (ms)':>11} {'Peak RAM':>11} {'Size (B)':>11} {'Compile (ms)':>13}")
    print("-" * 78)

    for label, kf, rf, pf, runs, py_scale, verify_eq in benches:
        k_src = os.path.join(ROOT, "examples", kf)
        k_exe = os.path.join(BUILD, kf.replace(".kora", "_kora.exe"))
        r_src = os.path.join(ROOT, "bench", rf)
        r_exe = os.path.join(BUILD, rf.replace(".rs", "_rust.exe"))
        p_src = os.path.join(ROOT, "bench", pf)

        k_ct = compile_timed([KORA, "build", k_src, "-o", k_exe])
        k_sz = os.path.getsize(k_exe)
        k_ms, k_kb, k_out = run_and_measure([k_exe], runs=runs)
        print(f"{label:<18} {'Kora':<10} {k_ms:>11.2f} {k_kb/1024:>8.2f} MB {k_sz:>11,} {k_ct:>13.1f}")

        r_ct = compile_timed(["rustc", "-C", "opt-level=3", "-o", r_exe, r_src])
        r_sz = os.path.getsize(r_exe)
        r_ms, r_kb, r_out = run_and_measure([r_exe], runs=runs)
        print(f"{label:<18} {'Rust -O3':<10} {r_ms:>11.2f} {r_kb/1024:>8.2f} MB {r_sz:>11,} {r_ct:>13.1f}")

        py_runs = 1 if label in ("fib(38)", "sum_50M", "sieve_1M", "collatz_200k", "particles_1M x100") else 3
        p_ms, p_kb, p_out = run_and_measure([sys.executable, p_src], runs=py_runs)
        p_disp = f"{p_ms * py_scale:>9.1f}*" if py_scale > 1 else f"{p_ms:>11.2f}"
        print(f"{label:<18} {'Py 3.11':<10} {p_disp} {p_kb/1024:>8.2f} MB {'(script)':>11} {'(interp)':>13}")
        if verify_eq and not (k_out == r_out == p_out):
            raise RuntimeError(f"MISMATCH on {label}: kora={k_out!r} rust={r_out!r} py={p_out!r}")
        print("-" * 78)

    print("* Python particles_1M x100 = 1 step measured x100")


if __name__ == "__main__":
    main()
