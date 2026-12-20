"""Tests du verificateur de types de Kora (`kora check` / `kora run` / `kora build`).

- Cas negatifs : le programme DOIT etre rejete avec le code d'erreur attendu
  (annotations, arguments, retours, concatenation, index, mutabilite).
- Cas positifs : le programme doit passer `kora check` et produire la meme sortie
  en natif et en VM.
"""
import os
import subprocess
import sys
import tempfile

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
KORA = next(
    (p for p in (
        os.path.join(ROOT, "kora", "target", "release", "kora.exe"),
        os.path.join(ROOT, "bin", "kora.exe"),
    ) if os.path.exists(p)),
    os.path.join(ROOT, "kora", "target", "release", "kora.exe"),
)

# (nom, code, code d'erreur attendu)
NEGATIVE = [
    ("let_annotation_mensonge", 'fn main() !io\n    let x: i64 = "bonjour"\n    print(x)\n', "E0303"),
    ("let_annotation_bool", "fn main() !io\n    let x: bool = 1\n    print(x)\n", "E0303"),
    ("assignation_incompatible", 'fn main() !io\n    let mut x = 1\n    x = "abc"\n    print(x)\n', "E0303"),
    ("vec_init_incompatible", 'fn main() !io\n    let a = vec[i64](3, "x")\n    print(a[0])\n', "E0303"),
    ("argument_str_pour_i64", 'fn f(x: i64) -> i64\n    return x + x\nfn main() !io\n    print(f("abc"))\n', "E0307"),
    ("argument_i64_pour_str", "fn g(s: str) -> i64\n    return str_len(s)\nfn main() !io\n    print(g(5))\n", "E0307"),
    ("retour_incompatible", 'fn f() -> i64\n    return "abc"\nfn main() !io\n    print(f())\n', "E0306"),
    ("retour_sans_valeur", "fn f() -> i64\n    return\nfn main() !io\n    print(f())\n", "E0306"),
    ("add_i64_str", 'fn main() !io\n    let x = 5 + "a"\n    print(x)\n', "E0304"),
    ("add_str_i64", 'fn main() !io\n    let x = "a" + 5\n    print(x)\n', "E0304"),
    ("sub_str", 'fn main() !io\n    print("a" - "b")\n', "E0304"),
    ("mul_str_str", 'fn main() !io\n    print("a" * "b")\n', "E0304"),
    ("bitand_str", 'fn main() !io\n    print("a" & 1)\n', "E0304"),
    ("index_str", 'fn main() !io\n    let a = vec[i64](3, 1)\n    print(a["x"])\n', "E0305"),
    ("index_float", "fn main() !io\n    let a = vec[i64](3, 1)\n    print(a[1.5])\n", "E0305"),
    ("index_assignment_str", 'fn main() !io\n    let mut a = vec[i64](3, 1)\n    a["x"] = 2\n    print(a[0])\n', "E0305"),
    ("vec_taille_str", 'fn main() !io\n    let a = vec[i64]("3", 1)\n    print(a[0])\n', "E0305"),
    ("tableau_non_mut", "fn main() !io\n    let a = vec[i64](3, 1)\n    a[0] = 10\n    print(a[0])\n", "E0201"),
    ("element_incompatible", 'fn main() !io\n    let mut a = vec[i64](3, 1)\n    a[0] = "x"\n    print(a[0])\n', "E0303"),
    ("retrecissement_f64_vers_i64", "fn main() !io\n    let x: i64 = 1.5\n    print(x)\n", "E0303"),
    ("argument_f64_pour_i64", "fn f(x: i64) -> i64\n    return x\nfn main() !io\n    print(f(2.5))\n", "E0307"),
    ("ffi_sans_effet", "fn main() !io\n    let p = mem_alloc(16)\n    print(p)\n", "E0315"),
    ("ffi_win_sans_effet", 'fn main() !io\n    print(win("GetTickCount"))\n', "E0315"),
    ("requires_non_bool", "fn f(n: i64) -> i64\n    requires n\n    return n\nfn main() !io\n    print(f(1))\n", "E0308"),
    ("requires_str", 'fn f(s: str) -> i64\n    requires s\n    return 1\nfn main() !io\n    print(f("a"))\n', "E0308"),
]

# (nom, code, sortie attendue)
POSITIVE = [
    ("widen_i64_vers_f64", "fn main() !io\n    let x: f64 = 1\n    print(x)\n", ["1.000000"]),
    ("concat_str", 'fn main() !io\n    let s = "a" + "b"\n    print(s + int_to_str(3))\n', ["ab3"]),
    ("repeat_str", 'fn main() !io\n    print("ab" * 3)\n', ["ababab"]),
    ("vec_mut_index", "fn main() !io\n    let mut a = vec[i64](3, 1)\n    a[1] = 10\n    print(a[1])\n", ["10"]),
    ("vec_f64_init_entier", "fn main() !io\n    let a = vec[f64](2, 0)\n    print(a[0])\n", ["0.000000"]),
    ("arg_numerique", "fn f(x: f64) -> f64\n    return x * 2.0\nfn main() !io\n    print(f(4))\n", ["8.000000"]),
    ("retour_i64_depuis_f64", "fn f() -> f64\n    return 3\nfn main() !io\n    print(f())\n", ["3.000000"]),
    ("assignation_i64_dans_f64", "fn main() !io\n    let mut x: f64 = 0\n    x = 2\n    print(x)\n", ["2.000000"]),
    ("cast_explicite_f64_vers_i64", "fn main() !io\n    let x = 2.9 as i64\n    print(x)\n", ["2"]),
    ("arg_entier_a_param_float_en_expression", "fn f(x: f64) -> f64\n    return x\nfn main() !io\n    let mut a = vec[f64](2, 0)\n    a[1] = 5\n    print(f(a[1]) + f(1))\n", ["6.000000"]),
    ("requires_bool_valide", "fn f(n: i64) -> i64\n    requires n > 0\n    return n * 2\nfn main() !io\n    print(f(4))\n", ["8"]),
]


def run(cmd, timeout=10):
    r = subprocess.run(cmd, capture_output=True, timeout=timeout)
    out = r.stdout.decode("utf-8", errors="replace").replace("\r\n", "\n")
    err = r.stderr.decode("utf-8", errors="replace").replace("\r\n", "\n")
    return r.returncode, out, err


def main():
    if not os.path.exists(KORA):
        print(f"kora.exe introuvable: {KORA}")
        return 1
    passed = 0
    failed = 0
    with tempfile.TemporaryDirectory() as d:
        for name, code, expected_code in NEGATIVE:
            src = os.path.join(d, f"{name}.kora")
            with open(src, "w", encoding="utf-8", newline="\n") as f:
                f.write(code)
            rc, out, err = run([KORA, "check", src])
            rc_run, out_run, err_run = run([KORA, "run", src])
            ok = rc == 1 and f"[error {expected_code}]" in err and rc_run == 1 and expected_code in err_run
            if ok:
                print(f"PASS negatif {name} ({expected_code})")
                passed += 1
            else:
                print(f"FAIL negatif {name}: attendu {expected_code}, check rc={rc} err={err.strip()[:160]!r} | run rc={rc_run}")
                failed += 1

        for name, code, expected in POSITIVE:
            src = os.path.join(d, f"{name}.kora")
            exe = os.path.join(d, f"{name}.exe")
            with open(src, "w", encoding="utf-8", newline="\n") as f:
                f.write(code)
            exp_text = "\n".join(expected)
            rc, out, err = run([KORA, "check", src])
            if rc != 0:
                print(f"FAIL positif {name}: check rc={rc} {err.strip()[:200]!r}")
                failed += 1
                continue
            rc_vm, out_vm, err_vm = run([KORA, "run", src])
            rc_b, out_b, err_b = run([KORA, "build", src, "-o", exe])
            if rc_b != 0:
                print(f"FAIL positif {name}: build rc={rc_b} {(err_b or out_b).strip()[:200]!r}")
                failed += 1
                continue
            rc_e, out_e, err_e = run([exe])
            ok = (
                rc_vm == 0 and out_vm.rstrip("\n") == exp_text
                and rc_e == 0 and out_e.rstrip("\n") == exp_text
            )
            if ok:
                print(f"PASS positif {name} (natif + vm)")
                passed += 1
            else:
                print(f"FAIL positif {name}: vm rc={rc_vm} out={out_vm.strip()!r} | natif rc={rc_e} out={out_e.strip()!r} | err={err_e.strip()[:120]!r}")
                failed += 1

    print(f"\nRésultat typage: {passed} PASS, {failed} FAIL")
    return 0 if failed == 0 else 1


if __name__ == "__main__":
    sys.exit(main())
