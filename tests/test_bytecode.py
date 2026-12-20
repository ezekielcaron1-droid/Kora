"""Tests de la VM a bytecode (`kora/src/bytecode.rs`, premier jet).

La VM a bytecode compile un sous-ensemble noyau (fonctions, let/assignations, if/while,
for i in a..b, break/continue/return, arithmetique et comparaisons i64/f64/f32/bool/str,
casts, appels de fonctions utilisateur, builtins purs, print) et s'efface (`None`) pour
tout le reste : l'interpreteur d'AST (`vm::Vm`) prend alors le relais.

Stdlib uniquement (aucune dependance). Verifie :
- le moteur choisi (`KORA_VM_TRACE=1` : `vm: bytecode (...)` ou `vm: ast (repli)`) ;
- les sorties de `kora run` sur les programmes du sous-ensemble ;
- la parite stricte bytecode / AST (meme code de retour, meme stdout) en forcant l'AST
  avec `KORA_NO_BYTECODE=1` ;
- les panics d'execution (rc 101, `Kora panic: ...`) : division par zero, modulo zero,
  index hors bornes, debordement de pile ;
- le repli correct sur l'AST : fast-paths (fib recursif, somme de boucle O(1)), consts,
  requires, match/enum, for-in, vec, closures, interpolation, generiques, defer, region,
  arg_*, random_*.
"""
import os
import subprocess
import sys
import tempfile
import time

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
KORA = next(
    (p for p in (
        os.environ.get("KORA_BIN"),
        os.path.join(ROOT, "kora", "target", "release", "kora.exe"),
        os.path.join(ROOT, "bin", "kora.exe"),
        os.path.join(ROOT, "kora", "target", "release", "kora"),
        os.path.join(ROOT, "bin", "kora"),
    ) if p and os.path.exists(p)),
    os.path.join(ROOT, "bin", "kora.exe"),
)

TIMEOUT = 30
results = {"pass": 0, "fail": 0}
failures = []


def check(name, cond, detail=""):
    if cond:
        results["pass"] += 1
        print(f"PASS {name:<34} | {detail}")
    else:
        results["fail"] += 1
        failures.append(name)
        print(f"FAIL {name:<34} | {detail}")


def run(args, env_extra=None, timeout=TIMEOUT):
    env = dict(os.environ)
    env.pop("KORA_VM_TRACE", None)
    env.pop("KORA_NO_BYTECODE", None)
    if env_extra:
        env.update(env_extra)
    r = subprocess.run([KORA] + list(args), capture_output=True, timeout=timeout, env=env)
    out = r.stdout.decode("utf-8", errors="replace").replace("\r\n", "\n")
    err = r.stderr.decode("utf-8", errors="replace").replace("\r\n", "\n")
    return r.returncode, out, err


def engine_from_err(err):
    if "vm: bytecode" in err:
        return "bytecode"
    if "vm: ast" in err:
        return "ast"
    return "?"


def write_src(d, name, code):
    src = os.path.join(d, name + ".kora")
    with open(src, "w", encoding="utf-8", newline="\n") as f:
        f.write(code)
    return src


def run_all_engines(d, name, code, extra_args=()):
    """(rc, out, err) avec trace, sans trace (bytecode si eligible), et AST forcee."""
    src = write_src(d, name, code)
    t = run(["run", src] + list(extra_args), {"KORA_VM_TRACE": "1"})
    b = run(["run", src] + list(extra_args))
    a = run(["run", src] + list(extra_args), {"KORA_NO_BYTECODE": "1"})
    return t, b, a


# --------------------------------------------------------------------- sous-ensemble noyau
# (nom, code, lignes attendues, moteur attendu)
CORE_CASES = [
    (
        "arith", "fn main() !io\n"
        "    print(-7 / 2)\n    print(-7 % 2)\n    print(7 / -2)\n    print(-7 / -2)\n"
        "    print(2 + 3 * 4 - 6 / 3)\n    print(1 << 10)\n    print(1024 >> 3)\n",
        ["-3", "-1", "-3", "3", "12", "1024", "128"], "bytecode",
    ),
    (
        "bool_courtcircuit", "fn main() !io\n"
        "    print(true and false)\n    print(true or false)\n    print(not false)\n"
        "    print(3 < 4)\n    print(3 and 4)\n    print(0 or 5)\n"
        "    print(0 and (1 / 0 == 0))\n    let x = 2\n"
        "    print(x == 2 and x != 3 or false)\n",
        ["0", "1", "1", "1", "1", "1", "0", "1"], "bytecode",
    ),
    (
        "floats_coercition", "fn main() !io\n"
        "    let x = 1.5\n    let y = 2.25\n    print(x + y)\n    print(x * y)\n"
        "    print((x + y) / 3.0)\n    print(1.0 / 4.0)\n    let mut z = 1.0\n    z = 2\n"
        "    print(z)\n    let w: f64 = 3\n    print(w)\n    print(w / 2)\n",
        ["3.750000", "3.375000", "1.250000", "0.250000", "2.000000", "3.000000", "1.500000"],
        "bytecode",
    ),
    (
        "casts", "fn main() !io\n"
        "    let x = 7\n    let y = x as f64\n    print(y / 2.0)\n    print(2.9 as i64)\n"
        "    print(0 as bool)\n    print(3.7 as f32)\n    print(true as i64)\n"
        "    print(true as f64)\n",
        ["3.500000", "2", "0", "3.700000", "1", "1.000000"], "bytecode",
    ),
    (
        "strings_ops", 'fn main() !io\n'
        '    let s = "abc" + "def"\n    print(s)\n    print(len(s))\n'
        '    print(str_upper(s))\n    print(str_char(s, 2))\n'
        '    let mut t = "ab"\n    t += "cd"\n    print(t)\n    print("ab" * 3)\n'
        '    print(str_slice(t, 1, 3))\n    print(str_cmp("a", "b") < 0)\n'
        '    print("bon" < "bonjour")\n    print("ab" == "ab")\n',
        ["abcdef", "6", "ABCDEF", "c", "abcd", "ababab", "bc", "1", "1", "1"], "bytecode",
    ),
    (
        "strings_builtins", 'fn main() !io\n'
        '    print("ab" * 4)\n    print(str_starts_with("bonjour", "bon"))\n'
        '    print(str_contains("bonjour", "jou"))\n    print(str_slice("bonjour", 2, 5))\n'
        '    print(str_to_int("1234") + 1)\n    print(str_find("bonjour", "jou"))\n'
        '    print(str_ends_with("bonjour", "our"))\n    print(str_lower("ABC"))\n'
        '    print(str_trim("  hi  "))\n    print(str_repeat("ab", 3))\n'
        '    print(str_code("A", 0))\n    print(str_from_code(66))\n    print(int_to_str(-45))\n'
        '    print(min(3, 7))\n    print(max(3, 7))\n    print(abs(-42))\n'
        '    print(min(1.5, 2.5))\n    print(min("b", "a"))\n    print(abs_f64(-1.25))\n'
        '    print(sqrt(16.0))\n    print(pow(2.0, 10.0))\n    print(floor(1.7))\n'
        '    print(ceil(1.2))\n    print(round(2.5))\n',
        ["abababab", "1", "1", "njo", "1235", "3", "1", "abc", "hi", "ababab", "65", "B",
         "-45", "3", "7", "42", "1.500000", "a", "1.250000", "4.000000", "1024.000000",
         "1.000000", "2.000000", "3.000000"],
        "bytecode",
    ),
    (
        "boucles_break_continue", "fn main() !io\n"
        "    let mut s = 0\n    for i in 0..20\n        if i % 2 == 0\n            continue\n"
        "        if i > 13\n            break\n        s += i\n    print(s)\n"
        "    let mut j = 0\n    while j < 10\n        j += 1\n        if j == 3\n            continue\n"
        "        if j == 8\n            break\n    print(j)\n",
        ["49", "8"], "bytecode",
    ),
    (
        "boucles_imbriquees", "fn main() !io\n"
        "    let mut total = 0\n    for i in 0..4\n        for j in 0..4\n"
        "            if j == 1\n                continue\n            if j == 3\n                break\n"
        "            total += i * 10 + j\n    print(total)\n"
        "    let k = 7\n    for k in 5..2\n        print(k)\n    print(k)\n"
        "    let m = 7\n    for m in 2..4\n        let x = m\n    print(m)\n",
        ["128", "7", "3"], "bytecode",
    ),
    (
        "fonctions_coercition", "fn add(a: i64, b: i64) -> i64\n    return a + b\n"
        "fn scale(x: f64, k: i64) -> f64\n    return x * k\n"
        "fn fact(n: i64) -> i64\n    if n <= 1\n        return 1\n    return n * fact(n - 1)\n"
        "fn main() !io\n    print(add(2, 3))\n    print(scale(1.5, 2))\n    print(fact(10))\n"
        "    print(scale(3, 2))\n",
        ["5", "3.000000", "3628800", "6.000000"], "bytecode",
    ),
    (
        "portee_plate", "fn main() !io\n"
        "    let x = 1\n    if x == 1\n        let x = 42\n        print(x)\n    print(x)\n"
        "    let mut n = 0\n    if true\n        let n = 5\n    else\n        let n = 9\n    print(n)\n",
        ["42", "42", "5"], "bytecode",
    ),
    (
        "ackermann", "fn ack(m: i64, n: i64) -> i64\n    if m == 0\n        return n + 1\n"
        "    if n == 0\n        return ack(m - 1, 1)\n    return ack(m - 1, ack(m, n - 1))\n"
        "fn main() !io\n    print(ack(2, 3))\n",
        ["9"], "bytecode",
    ),
    (
        "pgcd_while", "fn pgcd(a: i64, b: i64) -> i64\n    let mut x = a\n    let mut y = b\n"
        "    while y != 0\n        let t = x % y\n        x = y\n        y = t\n    return x\n"
        "fn main() !io\n    print(pgcd(1071, 462))\n    print(pgcd(17, 5))\n",
        ["21", "1"], "bytecode",
    ),
    (
        "print_unit", "fn main() !io\n    print(print(1))\n    print()\n",
        ["1", "unit", ""], "bytecode",
    ),
    (
        "appel_builtin_dans_fn", 'fn taille(s: str) -> i64\n    return len(str_upper(s))\n'
        'fn main() !io\n    print(taille("abc"))\n',
        ["3"], "bytecode",
    ),
]

# (nom, code, message de panic attendu)
PANIC_CASES = [
    ("panic_div_zero", "fn main() !io\n    let z = 0\n    print(10 / z)\n", "division par zero"),
    ("panic_mod_zero", "fn main() !io\n    print(10 % 0)\n", "division par zero"),
    ("panic_div_assign_zero", "fn main() !io\n    let mut x = 10\n    let z = 0\n    x /= z\n    print(x)\n", "division par zero"),
    ("panic_str_char_oob", 'fn main() !io\n    print(str_char("ab", 5))\n', "index hors bornes"),
    ("panic_str_code_oob", 'fn main() !io\n    print(str_code("ab", -1))\n', "index hors bornes"),
    ("panic_pile", "fn f(n: i64) -> i64\n    return f(n + 1)\nfn main() !io\n    print(f(0))\n",
     "debordement de pile (recursion trop profonde)"),
]

# (nom, code, lignes attendues) : hors sous-ensemble -> repli AST
FALLBACK_CASES = [
    (
        "repli_fib_fastpath",
        "fn fib(n: i64) -> i64\n    if n <= 1\n        return n\n    return fib(n - 1) + fib(n - 2)\n"
        "fn main() !io\n    print(fib(20))\n",
        ["6765"],
    ),
    (
        "repli_somme_o1",
        "fn main() !io\n    let mut s = 0\n    for i in 0..1000000000\n        s += i\n    print(s)\n",
        ["499999999500000000"],
    ),
    (
        "repli_const",
        "const N = 5\nfn main() !io\n    print(N)\n",
        ["5"],
    ),
    (
        "repli_requires",
        "fn fact(n: i64) -> i64\n    requires n >= 0\n    if n <= 1\n        return 1\n"
        "    return n * fact(n - 1)\nfn main() !io\n    print(fact(5))\n",
        ["120"],
    ),
    (
        "repli_match_enum",
        "enum E\n    A\n    B\nfn main() !io\n    let e = E.A\n    match e\n        E.A\n            print(1)\n"
        "        E.B\n            print(2)\n",
        ["1"],
    ),
    (
        "repli_forin_vec",
        "fn main() !io\n    let a = vec[i64](3, 2)\n    let mut s = 0\n    for x in a\n        s += x\n    print(s)\n",
        ["6"],
    ),
    (
        "repli_closure",
        "fn main() !io\n    let f = |x| x * 2\n    print(f(21))\n",
        ["42"],
    ),
    (
        "repli_interpolation",
        'fn main() !io\n    let x = 5\n    print("x={x}")\n',
        ["x=5"],
    ),
    (
        "repli_generique",
        "fn id[T](x: T) -> T\n    return x\nfn main() !io\n    print(id(42))\n",
        ["42"],
    ),
    (
        "repli_defer",
        'fn greet() -> i64 !io\n    defer print("fin")\n    print("corps")\n    return 7\n'
        "fn main() !io\n    print(greet())\n",
        ["corps", "fin", "7"],
    ),
    (
        "repli_region",
        "fn main() !io\n    region r1\n        let x = 1\n        print(x)\n",
        ["1"],
    ),
    (
        "repli_arg_count",
        "fn main() !io\n    print(arg_count())\n",
        ["1"],
    ),
    (
        "repli_random",
        "fn main() !io\n    random_seed(1)\n    let a = random_int(0, 100)\n    print(a >= 0)\n",
        ["1"],
    ),
    (
        "repli_programme_mixte",
        "fn carre(x: i64) -> i64\n    return x * x\n"
        "fn main() !io\n    let mut a = vec[i64](4, 0)\n    for i in 0..4\n        a[i] = carre(i)\n"
        "    let mut s = 0\n    for x in a\n        s += x\n    print(s)\n",
        ["14"],
    ),
]


def section_core(d):
    for name, code, expected, engine in CORE_CASES:
        t, b, a = run_all_engines(d, name, code)
        rc_t, out_t, err_t = t
        eng = engine_from_err(err_t)
        check(name + ":moteur", eng == engine, f"moteur={eng} attendu={engine}")
        check(
            name + ":sortie",
            rc_t == 0 and out_t == "\n".join(expected) + "\n",
            f"rc={rc_t} out={out_t[:70]!r}",
        )
        check(
            name + ":parite_ast",
            (b[0], b[1]) == (a[0], a[1]) == (rc_t, out_t),
            f"bytecode rc={b[0]} ast rc={a[0]}",
        )


def section_panics(d):
    for name, code, msg in PANIC_CASES:
        t, b, a = run_all_engines(d, name, code)
        rc_t, out_t, err_t = t
        eng = engine_from_err(err_t)
        check(name + ":moteur", eng == "bytecode", f"moteur={eng}")
        check(
            name + ":panic",
            rc_t == 101 and out_t == "Kora panic: " + msg + "\n",
            f"rc={rc_t} out={out_t[:80]!r}",
        )
        check(
            name + ":parite_ast",
            (b[0], b[1]) == (a[0], a[1]) == (rc_t, out_t),
            f"bytecode rc={b[0]} ast rc={a[0]}",
        )


def section_fallback(d):
    for name, code, expected in FALLBACK_CASES:
        t, b, a = run_all_engines(d, name, code)
        rc_t, out_t, err_t = t
        eng = engine_from_err(err_t)
        check(name + ":moteur", eng == "ast", f"moteur={eng}")
        check(
            name + ":sortie",
            rc_t == 0 and out_t == "\n".join(expected) + "\n",
            f"rc={rc_t} out={out_t[:70]!r}",
        )
        check(name + ":parite_ast", (b[0], b[1]) == (a[0], a[1]) == (rc_t, out_t), f"rc={b[0]}/{a[0]}")


def section_divers(d):
    # 1) La trace est sur stderr et ne pollue pas stdout ; elle indique le compte d'instructions.
    src = write_src(d, "trace", "fn f(x: i64) -> i64\n    return x + 1\nfn main() !io\n    print(f(41))\n")
    rc, out, err = run(["run", src], {"KORA_VM_TRACE": "1"})
    line = next((l for l in err.splitlines() if "vm:" in l), "")
    check("trace_stderr", rc == 0 and out == "42\n" and "[kora] vm: bytecode" in line, f"err={line!r}")
    check("trace_compte", "2 fonction(s)" in line and "instruction(s)" in line, f"err={line!r}")
    rc2, out2, err2 = run(["run", src])
    check("sans_trace", rc2 == 0 and out2 == "42\n" and err2 == "", f"err={err2!r}")

    # 2) KORA_NO_BYTECODE force l'AST meme sur un programme eligible.
    rc3, out3, err3 = run(["run", src], {"KORA_NO_BYTECODE": "1", "KORA_VM_TRACE": "1"})
    check(
        "no_bytecode_force_ast",
        rc3 == 0 and out3 == "42\n" and engine_from_err(err3) == "ast",
        f"moteur={engine_from_err(err3)}",
    )

    # 3) Arguments CLI : un programme noyau sans arg_* reste en bytecode et les ignore ;
    #    un programme avec arg_count() retombe sur l'AST et voit les arguments.
    rc4, out4, err4 = run(["run", src, "a", "b"], {"KORA_VM_TRACE": "1"})
    check(
        "args_ignores_bytecode",
        rc4 == 0 and out4 == "42\n" and engine_from_err(err4) == "bytecode",
        f"rc={rc4} moteur={engine_from_err(err4)}",
    )
    src_arg = write_src(d, "argc", "fn main() !io\n    print(arg_count())\n    print(arg_str(1))\n")
    rc5, out5, err5 = run(["run", src_arg, "bonjour"], {"KORA_VM_TRACE": "1"})
    check(
        "args_ast",
        rc5 == 0 and out5 == "2\nbonjour\n" and engine_from_err(err5) == "ast",
        f"rc={rc5} out={out5!r} moteur={engine_from_err(err5)}",
    )

    # 4) La somme O(1) reste instantanee (fast-path AST, pas de boucle bytecode sur 1e9 tours).
    src_sum = write_src(
        d, "somme", "fn main() !io\n    let mut s = 0\n    for i in 0..1000000000\n        s += i\n    print(s)\n"
    )
    t0 = time.time()
    rc6, out6, err6 = run(["run", src_sum], {"KORA_VM_TRACE": "1"}, timeout=10)
    dt = time.time() - t0
    check(
        "somme_o1_rapide",
        rc6 == 0 and out6 == "499999999500000000\n" and engine_from_err(err6) == "ast" and dt < 5.0,
        f"rc={rc6} dt={dt:.2f}s",
    )

    # 5) Erreur semantique : inchangee (kora run passe par le meme `sema::check`).
    src_bad = write_src(d, "bad", "fn main() !io\n    print(1 / )\n")
    rc7, out7, err7 = run(["run", src_bad])
    check("erreur_syntaxe", rc7 == 1 and out7 == "" and "Expression attendue" in err7, f"rc={rc7}")

    # 6) Les constantes de chaines sont bien clones (pas de partage mutable) :
    #    deux variables issues de la meme chaine litterale restent independantes.
    src_str = write_src(
        d, "strs",
        'fn main() !io\n    let mut a = "x"\n    let mut b = "x"\n    a += "1"\n    b += "2"\n    print(a + b)\n',
    )
    rc8, out8, err8 = run(["run", src_str], {"KORA_VM_TRACE": "1"})
    check(
        "chaines_independantes",
        rc8 == 0 and out8 == "x1x2\n" and engine_from_err(err8) == "bytecode",
        f"rc={rc8} out={out8!r}",
    )


def main():
    d = tempfile.mkdtemp(prefix="kora_bytecode_")
    print("=== VM a bytecode : sous-ensemble noyau")
    section_core(d)
    print("=== VM a bytecode : panics")
    section_panics(d)
    print("=== VM a bytecode : repli sur l'interpreteur d'AST")
    section_fallback(d)
    print("=== VM a bytecode : divers")
    section_divers(d)
    print()
    print(f"Resultat bytecode: {results['pass']} PASS, {results['fail']} FAIL")
    if failures:
        print("ECHECS: " + ", ".join(failures))
    sys.exit(1 if results["fail"] else 0)


if __name__ == "__main__":
    main()
