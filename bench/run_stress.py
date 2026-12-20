import ctypes
import ctypes.wintypes as wt
import os
import statistics
import subprocess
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
SRC = os.path.join(ROOT, "bench", "stress")
BUILD = os.path.join(ROOT, "build", "stress")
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


def measure(cmd, runs=3, timeout=15):
    times = []
    peaks = []
    out_txt = ""
    for _ in range(runs):
        t0 = time.perf_counter()
        p = subprocess.Popen(cmd, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
        try:
            out, err = p.communicate(timeout=timeout)
        except subprocess.TimeoutExpired:
            p.kill()
            return None, 0.0, "TIMEOUT", -1
        t1 = time.perf_counter()
        if p.returncode != 0:
            msg = (out + err).decode(errors="ignore").strip().splitlines()
            return None, 0.0, (msg[0] if msg else "CRASH"), p.returncode
        pmc = PROCESS_MEMORY_COUNTERS()
        pmc.cb = ctypes.sizeof(pmc)
        ok = GetProcessMemoryInfo(int(p._handle), ctypes.byref(pmc), pmc.cb)
        times.append((t1 - t0) * 1000.0)
        peaks.append((pmc.PeakWorkingSetSize / 1024.0 / 1024.0) if ok else 0.0)
        out_txt = out.decode(errors="ignore").strip()
    return statistics.median(times), max(peaks), out_txt, 0


def main():
    tests = [
        ("matmul_120", "matmul_120.kora", "matmul_120.rs"),
        ("qsort_50k", "qsort_50k.kora", "qsort_50k.rs"),
        ("ackermann_3_9", "ackermann.kora", "ackermann.rs"),
        ("neg_divmod_1M", "neg_divmod.kora", "neg_divmod.rs"),
        ("big_vec_5M", "big_vec_5M.kora", "big_vec_5M.rs"),
        ("abi_4args_50k", "abi_4args.kora", "abi_4args.rs"),
    ]
    print(f"{'Stress Test':<16} {'Lang':<10} {'Time (ms)':>10} {'Peak RAM':>10} {'Size (B)':>10} {'Out':>14}")
    print("-" * 76)
    for label, kf, rf in tests:
        k_exe = os.path.join(BUILD, kf.replace(".kora", "_kora.exe"))
        r_exe = os.path.join(BUILD, rf.replace(".rs", "_rust.exe"))
        kb = subprocess.run([KORA, "build", os.path.join(SRC, kf), "-o", k_exe], capture_output=True, text=True)
        rb = subprocess.run(["rustc", "-C", "opt-level=3", "-o", r_exe, os.path.join(SRC, rf)], capture_output=True, text=True)
        if kb.returncode != 0:
            print(f"{label:<16} {'Kora':<10} {'BUILD FAIL':>10} | {kb.stderr.strip().splitlines()[0]}")
            print("-" * 76)
            continue
        if rb.returncode != 0:
            print(f"{label:<16} {'Rust -O3':<10} {'BUILD FAIL':>10} | {rb.stderr.strip().splitlines()[0]}")
            print("-" * 76)
            continue
        k_ms, k_mb, k_out, k_rc = measure([k_exe])
        r_ms, r_mb, r_out, r_rc = measure([r_exe])
        k_ms_s = f"{k_ms:>10.2f}" if k_ms is not None else f"{'FAIL('+str(k_rc)+')':>10}"
        r_ms_s = f"{r_ms:>10.2f}" if r_ms is not None else f"{'FAIL('+str(r_rc)+')':>10}"
        print(f"{label:<16} {'Kora':<10} {k_ms_s} {k_mb:>7.2f} MB {os.path.getsize(k_exe):>10,} {k_out:>14}")
        print(f"{label:<16} {'Rust -O3':<10} {r_ms_s} {r_mb:>7.2f} MB {os.path.getsize(r_exe):>10,} {r_out:>14}")
        if k_rc == 0 and r_rc == 0:
            status = "MATCH" if k_out == r_out else f"MISMATCH ({k_out} != {r_out})"
            ratio = f"{k_ms / r_ms:.2f}x" if r_ms and r_ms > 0 else "n/a"
            print(f"  => {status} | Kora/Rust ratio: {ratio}")
        else:
            print(f"  => CRASH/FAIL (k_rc={k_rc}, r_rc={r_rc})")
        print("-" * 76)


if __name__ == "__main__":
    main()
