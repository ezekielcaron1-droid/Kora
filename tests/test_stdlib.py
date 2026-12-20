"""Tests de la stdlib etendue (VM uniquement) :

Lot 1 : path_join, path_basename, path_dirname, path_ext, random_seed, random_int,
        random_f64 (xorshift64*), unix_ms, json_escape, format_f64.
Lot 2 : collections (map_*, set_*, queue_*), JSON plat (json_valid, json_has,
        json_get_str, json_get_int), reseau TCP client (net_connect, net_send,
        net_recv, net_close, serveur loopback local).

Stdlib uniquement (aucune dependance). Verifie :
- les sorties de `kora run` (sequence du PRNG recalculee independamment en Python) ;
- les erreurs de type (`kora check` : E0301 arite, E0307 argument) ;
- l'effet `!io` requis (E0312) pour random_int / random_f64 / unix_ms / net_*, et son
  absence pour les builtins purs ;
- le refus explicite du backend natif (`kora build` PE32+ et ELF) pour ces builtins.
"""
import os
import socket
import subprocess
import sys
import tempfile
import threading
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
    # --- lot 2 : collections, JSON, reseau ---
    ("map_set_cle_str", 'fn main() !io\n    let m = map_new()\n    map_set(m, 5, 1)\n', "E0307"),
    ("map_get_arite", 'fn main() !io\n    let m = map_new()\n    print(map_get(m))\n', "E0301"),
    ("map_key_at_index", 'fn main() !io\n    let m = map_new()\n    print(map_key_at(m, "a"))\n', "E0307"),
    ("set_has_cle_str", 'fn main() !io\n    let s = set_new()\n    print(set_has(s, 5))\n', "E0307"),
    ("set_len_arite", 'fn main() !io\n    let s = set_new()\n    print(set_len(s, 1))\n', "E0301"),
    ("queue_len_arite", 'fn main() !io\n    let q = queue_new()\n    print(queue_len())\n', "E0301"),
    ("json_valid_type", "fn main() !io\n    print(json_valid(1))\n", "E0307"),
    ("json_get_str_arite", 'fn main() !io\n    print(json_get_str("x", "k"))\n', "E0301"),
    ("json_get_int_cle", 'fn main() !io\n    print(json_get_int("x", 5))\n', "E0307"),
    ("json_has_arite", 'fn main() !io\n    print(json_has("x", "k", true))\n', "E0301"),
    ("net_connect_port", 'fn main() !io\n    print(net_connect("h", "p"))\n', "E0307"),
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
        ("net_connect", 'fn fetch() -> i64\n    return net_connect("127.0.0.1", 1)\n\nfn main() !io\n    print(fetch())\n'),
        ("net_send", 'fn push(h: i64)\n    net_send(h, "x")\n\nfn main() !io\n    push(1)\n    print(1)\n'),
        ("net_recv", "fn pull(h: i64)\n    let r = net_recv(h, 10)\n\nfn main() !io\n    pull(1)\n    print(1)\n"),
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


# --------------------------------------------------------------------- lot 2 : collections
def section_collections(d):
    check_out(
        d, "map_basic",
        "fn main() !io\n"
        "    let m = map_new()\n"
        "    map_set(m, \"b\", 2)\n"
        "    map_set(m, \"a\", 1)\n"
        "    map_set(m, \"b\", 20)\n"
        "    print(map_len(m))\n"
        "    print(map_has(m, \"a\"))\n"
        "    print(map_get(m, \"b\"))\n"
        "    print(map_get(m, \"zz\"))\n"
        "    print(map_delete(m, \"a\"))\n"
        "    print(map_delete(m, \"a\"))\n"
        "    for i in 0..map_len(m)\n"
        "        print(map_key_at(m, i))\n",
        ["2", "1", "20", "0", "1", "0", "b"],
    )
    # Cles triees (BTreeMap) : ordre deterministe ; map_key_at hors bornes -> "".
    check_out(
        d, "map_keys_sorted",
        "fn main() !io\n"
        "    let m = map_new()\n"
        "    map_set(m, \"z\", \"last\")\n"
        "    map_set(m, \"a\", \"first\")\n"
        "    map_set(m, \"m\", \"mid\")\n"
        "    for i in 0..3\n"
        "        print(map_key_at(m, i))\n"
        "    print(map_get(m, \"z\"))\n"
        "    print(map_key_at(m, 9) + \"|\")\n",
        ["a", "m", "z", "last", "|"],
    )
    # La map est partagee par reference entre fonctions (Rc<RefCell<..>>).
    check_out(
        d, "map_shared_ref",
        "fn put(m: str, k: str, v: i64)\n"
        "    map_set(m, k, v)\n\n"
        "fn main() !io\n"
        "    let m = map_new()\n"
        "    put(m, \"x\", 10)\n"
        "    put(m, \"y\", 20)\n"
        "    print(map_get(m, \"x\") + map_get(m, \"y\"))\n"
        "    print(map_get(m, \"x\"))\n",
        ["30", "10"],
    )
    check_out(
        d, "set_basic",
        "fn main() !io\n"
        "    let s = set_new()\n"
        "    print(set_add(s, \"x\"))\n"
        "    print(set_add(s, \"x\"))\n"
        "    set_add(s, \"a\")\n"
        "    print(set_len(s))\n"
        "    print(set_at(s, 0))\n"
        "    print(set_has(s, \"x\"))\n"
        "    print(set_remove(s, \"x\"))\n"
        "    print(set_len(s))\n",
        ["1", "0", "2", "a", "1", "1", "1"],
    )
    check_out(
        d, "set_sorted",
        "fn main() !io\n"
        "    let s = set_new()\n"
        "    set_add(s, \"pear\")\n"
        "    set_add(s, \"apple\")\n"
        "    set_add(s, \"melon\")\n"
        "    set_add(s, \"apple\")\n"
        "    print(set_len(s))\n"
        "    for i in 0..set_len(s)\n"
        "        print(set_at(s, i))\n"
        "    print(set_at(s, 5) + \"|\")\n",
        ["3", "apple", "melon", "pear", "|"],
    )
    check_out(
        d, "queue_basic",
        "fn main() !io\n"
        "    let q = queue_new()\n"
        "    queue_push(q, 10)\n"
        "    queue_push(q, 20)\n"
        "    print(queue_len(q))\n"
        "    print(queue_peek(q))\n"
        "    print(queue_pop(q))\n"
        "    print(queue_pop(q))\n"
        "    print(queue_len(q))\n"
        "    print(queue_pop(q))\n",
        ["2", "10", "10", "20", "0", "unit"],
    )
    check_out(
        d, "queue_mixed_ref",
        "fn fill(q: str, v: i64)\n"
        "    queue_push(q, v)\n\n"
        "fn main() !io\n"
        "    let q = queue_new()\n"
        "    fill(q, 1)\n"
        "    fill(q, 2)\n"
        "    fill(q, 3)\n"
        "    queue_push(q, \"end\")\n"
        "    for i in 0..4\n"
        "        print(queue_pop(q))\n"
        "    print(queue_len(q))\n",
        ["1", "2", "3", "end", "0"],
    )


# --------------------------------------------------------------------- lot 2 : JSON plat
def section_json(d):
    check_out(
        d, "json_valid",
        "fn main() !io\n"
        "    print(json_valid(\"1\"))\n"
        "    print(json_valid(\"-2.5e3\"))\n"
        "    print(json_valid(\"\\\"s\\\"\"))\n"
        "    print(json_valid(\"[1, 2, 3]\"))\n"
        "    print(json_valid(\"true\"))\n"
        "    print(json_valid(\"null\"))\n"
        "    print(json_valid(\"{{}}\"))\n"
        "    print(json_valid(\"[]\"))\n"
        "    print(json_valid(\"x\"))\n"
        "    print(json_valid(\"tru\"))\n"
        "    print(json_valid(\"{{\\\"a\\\": 1,}}\"))\n"
        "    print(json_valid(\"[1,]\"))\n"
        "    print(json_valid(\"\\\"a\\nb\\\"\"))\n",
        ["1", "1", "1", "1", "1", "1", "1", "1", "0", "0", "0", "0", "0"],
    )
    check_out(
        d, "json_members",
        "fn main() !io\n"
        "    let j = \"{{\\\"name\\\": \\\"kora\\\", \\\"count\\\": 42, \\\"pi\\\": 3.25, \\\"ok\\\": true, \\\"tags\\\": [1, 2], \\\"esc\\\": \\\"a\\\\nb\\\", \\\"nested\\\": {{\\\"k\\\": 1}}, \\\"nil\\\": null}}\"\n"
        "    print(json_has(j, \"count\"))\n"
        "    print(json_has(j, \"missing\"))\n"
        "    print(json_get_str(j, \"name\", false))\n"
        "    print(json_get_str(j, \"count\", false))\n"
        "    print(json_get_str(j, \"pi\", false))\n"
        "    print(json_get_str(j, \"ok\", false))\n"
        "    print(json_get_str(j, \"nil\", false))\n"
        "    print(json_get_str(j, \"tags\", false))\n"
        "    print(json_get_str(j, \"nested\", true))\n"
        "    print(json_get_str(j, \"esc\", false))\n"
        "    print(json_get_str(j, \"esc\", true))\n"
        "    print(json_get_int(j, \"count\"))\n"
        "    print(json_get_int(j, \"pi\"))\n"
        "    print(json_get_int(j, \"name\"))\n"
        "    print(json_get_int(j, \"missing\"))\n"
        "    print(json_get_str(j, \"missing\", false) + \"|\")\n",
        ["1", "0", "kora", "42", "3.25", "true", "null", "[1, 2]", "{\"k\": 1}",
         "a", "b", "\"a\\nb\"", "42", "3", "0", "0", "|"],
    )
    # Echappement Unicode \uXXXX (et paire de substitution) decode par json_get_str.
    check_out(
        d, "json_unicode",
        "fn main() !io\n"
        "    let j = \"{{\\\"u\\\": \\\"caf\\\\u00e9\\\", \\\"e\\\": \\\"\\\\ud83d\\\\ude00\\\"}}\"\n"
        "    print(json_get_str(j, \"u\", false))\n"
        "    print(json_get_str(j, \"u\", true))\n"
        "    print(json_valid(j))\n",
        ["caf\u00e9", "\"caf\\u00e9\"", "1"],
    )
    # json_escape + json_get_str : aller-retour d'une chaine avec guillemets, antislash, saut de ligne.
    check_out(
        d, "json_roundtrip",
        "fn main() !io\n"
        "    let raw = \"a\\\"b\\\\c\\nd\"\n"
        "    let j = \"{{\\\"k\\\": \\\"\" + json_escape(raw) + \"\\\"}}\"\n"
        "    print(json_valid(j))\n"
        "    print(json_get_str(j, \"k\", false) == raw)\n"
        "    print(json_get_str(j, \"k\", false))\n",
        ["1", "1", "a\"b\\c", "d"],
    )
    # Objet invalide ou non-objet : json_has / get renvoient 0 / "" sans paniquer.
    check_out(
        d, "json_invalid_lookup",
        "fn main() !io\n"
        "    print(json_has(\"[1, 2]\", \"a\"))\n"
        "    print(json_get_int(\"{{bad}}\", \"a\"))\n"
        "    print(json_has(\"{{}}\", \"a\"))\n"
        "    print(json_get_str(\"\", \"a\", false) + \"|\")\n",
        ["0", "0", "0", "|"],
    )


# --------------------------------------------------------------------- lot 2 : reseau TCP
def _tcp_server(handler):
    """Ouvre un serveur TCP loopback ephemeres ; `handler(conn)` dans un thread."""
    srv = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
    srv.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    srv.bind(("127.0.0.1", 0))
    srv.listen(1)
    port = srv.getsockname()[1]
    state = {}

    def serve():
        try:
            srv.settimeout(15)
            conn, _ = srv.accept()
            conn.settimeout(10)
            state["got"] = handler(conn)
            conn.close()
        except Exception as ex:  # noqa: BLE001
            state["err"] = repr(ex)
        finally:
            srv.close()

    t = threading.Thread(target=serve)
    t.daemon = True
    t.start()
    return port, t, state


def section_net(d):
    # 1) ping/pong + poignee invalide.
    def h1(conn):
        data = b""
        while len(data) < 4:
            chunk = conn.recv(16)
            if not chunk:
                break
            data += chunk
        conn.sendall(b"pong")
        return data

    port, t, state = _tcp_server(h1)
    check_out(
        d, "net_ping_pong",
        "fn main() !io\n"
        f"    let h = net_connect(\"127.0.0.1\", {port})\n"
        "    print(h > 0)\n"
        "    print(net_send(h, \"ping\"))\n"
        "    print(net_recv(h, 64))\n"
        "    net_close(h)\n"
        "    print(net_send(h, \"x\"))\n"
        "    print(net_recv(h, 10) + \"|\")\n",
        ["1", "4", "pong", "-1", "|"],
    )
    t.join(timeout=15)
    check("net_ping_pong_serveur", state.get("got") == b"ping", f"serveur a recu {state.get('got')!r} {state.get('err', '')}")

    # 2) Lecture en boucle jusqu'a EOF (recv par petits blocs).
    def h2(conn):
        conn.sendall(b"abc")
        return b""

    port, t, state = _tcp_server(h2)
    check_out(
        d, "net_recv_until_eof",
        "fn main() !io\n"
        f"    let h = net_connect(\"127.0.0.1\", {port})\n"
        "    let mut got = \"\"\n"
        "    let mut r = net_recv(h, 2)\n"
        "    while r != \"\"\n"
        "        got = got + r\n"
        "        r = net_recv(h, 2)\n"
        "    print(got)\n"
        "    net_close(h)\n",
        ["abc"],
    )
    t.join(timeout=15)

    # 3) Echecs deterministes : poignee inconnue, port invalide, hote vide.
    check_out(
        d, "net_invalid",
        "fn main() !io\n"
        "    print(net_send(999, \"x\"))\n"
        "    print(net_recv(999, 10) + \"|\")\n"
        "    net_close(999)\n"
        "    print(net_connect(\"127.0.0.1\", 0))\n"
        "    print(net_connect(\"\", 80))\n"
        "    print(1)\n",
        ["-1", "|", "0", "0", "1"],
    )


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


def _use_stmt(stmt):
    """Programme ou `stmt` (appel d'un builtin lot 2) est la seule instruction a compiler."""
    return f"fn probe(m: str)\n    let x = {stmt}\n\nfn main() !io\n    probe(\"x\")\n    print(1)\n"


LOT2_REFUSED = [
    ("map_new", "fn main() !io\n    let m = map_new()\n    print(map_len(m))\n"),
    ("map_set", _use_stmt('map_set(m, "k", 1)').replace("let x = map_set", "map_set")),
    ("map_get", _use_stmt('map_get(m, "k")')),
    ("map_has", _use_stmt('map_has(m, "k")')),
    ("map_delete", _use_stmt('map_delete(m, "k")')),
    ("map_len", _use_stmt("map_len(m)")),
    ("map_key_at", _use_stmt("map_key_at(m, 0)")),
    ("set_new", "fn main() !io\n    let s = set_new()\n    print(set_len(s))\n"),
    ("set_add", _use_stmt('set_add(m, "x")')),
    ("set_has", _use_stmt('set_has(m, "x")')),
    ("set_remove", _use_stmt('set_remove(m, "x")')),
    ("set_len", _use_stmt("set_len(m)")),
    ("set_at", _use_stmt("set_at(m, 0)")),
    ("queue_new", "fn main() !io\n    let q = queue_new()\n    print(queue_len(q))\n"),
    ("queue_push", _use_stmt("queue_push(m, 1)").replace("let x = queue_push", "queue_push")),
    ("queue_pop", _use_stmt("queue_pop(m)")),
    ("queue_peek", _use_stmt("queue_peek(m)")),
    ("queue_len", _use_stmt("queue_len(m)")),
    ("json_valid", 'fn main() !io\n    print(json_valid("x"))\n'),
    ("json_has", 'fn main() !io\n    print(json_has("x", "k"))\n'),
    ("json_get_str", 'fn main() !io\n    print(json_get_str("x", "k", false))\n'),
    ("json_get_int", 'fn main() !io\n    print(json_get_int("x", "k"))\n'),
    ("net_connect", 'fn go() !io\n    let h = net_connect("127.0.0.1", 1)\n\nfn main() !io\n    go()\n    print(1)\n'),
    ("net_send", 'fn go(h: i64) !io\n    net_send(h, "x")\n\nfn main() !io\n    go(1)\n    print(1)\n'),
    ("net_recv", "fn go(h: i64) !io\n    let r = net_recv(h, 10)\n\nfn main() !io\n    go(1)\n    print(1)\n"),
    ("net_close", "fn go(h: i64) !io\n    net_close(h)\n\nfn main() !io\n    go(1)\n    print(1)\n"),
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
    # Lot 2 : collections, JSON plat, reseau.
    for name, code in LOT2_REFUSED:
        src = _write(d, "nat2_" + name, code)
        out_bin = os.path.join(d, "nat2_" + name + ".bin")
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
        section_collections(d)
        section_json(d)
        section_net(d)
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
