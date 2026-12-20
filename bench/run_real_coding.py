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
SRC = os.path.join(ROOT, "bench", "real_coding")
BUILD = os.path.join(ROOT, "build", "real_coding")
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


def measure(cmd, runs=3):
    times = []
    peaks = []
    out_txt = ""
    for _ in range(runs):
        t0 = time.perf_counter()
        p = subprocess.Popen(cmd, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
        out, err = p.communicate()
        t1 = time.perf_counter()
        if p.returncode != 0:
            raise RuntimeError(f"Fail {cmd}: rc={p.returncode} err={err.decode(errors='ignore')}")
        pmc = PROCESS_MEMORY_COUNTERS()
        pmc.cb = ctypes.sizeof(pmc)
        ok = GetProcessMemoryInfo(int(p._handle), ctypes.byref(pmc), pmc.cb)
        times.append((t1 - t0) * 1000.0)
        peaks.append((pmc.PeakWorkingSetSize / 1024.0 / 1024.0) if ok else 0.0)
        out_txt = out.decode(errors="ignore").strip()
    return statistics.median(times), max(peaks), out_txt


def main():
    tests = [
        ("hash_lcg_5M", "hash_lcg.kora", "hash_lcg.rs"),
        ("sort_12k", "sort_12k.kora", "sort_12k.rs"),
        ("bsearch_500k", "bsearch_500k.kora", "bsearch_500k.rs"),
    ]
    print(f"{'Real Bench':<16} {'Lang':<10} {'Time (ms)':>10} {'Peak RAM':>10} {'Size (B)':>10} {'Out':>14}")
    print("-" * 74)
    for label, kf, rf in tests:
        k_exe = os.path.join(BUILD, kf.replace(".kora", "_kora.exe"))
        r_exe = os.path.join(BUILD, rf.replace(".rs", "_rust.exe"))
        subprocess.run([KORA, "build", os.path.join(SRC, kf), "-o", k_exe], check=True, stdout=subprocess.PIPE)
        subprocess.run(["rustc", "-C", "opt-level=3", "-o", r_exe, os.path.join(SRC, rf)], check=True, stdout=subprocess.PIPE)
        k_ms, k_mb, k_out = measure([k_exe])
        r_ms, r_mb, r_out = measure([r_exe])
        print(f"{label:<16} {'Kora':<10} {k_ms:>10.2f} {k_mb:>7.2f} MB {os.path.getsize(k_exe):>10,} {k_out:>14}")
        print(f"{label:<16} {'Rust -O3':<10} {r_ms:>10.2f} {r_mb:>7.2f} MB {os.path.getsize(r_exe):>10,} {r_out:>14}")
        status = "MATCH" if k_out == r_out else f"MISMATCH ({k_out} != {r_out})"
        ratio = k_ms / r_ms if r_ms > 0 else 0
        print(f"  => {status} | Kora/Rust ratio: {ratio:.2f}x")
        print("-" * 74)


if __name__ == "__main__":
    main()
