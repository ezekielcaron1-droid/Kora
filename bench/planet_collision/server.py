import ctypes
import ctypes.wintypes as wt
import http.server
import json
import os
import re
import socketserver
import subprocess
import time

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))
KORA_EXE = os.path.join(ROOT, "kora", "target", "release", "kora.exe")
KORA_SRC = os.path.join(HERE, "planet_collision.kora")
RUST_SRC = os.path.join(HERE, "planet_collision.rs")
BUILD_DIR = os.path.join(ROOT, "build", "planet_collision")
os.makedirs(BUILD_DIR, exist_ok=True)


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


def patch_params_kora(src: str, p: dict) -> str:
    block = (
        "# __PARAMS_START__\n"
        f"    let n_earth = {p['n_earth']}\n"
        f"    let n_theia = {p['n_theia']}\n"
        f"    let steps = {p['steps']}\n"
        f"    let stride = {p['stride']}\n"
        f"    let gamma_pm = {p['gamma_pm']}\n"
        f"    let angle_deg = {p['angle_deg']}\n"
        f"    let v_ratio_pm = {p['v_ratio_pm']}\n"
        f"    let core_frac_pm = {p['core_frac_pm']}\n"
        f"    let k_eos_silicate = {p['k_eos_silicate']}\n"
        f"    let k_eos_iron = {p['k_eos_iron']}\n"
        f"    let mode_bench = 0\n"
        "    # __PARAMS_END__"
    )
    return re.sub(r"# __PARAMS_START__.*?# __PARAMS_END__", block, src, flags=re.S)


def patch_params_rust(src: str, p: dict) -> str:
    block = (
        "// __PARAMS_START__\n"
        f"    let n_earth = {p['n_earth']}usize;\n"
        f"    let n_theia = {p['n_theia']}usize;\n"
        f"    let steps = {p['steps']}i64;\n"
        f"    let stride = {p['stride']}i64;\n"
        f"    let gamma_pm = {p['gamma_pm']}i64;\n"
        f"    let angle_deg = {p['angle_deg']}i64;\n"
        f"    let v_ratio_pm = {p['v_ratio_pm']}i64;\n"
        f"    let core_frac_pm = {p['core_frac_pm']}i64;\n"
        f"    let k_eos_silicate = {p['k_eos_silicate']}i64;\n"
        f"    let k_eos_iron = {p['k_eos_iron']}i64;\n"
        f"    let mode_bench = 0i64;\n"
        "    // __PARAMS_END__"
    )
    return re.sub(r"// __PARAMS_START__.*?// __PARAMS_END__", block, src, flags=re.S)


def run_exe_measured(exe_path: str):
    t0 = time.perf_counter()
    proc = subprocess.Popen([exe_path], stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    out_bytes, err_bytes = proc.communicate(timeout=30)
    t1 = time.perf_counter()
    if proc.returncode != 0:
        raise RuntimeError(f"Execution failed (rc={proc.returncode}): {err_bytes.decode(errors='ignore')}")
    pmc = PROCESS_MEMORY_COUNTERS()
    pmc.cb = ctypes.sizeof(pmc)
    ok = GetProcessMemoryInfo(int(proc._handle), ctypes.byref(pmc), pmc.cb)
    peak_mb = (pmc.PeakWorkingSetSize / 1024.0 / 1024.0) if ok else 0.0
    return out_bytes.decode("ascii"), (t1 - t0) * 1000.0, peak_mb


def parse_sim_output(raw: str):
    nums = list(map(int, raw.split()))
    idx = 0
    n = nums[idx]; steps = nums[idx + 1]; stride = nums[idx + 2]
    r_earth = nums[idx + 3]; r_roche = nums[idx + 4]
    gamma_pm = nums[idx + 5]; angle_deg = nums[idx + 6]; v_ratio_pm = nums[idx + 7]
    idx += 8

    mats = []
    masses = []
    total_mass = 0
    for _ in range(n):
        mats.append(nums[idx])
        m = nums[idx + 1]
        masses.append(m)
        total_mass += m
        idx += 2

    frames = []
    total_len = len(nums)
    while idx < total_len:
        fr = nums[idx]
        step = nums[idx + 1]
        ek = nums[idx + 2]
        ep = nums[idx + 3]
        lz = nums[idx + 4]
        tmax = nums[idx + 5]
        m_disk = nums[idx + 6]
        core_disk = nums[idx + 7]
        idx += 8
        pts = nums[idx : idx + n * 5]
        idx += n * 5
        frames.append({
            "frame": fr,
            "step": step,
            "ek": ek,
            "ep": ep,
            "lz": lz,
            "tmax": tmax,
            "m_disk": m_disk,
            "core_disk": core_disk,
            "pts": pts,
        })

    return {
        "meta": {
            "n": n,
            "steps": steps,
            "stride": stride,
            "r_earth": r_earth,
            "r_roche": r_roche,
            "gamma_pm": gamma_pm,
            "angle_deg": angle_deg,
            "v_ratio_pm": v_ratio_pm,
            "total_mass": total_mass,
        },
        "mats": mats,
        "masses": masses,
        "frames": frames,
    }


def sanitize_params(data: dict) -> dict:
    def clamp_int(key, default, lo, hi):
        try:
            v = int(round(float(data.get(key, default))))
        except Exception:
            v = default
        return max(lo, min(hi, v))

    return {
        "n_earth": clamp_int("n_earth", 132, 40, 260),
        "n_theia": clamp_int("n_theia", 48, 12, 180),
        "steps": clamp_int("steps", 110, 30, 220),
        "stride": clamp_int("stride", 2, 1, 6),
        "gamma_pm": clamp_int("gamma_pm", 140, 40, 500),
        "angle_deg": clamp_int("angle_deg", 45, 0, 75),
        "v_ratio_pm": clamp_int("v_ratio_pm", 1020, 700, 2200),
        "core_frac_pm": clamp_int("core_frac_pm", 325, 100, 600),
        "k_eos_silicate": clamp_int("k_eos_silicate", 26, 8, 80),
        "k_eos_iron": clamp_int("k_eos_iron", 46, 15, 120),
        "verify_rust": bool(data.get("verify_rust", True)),
    }


class SimHandler(http.server.SimpleHTTPRequestHandler):
    def __init__(self, *args, **kwargs):
        super().__init__(*args, directory=HERE, **kwargs)

    def log_message(self, format, *args):
        pass

    def do_POST(self):
        if self.path != "/api/simulate":
            self.send_error(404)
            return
        try:
            length = int(self.headers.get("Content-Length", "0"))
            raw_body = self.rfile.read(length).decode("utf-8") if length > 0 else "{}"
            req = json.loads(raw_body)
            p = sanitize_params(req)

            with open(KORA_SRC, "r", encoding="utf-8") as f:
                k_code = patch_params_kora(f.read(), p)
            k_run_src = os.path.join(BUILD_DIR, "live_sim.kora")
            k_run_exe = os.path.join(BUILD_DIR, "live_sim_kora.exe")
            with open(k_run_src, "w", encoding="utf-8") as f:
                f.write(k_code)

            t0 = time.perf_counter()
            kb = subprocess.run([KORA_EXE, "build", k_run_src, "-o", k_run_exe], capture_output=True, text=True)
            k_comp_ms = (time.perf_counter() - t0) * 1000.0
            if kb.returncode != 0:
                raise RuntimeError(f"Kora compile failed: {kb.stderr or kb.stdout}")

            k_out, k_run_ms, k_ram_mb = run_exe_measured(k_run_exe)
            k_size = os.path.getsize(k_run_exe)

            bench = {
                "kora": {
                    "compile_ms": round(k_comp_ms, 1),
                    "run_ms": round(k_run_ms, 2),
                    "ram_mb": round(k_ram_mb, 2),
                    "size_bytes": k_size,
                    "lines": len(k_out.splitlines()),
                },
                "rust": None,
                "exact_match": None,
            }

            if p["verify_rust"]:
                with open(RUST_SRC, "r", encoding="utf-8") as f:
                    r_code = patch_params_rust(f.read(), p)
                r_run_src = os.path.join(BUILD_DIR, "live_sim.rs")
                r_run_exe = os.path.join(BUILD_DIR, "live_sim_rust.exe")
                with open(r_run_src, "w", encoding="utf-8") as f:
                    f.write(r_code)

                t0 = time.perf_counter()
                rb = subprocess.run(["rustc", "-C", "opt-level=3", "-o", r_run_exe, r_run_src], capture_output=True, text=True)
                r_comp_ms = (time.perf_counter() - t0) * 1000.0
                if rb.returncode == 0:
                    r_out, r_run_ms, r_ram_mb = run_exe_measured(r_run_exe)
                    r_size = os.path.getsize(r_run_exe)
                    bench["rust"] = {
                        "compile_ms": round(r_comp_ms, 1),
                        "run_ms": round(r_run_ms, 2),
                        "ram_mb": round(r_ram_mb, 2),
                        "size_bytes": r_size,
                    }
                    bench["exact_match"] = (k_out == r_out)

            payload = parse_sim_output(k_out)
            payload["params"] = p
            payload["bench"] = bench
            resp = json.dumps(payload).encode("utf-8")

            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(resp)))
            self.end_headers()
            self.wfile.write(resp)
        except Exception as e:
            err = json.dumps({"error": str(e)}).encode("utf-8")
            self.send_response(500)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(err)))
            self.end_headers()
            self.wfile.write(err)


def main():
    port = 8765
    socketserver.TCPServer.allow_reuse_address = True
    with socketserver.TCPServer(("127.0.0.1", port), SimHandler) as httpd:
        print(f"Kora Planetary Impact Simulator running at http://127.0.0.1:{port}", flush=True)
        httpd.serve_forever()


if __name__ == "__main__":
    main()
