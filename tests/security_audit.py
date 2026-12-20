"""Audit securite runtime de Kora : parite natif (PE32+) / VM (`kora run`) + fuzzing.

Chaque attaque memoire/arithmetique doit produire, sur les DEUX backends, le meme
message `Kora panic: ...` et le meme code de sortie 101. Toute divergence est un echec.
"""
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


def run_kora_vm(name, code):
    with tempfile.TemporaryDirectory() as d:
        src = os.path.join(d, f"{name}.kora")
        with open(src, "w", encoding="utf-8") as f:
            f.write(code)
        try:
            r = subprocess.run([KORA, "run", src], capture_output=True, text=True, timeout=10)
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
    failures = []

    print("=== AUDIT SECURITE RUNTIME : NATIF (PE32+) vs VM (kora run) ===")
    # (nom, code, message panic attendu identique sur les deux backends)
    sec_tests = [
        ("S1_oob_read_pos", "fn main() !io\n    let a = vec[i64](10, 42)\n    print(a[9999999])\n", "index hors bornes"),
        ("S2_oob_read_neg", "fn main() !io\n    let a = vec[i64](10, 42)\n    print(a[-1])\n", "index hors bornes"),
        ("S3_oob_write_pos", "fn main() !io\n    let mut a = vec[i64](10, 0)\n    a[9999999] = 1337\n    print(1)\n", "index hors bornes"),
        ("S4_oob_write_neg", "fn main() !io\n    let mut a = vec[i64](10, 0)\n    a[-1] = 1337\n    print(1)\n", "index hors bornes"),
        ("S5_div_by_zero", "fn main() !io\n    let x = 10\n    let y = 0\n    print(x / y)\n", "division par zero"),
        ("S6_mod_by_zero", "fn main() !io\n    let x = 10\n    let y = 0\n    print(x % y)\n", "division par zero"),
        ("S7_neg_alloc", "fn main() !io\n    let a = vec[i64](-5, 0)\n    print(a[0])\n", "allocation invalide"),
        ("S8_huge_alloc", "fn main() !io\n    let a = vec[i64](999999999999, 0)\n    print(a[0])\n", "allocation invalide"),
        ("S10_vec_param_oob", "fn get(v: vec[i64], i: i64) -> i64\n    return v[i]\nfn main() !io\n    let a = vec[i64](5, 3)\n    print(get(a, 7))\n", "index hors bornes"),
        ("S11_vec_param_neg", "fn get(v: vec[i64], i: i64) -> i64\n    return v[i]\nfn main() !io\n    let a = vec[i64](5, 3)\n    print(get(a, -1))\n", "index hors bornes"),
        ("S12_requires", "fn half(n: i64) -> i64\n    requires n >= 0\n    return n / 2\nfn main() !io\n    print(half(10))\n    print(half(-3))\n", "precondition non respectee (requires)"),
    ]
    for name, code, panic in sec_tests:
        expected = f"Kora panic: {panic}"
        n_status, n_rc, n_msg = run_kora_build_and_exec(name, code)
        v_status, v_rc, v_msg = run_kora_vm(name, code)
        n_ok = n_status == "EXECUTED" and n_rc == 101 and expected in n_msg
        v_ok = v_status == "EXECUTED" and v_rc == 101 and expected in v_msg
        verdict = "PASS" if (n_ok and v_ok) else "FAIL"
        if verdict == "FAIL":
            failures.append(name)
        n_first = n_msg.splitlines()[0] if n_msg else ""
        v_first = v_msg.splitlines()[0] if v_msg else ""
        print(f"  {verdict} {name:<18} | natif rc={n_rc:<10} {n_first}")
        print(f"       {'':<18} | vm    rc={v_rc:<10} {v_first}")

    # S9 : contournement d'effet -> rejet a la compilation (natif ET VM)
    s9 = "fn sneaky()\n    print(1)\nfn main() !io\n    sneaky()\n"
    n_status, n_rc, n_msg = run_kora_build_and_exec("S9_effect_bypass", s9)
    v_status, v_rc, v_msg = run_kora_vm("S9_effect_bypass", s9)
    s9_ok = (
        n_status == "BUILD_REJECTED" and n_rc == 1 and "E0312" in n_msg
        and v_status == "EXECUTED" and v_rc == 1 and "E0312" in v_msg
    )
    if not s9_ok:
        failures.append("S9_effect_bypass")
    print(f"  {'PASS' if s9_ok else 'FAIL'} S9_effect_bypass   | build natif rejete rc={n_rc} | vm rejetee rc={v_rc}")

    # S13 : FFI sans effet `!ffi` -> rejet a la compilation (natif ET VM)
    ffi_bad = "fn main() !io\n    let p = mem_alloc(16)\n    print(p)\n"
    n_status, n_rc, n_msg = run_kora_build_and_exec("S13_ffi_effect", ffi_bad)
    v_status, v_rc, v_msg = run_kora_vm("S13_ffi_effect", ffi_bad)
    s13_ok = (
        n_status == "BUILD_REJECTED" and n_rc == 1 and "E0315" in n_msg
        and v_status == "EXECUTED" and v_rc == 1 and "E0315" in v_msg
    )
    if not s13_ok:
        failures.append("S13_ffi_effect")
    print(f"  {'PASS' if s13_ok else 'FAIL'} S13_ffi_effect     | build natif rejete rc={n_rc} | vm rejetee rc={v_rc}")

    print("\n=== PARITE DE VALEURS (natif == VM, rc=0) ===")
    parity_tests = [
        ("P1_min_div", "fn main() !io\n    let x = -9223372036854775807 - 1\n    let y = -1\n    print(x / y)\n    print(x % y)\n", "-9223372036854775808\n0"),
        ("P2_divassign_neg", "fn main() !io\n    let mut x = 100\n    let y = 7\n    x /= y\n    print(x)\n", "14"),
        ("P3_overflow_wrap", "fn main() !io\n    let a = 9223372036854775807\n    print(a + 1)\n    let b = -9223372036854775807 - 1\n    print(b - 1)\n", "-9223372036854775808\n9223372036854775807"),
        ("P4_requires_ok", "fn half(n: i64) -> i64\n    requires n >= 0\n    return n / 2\nfn main() !io\n    print(half(10))\n", "5"),
        ("P5_requires_rec_ok", "fn f(n: i64) -> i64\n    requires n >= 0\n    if n <= 1\n        return n\n    return f(n - 1) + f(n - 2)\nfn main() !io\n    print(f(10))\n", "55"),
        ("P6_vec_param_ok", "fn get(v: vec[i64], i: i64) -> i64\n    return v[i]\nfn main() !io\n    let a = vec[i64](5, 3)\n    print(get(a, 4))\n    print(a.len)\n", "3\n5"),
        ("P7_vec_param_len_loop", "fn sum(v: vec[i64]) -> i64\n    let mut s = 0\n    let mut i = 0\n    while i < v.len\n        s += v[i]\n        i += 1\n    return s\nfn main() !io\n    let a = vec[i64](5, 3)\n    print(sum(a))\n", "15"),
        ("P8_region", "fn work() !io\n    region scratch\n        let a = vec[i64](100, 7)\n        print(a[5])\n    print(1)\nfn main() !io\n    work()\n    work()\n", "7\n1\n7\n1"),
    ]
    for name, code, expected in parity_tests:
        n_status, n_rc, n_msg = run_kora_build_and_exec(name, code)
        v_status, v_rc, v_msg = run_kora_vm(name, code)
        n_out = n_msg.replace("\r\n", "\n").strip()
        v_out = v_msg.replace("\r\n", "\n").strip()
        ok = (
            n_status == "EXECUTED" and v_status == "EXECUTED"
            and n_rc == 0 and v_rc == 0
            and n_out == expected and v_out == expected
        )
        if not ok:
            failures.append(name)
        print(f"  {'PASS' if ok else 'FAIL'} {name:<22} | natif rc={n_rc} {n_out.splitlines()[0] if n_out else ''} | vm rc={v_rc} {v_out.splitlines()[0] if v_out else ''}")

    print("\n=== RECURSION PROFONDE (VM) ===")
    deep = "fn f(n: i64) -> i64\n    if n <= 0\n        return 0\n    return 1 + f(n - 1)\nfn main() !io\n    print(f(200000))\n"
    v_status, v_rc, v_msg = run_kora_vm("R1_deep", deep)
    r1_ok = v_status == "EXECUTED" and v_rc == 101 and "Kora panic: debordement de pile" in v_msg
    if not r1_ok:
        failures.append("R1_deep_recursion")
    print(f"  {'PASS' if r1_ok else 'FAIL'} R1_deep_recursion  | vm rc={v_rc} {v_msg.splitlines()[0] if v_msg else ''}")
    ok_deep = "fn f(n: i64) -> i64\n    if n <= 0\n        return 0\n    return 1 + f(n - 1)\nfn main() !io\n    print(f(5000))\n"
    v_status, v_rc, v_msg = run_kora_vm("R2_deep_ok", ok_deep)
    r2_ok = v_status == "EXECUTED" and v_rc == 0 and v_msg.strip() == "5000"
    if not r2_ok:
        failures.append("R2_recursion_5000")
    print(f"  {'PASS' if r2_ok else 'FAIL'} R2_recursion_5000  | vm rc={v_rc} {v_msg.splitlines()[0] if v_msg else ''}")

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
        if status != "CLEAN":
            failures.append(name)
        print(f"  {'PASS' if status == 'CLEAN' else 'FAIL'} {name:<18} | {status:<8} | rc={rc:<4} | {msg.splitlines()[0] if msg else ''}")

    print(f"\nAudit securite : {'TOUT EST PASS' if not failures else 'ECHECS : ' + ', '.join(failures)}")
    return 0 if not failures else 1


if __name__ == "__main__":
    raise SystemExit(main())
