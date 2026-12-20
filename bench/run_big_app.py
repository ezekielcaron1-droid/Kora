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


def measure(cmd, runs=5):
    times, peaks = [], []
    out_txt = ""
    for _ in range(runs):
        t0 = time.perf_counter()
        p = subprocess.Popen(cmd, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
        out, err = p.communicate(timeout=30)
        t1 = time.perf_counter()
        if p.returncode != 0:
            raise RuntimeError(f"FAIL rc={p.returncode}: {(out+err).decode(errors='ignore')}")
        pmc = PROCESS_MEMORY_COUNTERS()
        pmc.cb = ctypes.sizeof(pmc)
        ok = GetProcessMemoryInfo(int(p._handle), ctypes.byref(pmc), pmc.cb)
        times.append((t1 - t0) * 1000.0)
        peaks.append((pmc.PeakWorkingSetSize / 1024.0 / 1024.0) if ok else 0.0)
        out_txt = out.decode(errors="ignore").strip()
    return statistics.median(times), max(peaks), out_txt


def main():
    k_src = os.path.join(SRC, "big_app.kora")
    r_src = os.path.join(SRC, "big_app.rs")
    k_exe = os.path.join(BUILD, "big_app_kora.exe")
    r_exe = os.path.join(BUILD, "big_app_rust.exe")

    t0 = time.perf_counter()
    kb = subprocess.run([KORA, "build", k_src, "-o", k_exe], capture_output=True, text=True)
    k_comp = (time.perf_counter() - t0) * 1000.0
    if kb.returncode != 0:
        print("KORA BUILD FAIL:\n", kb.stderr or kb.stdout)
        return

    t0 = time.perf_counter()
    rb = subprocess.run(["rustc", "-C", "opt-level=3", "-o", r_exe, r_src], capture_output=True, text=True)
    r_comp = (time.perf_counter() - t0) * 1000.0
    if rb.returncode != 0:
        print("RUST BUILD FAIL:\n", rb.stderr)
        return

    k_ms, k_mb, k_out = measure([k_exe])
    r_ms, r_mb, r_out = measure([r_exe])

    print(f"=== BIG APP STRESS (~220 lines, 6 subsystems) ===")
    print(f"{'Lang':<10} {'Time (ms)':>10} {'Peak RAM':>10} {'Size (B)':>10} {'Compile (ms)':>13}")
    print("-" * 58)
    print(f"{'Kora':<10} {k_ms:>10.2f} {k_mb:>7.2f} MB {os.path.getsize(k_exe):>10,} {k_comp:>13.1f}")
    print(f"{'Rust -O3':<10} {r_ms:>10.2f} {r_mb:>7.2f} MB {os.path.getsize(r_exe):>10,} {r_comp:>13.1f}")
    print(f"Ratio Kora/Rust time: {k_ms/r_ms:.2f}x | compile speedup: {r_comp/k_comp:.1f}x | size ratio: {os.path.getsize(r_exe)/os.path.getsize(k_exe):.1f}x")
    k_lines = k_out.splitlines()
    r_lines = r_out.splitlines()
    labels = ["heapsort_40k", "dp_grid_250", "dijkstra_220", "stats_80k", "state_100k", "ack_3_8", "final_hash"]
    print("\nOutput verification:")
    all_ok = True
    for lbl, kl, rl in zip(labels, k_lines, r_lines):
        ok = (kl == rl)
        all_ok = all_ok and ok
        print(f"  {lbl:<14}: {'MATCH' if ok else 'MISMATCH'} (kora={kl} rust={rl})")
    if len(k_lines) != len(r_lines):
        all_ok = False
    print(f"\nOVERALL: {'7/7 EXACT MATCH' if all_ok else 'MISMATCH DETECTED'}")


if __name__ == "__main__":
    main()
