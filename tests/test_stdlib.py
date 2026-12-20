"""Tests de la stdlib etendue (lot 1, VM uniquement) :

    path_join, path_basename, path_dirname, path_ext,
    random_seed, random_int, random_f64 (xorshift64*),
    unix_ms, json_escape, format_f64.

Stdlib uniquement (aucune dependance). Verifie :
- les sorties de `kora run` (sequence du PRNG recalculee independamment en Python) ;
- les erreurs de type (`kora check` : E0301 arite, E0307 argument) ;
- l'effet `!io` requis (E0312) pour random_int / random_f64 / unix_ms, et son absence
  pour les builtins purs (chemins, json_escape, format_f64, random_seed) ;
- le refus explicite du backend natif (`kora build` PE32+ et ELF) pour ces builtins.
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
        print(f"PASS {name:<28} | {detail}")
    else:
        results["fail"] += 1
        failures.append(name)
        print(f"FAIL {name:<28} | {detail}")


def run(args, timeout=TIMEOUT):
    r = subprocess.run([KORA] + list(args), capture_output=True, timeout=timeout)
    out = r.stdout.decode("utf-8", errors="replace").replace("\r\n", "\n")
    err = r.stderr.decode("utf-8", errors="replace").replace("\r\n", "\n")
    return r.returncode, out, err


# --------------------------------------------------------------------- PRNG de reference
# xorshift64* identique a la VM : etat = seed ^ 0x9E37_79B9_7F4A_7C15 (jamais 0).
MASK64 = (1 << 64) - 1
PRNG_MULT = 0x2545F4914F6CDD1D
PRNG_SEED_XOR = 0x9E3779B97F4A7C15


def seed_state(seed):
    st = (seed & MASK64) ^ PRNG_SEED_XOR
    if st == 0:
        st = PRNG_MULT
    return st


def next_random(state):
    x = state
    x ^= x >> 12
    x ^= (x << 25) & MASK64
    x ^= x >> 27
    x &= MASK64
    return x, (x * PRNG_MULT) & MASK64


def ref_random_int(state, lo, hi):
    if hi <= lo:
        return state, lo
    state, r = next_random(state)
    return state, lo + ((r * (hi - lo)) >> 64)


def ref_random_f64(state):
    state, r = next_random(state)
    return state, (r >> 11) / float(1 << 53)


def run_src(d, name, code):
    src = os.path.join(d, name + ".kora")
    with open(src, "w", encoding="utf-8", newline="\n") as f:
        f.write(code)
    return run(["run", src])


def check_out(d, name, code, expected_lines):
    rc, out, err = run_src(d, name, code)
    expected = "\n".join(expected_lines)
    # Comparaison exacte (y compris les lignes vides finales de `print("")`).
    ok = rc == 0 and out == expected + "\n"
    detail = f"rc={rc} out={out[:90]!r} attendu={expected[:90]!r}" if not ok else f"{len(expected_lines)} ligne(s)"
    if rc != 0:
        detail += f" err={err.strip()[:120]!r}"
    check(name, ok, detail)


# --------------------------------------------------------------------- chemins
def section_paths(d):
    check_out(
        d, "path_join",
        'fn main() !io\n'
        '    print(path_join("/a/b/", "c.txt"))\n'
        '    print(path_join("/a/b", "/abs"))\n'
        '    print(path_join("a", ""))\n'
        '    print(path_join("", "x"))\n'
        '    print(path_join("/", "x"))\n'
        '    print(path_join("a/b", "c/d"))\n',
        ["/a/b/c.txt", "/abs", "a", "x", "/x", "a/b/c/d"],
    )
    check_out(
        d, "path_basename",
        'fn main() !io\n'
        '    print(path_basename("/a/b/c.txt"))\n'
        '    print(path_basename("/a/b/"))\n'
        '    print(path_basename("x"))\n'
        '    print(path_basename("/"))\n',
        ["c.txt", "b", "x", ""],
    )
    check_out(
        d, "path_dirname",
        'fn main() !io\n'
        '    print(path_dirname("/a/b/c.txt"))\n'
        '    print(path_dirname("a.txt"))\n'
        '    print(path_dirname("/a"))\n'
        '    print(path_dirname("/"))\n'
        '    print(path_dirname("/a/b/"))\n'
        '    print(path_dirname(""))\n',
        ["/a/b", ".", "/", "/", "/a", "."],
    )
    check_out(
        d, "path_ext",
        'fn main() !io\n'
        '    print(path_ext("archive.tar.gz"))\n'
        '    print(path_ext("img.PNG"))\n'
        '    print(path_ext(".bashrc"))\n'
        '    print(path_ext("noext"))\n'
        '    print(path_ext("a.b/c"))\n'
        '    print(path_ext("/dir.d/file"))\n',
        ["gz", "PNG", "", "", "", ""],
    )


# --------------------------------------------------------------------- hasard
def section_random(d):
    # Sequence de random_int(0, 1000) pour plusieurs graines (dont negative et 0).
    seeds = [0, 42, -1, 123456789]
    lines = ["fn main() !io"]
    expected = []
    for s in seeds:
        st = seed_state(s)
        lines.append(f"    random_seed({s})")
        for _ in range(8):
            st, v = ref_random_int(st, 0, 1000)
            lines.append("    print(random_int(0, 1000))")
            expected.append(str(v))
    check_out(d, "random_int_sequence", "\n".join(lines) + "\n", expected)

    # Valeurs par defaut (sans random_seed) : graine initiale fixe = etat de la graine 0.
    st = seed_state(0)
    default_vals = []
    for _ in range(3):
        st, v = ref_random_int(st, 0, 1000000)
        default_vals.append(str(v))
    check_out(
        d, "random_default_seed",
        "fn main() !io\n"
        "    print(random_int(0, 1000000))\n"
        "    print(random_int(0, 1000000))\n"
        "    print(random_int(0, 1000000))\n",
        default_vals,
    )

    # Bornes : 500 tirages dans [-5, 5[, plages degenerees.
    check_out(
        d, "random_int_bounds",
        "fn main() !io\n"
        "    random_seed(123)\n"
        "    let mut ok = 1\n"
        "    for i in 0..500\n"
        "        let v = random_int(-5, 5)\n"
        "        if v < -5 or v >= 5\n"
        "            ok = 0\n"
        "    print(ok)\n"
        "    print(random_int(5, 5))\n"
        "    print(random_int(10, 3))\n"
        "    print(random_int(0, 1))\n",
        ["1", "5", "10", "0"],
    )

    # random_f64 : [0, 1[, valeurs figees pour la graine 7.
    st = seed_state(7)
    st, a = ref_random_f64(st)
    st, b = ref_random_f64(st)
    check_out(
        d, "random_f64_seed7",
        "fn main() !io\n"
        "    random_seed(7)\n"
        "    let a = random_f64()\n"
        "    let b = random_f64()\n"
        "    print(format_f64(a, 6))\n"
        "    print(format_f64(b, 6))\n"
        "    print(a >= 0.0 and a < 1.0 and b >= 0.0 and b < 1.0)\n",
        [f"{a:.6f}", f"{b:.6f}", "1"],
    )

    # Reproductibilite : meme graine -> meme sequence ; graines differentes -> sequences differentes.
    st42 = seed_state(42)
    st43 = seed_state(43)
    v42, v43 = [], []
    for _ in range(6):
        st42, x = ref_random_int(st42, 0, 1000000)
        st43, y = ref_random_int(st43, 0, 1000000)
        v42.append(str(x))
        v43.append(str(y))
    prog = ["fn main() !io", "    random_seed(42)"]
    prog += ["    print(random_int(0, 1000000))"] * 6
    prog += ["    random_seed(42)"]
    prog += ["    print(random_int(0, 1000000))"] * 6
    prog += ["    random_seed(43)"]
    prog += ["    print(random_int(0, 1000000))"] * 6
    rc, out, err = run_src(d, "random_reproducible", "\n".join(prog) + "\n")
    got = out.rstrip("\n").split("\n") if rc == 0 else []
    ok = rc == 0 and got == v42 + v42 + v43 and v42 != v43
    check("random_reproducible", ok, f"rc={rc} identiques={got[:6] == got[6:12] if len(got) == 18 else None}")

    # random_seed est pur (utilisable dans une fonction sans !io).
    rc, out, err = run(["check", _write(d, "seed_pure", "fn reseed(n: i64)\n    random_seed(n)\n\nfn main() !io\n    reseed(1)\n    print(1)\n")])
    check("random_seed_pure", rc == 0, f"rc={rc} err={err.strip()[:100]!r}")


def _write(d, name, code):
    src = os.path.join(d, name + ".kora")
    with open(src, "w", encoding="utf-8", newline="\n") as f:
        f.write(code)
    return src


# --------------------------------------------------------------------- temps, JSON, formatage
def section_misc(d):
    before = int(time.time() * 1000)
    rc, out, err = run_src(d, "unix_ms", "fn main() !io\n    print(unix_ms())\n")
    after = int(time.time() * 1000)
    try:
        t = int(out.strip())
    except ValueError:
        t = -1
    ok = rc == 0 and before - 5000 <= t <= after + 5000
    check("unix_ms_range", ok, f"t={t} attendu dans [{before - 5000}, {after + 5000}]")

    check_out(
        d, "json_escape",
        'fn main() !io\n'
        '    print(json_escape("a\\"b\\\\c\\nd\\te"))\n'
        '    print(json_escape("simple"))\n'
        '    print(json_escape("x\\0y"))\n'
        '    print(json_escape("caf\u00e9"))\n',
        ['a\\"b\\\\c\\nd\\te', "simple", "x\\u0000y", "caf\u00e9"],
    )

    check_out(
        d, "format_f64",
        "fn main() !io\n"
        "    print(format_f64(3.14159, 2))\n"
        "    print(format_f64(2.0, 0))\n"
        "    print(format_f64(1.5, 4))\n"
        "    print(format_f64(0.0, 2))\n"
        "    print(format_f64(123.456, 1))\n"
        "    print(format_f64(1.0, -3))\n"
        "    print(format_f64(1.0, 25))\n"
        "    print(format_f64(7, 3))\n",
        ["3.14", "2", "1.5000", "0.00", "123.5", "1", "1." + "0" * 17, "7.000"],
    )

    # Tous les builtins dans un programme bien type : `kora check` accepte.
    src = _write(
        d, "all_ok",
        'fn helper() -> str\n'
        '    return path_join(path_dirname("/a/b"), path_ext("x.txt"))\n\n'
        'fn main() !io\n'
        '    random_seed(1)\n'
        '    print(helper())\n'
        '    print(path_basename("/a/b/c.txt"))\n'
        '    print(random_int(0, 10))\n'
        '    print(random_f64())\n'
        '    print(unix_ms())\n'
        '    print(json_escape("a\\"b"))\n'
        '    print(format_f64(2.5, 1))\n',
    )
    rc, out, err = run(["check", src])
    check("check_all_builtins", rc == 0, f"rc={rc} err={err.strip()[:100]!r}")


# --------------------------------------------------------------------- typage et effets
NEGATIVE = [
    ("path_join_arite", 'fn main() !io\n    print(path_join("a"))\n', "E0301"),
    ("path_join_types", "fn main() !io\n    print(path_join(1, 2))\n", "E0307"),
    ("path_ext_type", "fn main() !io\n    print(path_ext(5))\n", "E0307"),
    ("random_seed_type", 'fn main() !io\n    random_seed("x")\n', "E0307"),
    ("random_int_types", 'fn main() !io\n    print(random_int("a", 3))\n', "E0307"),
    ("random_int_arite", "fn main() !io\n    print(random_int(0))\n", "E0301"),
    ("unix_ms_arite", "fn main() !io\n    print(unix_ms(1))\n", "E0301"),
    ("json_escape_type", "fn main() !io\n    print(json_escape(5))\n", "E0307"),
    ("format_f64_type", 'fn main() !io\n    print(format_f64("x", 2))\n', "E0307"),
    ("format_f64_decimales", "fn main() !io\n    print(format_f64(1.0, 2.5))\n", "E0307"),
    ("format_f64_arite", "fn main() !io\n    print(format_f64(1.0))\n", "E0301"),
]


def section_typecheck(d):
    for name, code, expected_code in NEGATIVE:
        src = _write(d, "neg_" + name, code)
        rc_c, _, err_c = run(["check", src])
        rc_r, _, err_r = run(["run", src])
        ok = rc_c == 1 and f"[error {expected_code}]" in err_c and rc_r == 1 and expected_code in err_r
        detail = f"{expected_code} check={rc_c} run={rc_r}"
        if not ok:
            detail += f" err={err_c.strip()[:140]!r}"
        check("type_" + name, ok, detail)

    # E0312 : appel de builtin !io hors d'une fonction !io.
    io_cases = [
        ("random_int", "fn roll() -> i64\n    return random_int(0, 6)\n\nfn main() !io\n    print(roll())\n"),
        ("random_f64", "fn frac() -> f64\n    return random_f64()\n\nfn main() !io\n    print(frac())\n"),
        ("unix_ms", "fn stamp() -> i64\n    return unix_ms()\n\nfn main() !io\n    print(stamp())\n"),
    ]
    for name, code in io_cases:
        src = _write(d, "io_" + name, code)
        rc_c, _, err_c = run(["check", src])
        ok = rc_c == 1 and "[error E0312]" in err_c and name in err_c
        check("effet_io_" + name, ok, f"rc={rc_c} err={err_c.strip()[:110]!r}")

    src = _write(d, "io_const", "const START = unix_ms()\n\nfn main() !io\n    print(START)\n")
    rc_c, _, err_c = run(["check", src])
    ok = rc_c == 1 and "[error E0312]" in err_c and "const START" in err_c
    check("effet_io_const", ok, f"rc={rc_c} err={err_c.strip()[:110]!r}")

    # Les builtins purs ne declenchent pas E0312.
    src = _write(
        d, "pure_ok",
        'fn clean() -> str\n'
        '    random_seed(1)\n'
        '    return path_basename(path_join("a", "b")) + json_escape("x") + format_f64(1.0, 1)\n\n'
        'fn main() !io\n'
        '    print(clean())\n',
    )
    rc_c, _, err_c = run(["check", src])
    check("effet_pur_absent", rc_c == 0, f"rc={rc_c} err={err_c.strip()[:110]!r}")


# --------------------------------------------------------------------- refus natif
NATIVE_REFUSED = [
    ("path_join", 'fn main() !io\n    print(path_join("a", "b"))\n'),
    ("path_basename", 'fn main() !io\n    print(path_basename("a/b"))\n'),
    ("path_dirname", 'fn main() !io\n    print(path_dirname("a/b"))\n'),
    ("path_ext", 'fn main() !io\n    print(path_ext("a.txt"))\n'),
    ("random_seed", "fn main() !io\n    random_seed(1)\n    print(1)\n"),
    ("random_int", "fn main() !io\n    print(random_int(0, 10))\n"),
    ("random_f64", "fn main() !io\n    print(random_f64())\n"),
    ("unix_ms", "fn main() !io\n    print(unix_ms())\n"),
    ("json_escape", 'fn main() !io\n    print(json_escape("a"))\n'),
    ("format_f64", "fn main() !io\n    print(format_f64(1.5, 2))\n"),
]


def section_native_refusal(d):
    for name, code in NATIVE_REFUSED:
        src = _write(d, "nat_" + name, code)
        out_bin = os.path.join(d, "nat_" + name + ".bin")
        rc, out, err = run(["build", src, "-o", out_bin])
        msg = out + err
        ok = (
            rc != 0
            and "non supporte par le backend natif" in msg
            and f"`{name}`" in msg
            and "kora run" in msg
            and not os.path.exists(out_bin)
        )
        check("natif_refus_" + name, ok, f"rc={rc} msg={msg.strip()[:90]!r}")
    # Meme refus pour la cible Linux (ELF).
    src = _write(d, "nat_elf", 'fn main() !io\n    print(path_join("a", "b"))\n')
    rc, out, err = run(["build", src, "--target", "linux", "-o", os.path.join(d, "nat_elf.bin")])
    msg = out + err
    ok = rc != 0 and "non supporte par le backend natif" in msg and "`path_join`" in msg
    check("natif_refus_elf", ok, f"rc={rc} msg={msg.strip()[:90]!r}")


def main():
    if not os.path.exists(KORA):
        print(f"kora introuvable: {KORA}")
        return 1
    print(f"Compilateur : {KORA}")
    with tempfile.TemporaryDirectory() as d:
        section_paths(d)
        section_random(d)
        section_misc(d)
        section_typecheck(d)
        section_native_refusal(d)
    c = results
    print(f"\nResultat stdlib: {c['pass']} PASS, {c['fail']} FAIL")
    if failures:
        print("ECHECS:", ", ".join(failures))
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
