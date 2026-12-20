import os
import subprocess
import tempfile

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
# Localise le compilateur : build local (cargo) d'abord, sinon binaire precompile dans bin/
KORA = next(
    (p for p in (
        os.path.join(ROOT, "kora", "target", "release", "kora.exe"),
        os.path.join(ROOT, "bin", "kora.exe"),
    ) if os.path.exists(p)),
    os.path.join(ROOT, "kora", "target", "release", "kora.exe"),
)


def run_kora_build_and_exec(name, code):
    with tempfile.TemporaryDirectory() as d:
        src = os.path.join(d, f"{name}.kora")
        exe = os.path.join(d, f"{name}.exe")
        with open(src, "w", encoding="utf-8") as f:
            f.write(code)
        b = subprocess.run([KORA, "build", src, "-o", exe], capture_output=True, text=True)
        if b.returncode != 0:
            return "BUILD_REJECTED", b.returncode, (b.stderr or b.stdout).strip()
        try:
            r = subprocess.run([exe], capture_output=True, text=True, timeout=5)
            return "EXECUTED", r.returncode, (r.stdout + r.stderr).strip()
        except subprocess.TimeoutExpired:
            return "TIMEOUT", -1, "timeout"


def run_fuzz_check(name, raw_bytes):
    with tempfile.TemporaryDirectory() as d:
        src = os.path.join(d, f"{name}.kora")
        with open(src, "wb") as f:
            f.write(raw_bytes)
        try:
            r = subprocess.run([KORA, "check", src, "--json"], capture_output=True, timeout=5)
            err = r.stderr.decode(errors="ignore")
            out = r.stdout.decode(errors="ignore")
            panicked = "panicked at" in err or "thread 'main'" in err
            return ("PANIC" if panicked else "CLEAN"), r.returncode, (out + err).strip()[:120]
        except subprocess.TimeoutExpired:
            return "TIMEOUT", -1, "timeout"


def main():
    print("=== AUDIT CYBERSECURITE RUNTIME (Kora native PE32+) ===")
    sec_tests = [
        ("S1_oob_read_pos", "fn main() !io\n    let a = vec[i64](10, 42)\n    print(a[9999999])\n"),
        ("S2_oob_read_neg", "fn main() !io\n    let a = vec[i64](10, 42)\n    print(a[-1])\n"),
        ("S3_oob_write_pos", "fn main() !io\n    let mut a = vec[i64](10, 0)\n    a[9999999] = 1337\n    print(1)\n"),
        ("S4_oob_write_neg", "fn main() !io\n    let mut a = vec[i64](10, 0)\n    a[-1] = 1337\n    print(1)\n"),
        ("S5_div_by_zero", "fn main() !io\n    let x = 10\n    let y = 0\n    print(x / y)\n"),
        ("S6_mod_by_zero", "fn main() !io\n    let x = 10\n    let y = 0\n    print(x % y)\n"),
        ("S7_neg_alloc", "fn main() !io\n    let a = vec[i64](-5, 0)\n    print(a[0])\n"),
        ("S8_huge_alloc", "fn main() !io\n    let a = vec[i64](999999999999, 0)\n    print(a[0])\n"),
        ("S9_effect_bypass", "fn sneaky()\n    print(1)\nfn main() !io\n    sneaky()\n"),
    ]
    for name, code in sec_tests:
        status, rc, msg = run_kora_build_and_exec(name, code)
        print(f"  {name:<18} | {status:<14} | rc={rc:<12} | {msg.splitlines()[0] if msg else ''}")

    print("\n=== FUZZING COMPILATEUR (`kora check --json`) ===")
    fuzz_cases = [
        ("F1_empty", b""),
        ("F2_null_bytes", b"\x00\x00\x00fn main()\x00"),
        ("F3_unterm_str", b'fn main() !io\n    print("oops\n'),
        ("F4_huge_int", b"fn main() !io\n    let x = " + b"9" * 400 + b"\n"),
        ("F5_deep_parens", b"fn main() !io\n    let x = " + b"(" * 200 + b"1" + b")" * 200 + b"\n"),
        ("F6_bad_indent", b"fn main() !io\n    let x = 1\n  let y = 2\n"),
        ("F7_bad_utf8", b"fn main() !io\n    # \xff\xfe\xfd\n    print(1)\n"),
    ]
    for name, data in fuzz_cases:
        status, rc, msg = run_fuzz_check(name, data)
        print(f"  {name:<18} | {status:<8} | rc={rc:<4} | {msg.splitlines()[0] if msg else ''}")


if __name__ == "__main__":
    main()
