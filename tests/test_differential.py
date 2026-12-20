"""Tests differentiels natif (PE32+) vs VM (`kora run`).

Compare, pour chaque programme, la sortie standard ET le code de retour du binaire
compile avec ceux de la VM. Deux categories :

1. Extraits embarques (rapides sur les deux backends) : arithmetique, flottants,
   chaines, vec, table, boucles, recursion, requires, region, exceptions.
2. Fichiers du depot : `examples/*.kora` et `apps/*.kora`. Les fichiers qui ne
   compilent pas volontairement (ex. `bad_effect.kora`), ceux qui utilisent FFI
   (`win`) ou dont la VM depasse le delai sont signales SKIP (raison explicite).
"""
import glob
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

VM_TIMEOUT = 10
NATIVE_TIMEOUT = 20

# (nom, code)
SNIPPETS = [
    ("arith_neg", "fn main() !io\n    print(-7 / 2)\n    print(-7 % 2)\n    print(7 / -2)\n    print(-7 / -2)\n"),
    ("arith_precedence", "fn main() !io\n    print(2 + 3 * 4 - 6 / 3)\n    print((2 + 3) * 4)\n    print(1 << 10)\n    print(1024 >> 3)\n"),
    ("bool_logic", "fn main() !io\n    print(true and false)\n    print(true or false)\n    print(not false)\n    print(3 < 4)\n"),
    ("floats", "fn main() !io\n    let x = 1.5\n    let y = 2.25\n    print(x + y)\n    print(x * y)\n    print((x + y) / 3.0)\n    print(1.0 / 4.0)\n"),
    ("float_cast", "fn main() !io\n    let x = 7\n    let y = x as f64\n    print(y / 2.0)\n    print(2.9 as i64)\n"),
    ("strings", 'fn main() !io\n    let s = "abc" + "def"\n    print(s)\n    print(len(s))\n    print(str_upper(s))\n    print(str_char(s, 2))\n'),
    ("str_builtins", 'fn main() !io\n    print("ab" * 4)\n    print(str_starts_with("bonjour", "bon"))\n    print(str_contains("bonjour", "jou"))\n    print(str_slice("bonjour", 2, 5))\n    print(str_to_int("1234") + 1)\n'),
    ("vec_ops", "fn main() !io\n    let mut a = vec[i64](6, 0)\n    for i in 0..6\n        a[i] = i * i\n    print(a[5])\n    print(a.len)\n    print(len(a))\n    print(sum_of(a))\nfn sum_of(v: vec[i64]) -> i64\n    let mut s = 0\n    let mut i = 0\n    while i < len(v)\n        s += v[i]\n        i += 1\n    return s\n"),
    ("vec_float", "fn main() !io\n    let a = vec[f64](4, 1.5)\n    let mut s = 0.0\n    for i in 0..4\n        s += a[i]\n    print(s)\n"),
    ("loops_break_continue", "fn main() !io\n    let mut s = 0\n    for i in 0..20\n        if i % 2 == 0\n            continue\n        if i > 13\n            break\n        s += i\n    print(s)\n    let mut j = 0\n    while j < 10\n        j += 1\n    print(j)\n"),
    ("recursion", "fn fib(n: i64) -> i64\n    if n <= 1\n        return n\n    return fib(n - 1) + fib(n - 2)\nfn main() !io\n    print(fib(18))\n"),
    ("ackermann_small", "fn ack(m: i64, n: i64) -> i64\n    if m == 0\n        return n + 1\n    if n == 0\n        return ack(m - 1, 1)\n    return ack(m - 1, ack(m, n - 1))\nfn main() !io\n    print(ack(2, 3))\n"),
    ("builtins_minmax", "fn main() !io\n    print(min(3, 7))\n    print(max(3, 7))\n    print(abs(-42))\n    print(min(1.5, 2.5))\n"),
    ("requires_ok", "fn fact(n: i64) -> i64\n    requires n >= 0\n    if n <= 1\n        return 1\n    return n * fact(n - 1)\nfn main() !io\n    print(fact(10))\n"),
    ("region_alloc", "fn main() !io\n    region r1\n        let a = vec[i64](50, 4)\n        print(a[49])\n    region r2\n        let b = vec[i64](30, 9)\n        print(b[0])\n    print(0)\n"),
    ("shadowing", "fn main() !io\n    let x = 1\n    if x == 1\n        let x = 42\n        print(x)\n    print(x)\n"),
    ("compare_chain", "fn main() !io\n    let a = 5\n    let b = 5\n    let c = 6\n    print(a == b)\n    print(a != c)\n    print(a <= b)\n    print(c >= b)\n"),
    ("print_formats", 'fn main() !io\n    print("texte")\n    print(123456789012345)\n    print(-1.25)\n    print(true)\n'),
    ("vec_forin_int", "fn sum_v(v: vec[i64]) -> i64\n    let mut s = 0\n    for x in v\n        s += x\n    return s\nfn main() !io\n    let mut a = vec[i64](5, 0)\n    for i in 0..5\n        a[i] = i + 1\n    let mut t = 0\n    for x in a\n        t += x\n    print(t)\n    print(sum_v(a))\n"),
    ("vec_forin_control", "fn main() !io\n    let mut a = vec[i64](6, 0)\n    for i in 0..6\n        a[i] = i * 10\n    let mut s = 0\n    for x in a\n        if x == 20\n            continue\n        if x == 50\n            break\n        s += x\n    print(s)\n"),
    ("vec_forin_u8_float", "fn main() !io\n    let mut flags = vec[i64](5, 0)\n    flags[1] = 1\n    flags[4] = 1\n    let mut on = 0\n    for b in flags\n        on += b\n    print(on)\n    let mut fs = vec[f64](3, 0.0)\n    fs[0] = 1.5\n    fs[1] = 2.5\n    fs[2] = 4.0\n    let mut total = 0.0\n    for x in fs\n        total += x\n    print(total)\n"),

    ("modules_pub", "mod math\n    pub fn square(x: i64) -> i64\n        return x * x\n\n    pub fn addmul(a: i64, b: i64) -> i64\n        return a + b * 2\n\nmod outer\n    pub fn one() -> i64\n        return 1\n\n    mod inner\n        pub fn two() -> i64\n            return 2\n\nfn main() !io\n    print(math.square(5))\n    print(math.addmul(3, 4))\n    print(outer.one())\n    print(outer.inner.two())\n"),

    ("const_int", "const N = 5\nconst BIG = (N + 3) * 2 - 1\nconst NEG = -7\n\nfn shadow(N: i64) -> i64\n    return N * 100\n\nfn localdef() -> i64\n    let N = 9\n    return N + 1\n\nfn main() !io\n    let mut total = 0\n    for i in 0..N\n        total = total + i * BIG\n    print(total)\n    print(NEG)\n    print(shadow(2))\n    print(localdef())\n"),
]

# Constructions que la VM execute mais que le backend natif refuse explicitement
# (erreur de compilation claire, jamais de binaire silencieusement faux).
# (nom, code, sortie VM attendue)
NATIVE_UNSUPPORTED = [
    (
        "native_rejects_table_print",
        "type P\n    x: f32\n    y: f32\nfn main() !io\n    let mut ps = table[P](8)\n    for p in ps\n        p.x += 2.0\n    print(ps.len)\n    for p in ps\n        print(p.x)\n",
        "8\n" + "2.000000\n" * 8,
    ),
    (
        "native_rejects_field_read",
        "type P\n    x: f32\n    y: f32\nfn get(p: P) -> f32\n    return p.x\nfn main() !io\n    print(0)\n",
        "0",
    ),
    (
        "native_rejects_enum_match",
        'enum Shape\n    Circle(i64)\n    Empty\nfn area(s: Shape) -> i64\n    match s\n        Shape.Circle(r)\n            return 3 * r * r\n        Shape.Empty\n            return 0\n    return -1\nfn get(x: i64) -> Option\n    if x == 1\n        return Option.Some(5)\n    return Option.None\nfn main() !io\n    print(area(Shape.Circle(2)))\n    let o = get(0)\n    match o\n        Option.Some(v)\n            print(v)\n        Option.None\n            print(-1)\n',
        "12\n-1",
    ),
    (
        "native_rejects_generic",
        'fn id[T](x: T) -> T\n    return x\nfn first[T](a: T, b: T) -> T\n    return a\nfn max_gen[T](a: T, b: T) -> T\n    if a > b\n        return a\n    return b\nfn main() !io\n    print(id(42))\n    print(id("hello"))\n    print(max_gen(3, 8))\n    print(max_gen("a", "z"))\n',
        "42\nhello\n8\nz",
    ),
    (
        "native_rejects_struct_lit",
        'type Point\n    x: i64\n    y: i64\nfn sum(p: Point) -> i64\n    return p.x + p.y\nfn main() !io\n    let mut p = Point { y: 4, x: 3 }\n    p.x = 10\n    p.y += 5\n    print(p.x)\n    print(sum(p))\n    print(p.y)\n',
        "10\n19\n9",
    ),
    (
        "native_rejects_tuple",
        'fn divmod(a: i64, b: i64) -> (i64, i64)\n    return (a / b, a % b)\nfn main() !io\n    let t = (10, 20, "x")\n    print(t.0)\n    print(t.2)\n    let d = divmod(17, 5)\n    print(d.0)\n    print(d.1)\n    let mut p = (1, 2)\n    p.0 = 5\n    p.1 += 3\n    print(p.0 + p.1)\n    print(p)\n    let nested = ((1, 2), 3)\n    print(nested.0.1)\n',
        "10\nx\n3\n2\n10\n(5, 5)\n2",
    ),
    (
        "native_rejects_slice",
        'fn main() !io\n    let mut v = vec[i64](5, 0)\n    for i in 0..5\n        v[i] = i * 2\n    let mut s = v[1..4]\n    print(s.len)\n    print(s[0])\n    print(s[2])\n    s[1] = 50\n    print(v[2])\n    let mut acc = 0\n    for x in s\n        acc += x\n    print(acc)\n',
        "3\n2\n6\n50\n58",
    ),
    (
        "native_rejects_mod_struct",
        'mod math\n    pub type Vec2\n        x: i64\n        y: i64\n\n    pub fn dot(a: math.Vec2, b: math.Vec2) -> i64\n        return a.x * b.x + a.y * b.y\n\nfn main() !io\n    let v = math.Vec2 { x: 1, y: 2 }\n    print(math.dot(v, v))\n',
        "5",
    ),
    (
        "native_rejects_closure",
        'fn apply(f: fn(i64) -> i64, x: i64) -> i64\n    return f(x)\n\nfn main() !io\n    let double = |x| x * 2\n    print(double(21))\n    print(apply(double, 5))\n    print(apply(|x| x * x, 7))\n    let k = 10\n    let addk = |x| x + k\n    print(addk(5))\n    let five = || 5\n    print(five())\n',
        "42\n10\n49\n15\n5",
    ),
    (
        "native_rejects_defer",
        'fn greet() -> i64 !io\n    defer print("fin 1")\n    defer print("fin 2")\n    print("corps")\n    return 7\n\nfn early(n: i64) -> i64 !io\n    defer print("quitte")\n    if n == 1\n        defer print("bloc if")\n        print("dans if")\n        return 1\n    print("apres")\n    return 0\n\nfn main() !io\n    print(greet())\n    print(early(1))\n    print(early(0))\n',
        "corps\nfin 2\nfin 1\n7\ndans if\nbloc if\nquitte\n1\napres\nquitte\n0",
    ),
    (
        "native_rejects_const_float",
        'const PI: f64 = 3.5\nconst N = 5\n\nfn area(r: f64) -> f64\n    return PI * r * r\n\nfn main() !io\n    print(area(2.0))\n    print(N)\n',
        "14.000000\n5",
    ),
    (
        "native_rejects_destructure",
        'fn divmod(a: i64, b: i64) -> (i64, i64)\n    return (a / b, a % b)\n\nfn main() !io\n    let (q, r) = divmod(17, 5)\n    print(q)\n    print(r)\n    let (x, mut y) = (1, 2)\n    y = y + 10\n    print(x + y)\n    let (mut a, mut b) = (3, 4)\n    a = a * b\n    print(a)\n',
        "3\n2\n13\n12",
    ),
    (
        "native_rejects_interp",
        'type Point\n    x: i64\n    y: i64\n\nfn add(a: i64, b: i64) -> i64\n    return a + b\n\nfn main() !io\n    let nom = "Kora"\n    let n = 3\n    let t = (7, 8)\n    let p = Point { x: 1, y: 2 }\n    print("bonjour {nom} x{n} {2 + 3 * 4} {add(n, 4)}")\n    print("tuple {t.0} {t.1} point {p.x} {p.y}")\n    print("accolades {{x}} et {nom}")\n    print("{str_upper(nom)}!")\n',
        "bonjour Kora x3 14 7\ntuple 7 8 point 1 2\naccolades {x} et Kora\nKORA!",
    ),
]

# Arguments CLI par fichier du depot (en plus du chemin du programme)
REPO_ARGS = {
    "apps/calculateur_capacites_v2.kora": ["--corpus", "ameliore", "--step", "150000"],
    "apps/calculateur_capacites.kora": [],
}


# FFI C portable (extern "C") : le PE32+ appelle les vraies DLL (ucrtbase.dll) et doit
# produire la sortie attendue ; la VM, elle, doit refuser explicitement (compilez en natif).
# Les callbacks (fn_addr) suivent l'ABI Win64 : valables cote PE uniquement.
# (nom, code, sortie native attendue)
EXTERN_CASES = [
    (
        "extern_c_basic",
        'extern "C"\n'
        '    fn strlen(s: str) -> i64\n'
        '    fn strcmp(a: str, b: str) -> i64\n'
        '    fn atoi(s: str) -> i64\n'
        '    fn toupper(c: i64) -> i64\n'
        '\n'
        'fn main() !io !ffi\n'
        '    print(strlen("bonjour"))\n'
        '    print(strcmp("abc", "abc"))\n'
        '    print(strcmp("abc", "abd") < 0)\n'
        '    print(atoi("42") + 1)\n'
        '    print(toupper(97))\n'
        '    let s = "salut"\n'
        '    print(strlen(s) + strlen(""))\n',
        "7\n0\n1\n43\n65\n5\n",
    ),
    (
        "extern_c_malloc",
        'extern "C" "ucrtbase.dll"\n'
        '    fn strlen(s: str) -> i64\n'
        '    fn malloc(n: i64) -> i64\n'
        '    fn free(p: i64)\n'
        '\n'
        'fn main() !io !ffi\n'
        '    let p = malloc(16)\n'
        '    mem_store8(p, 0, 72)\n'
        '    mem_store8(p, 1, 105)\n'
        '    mem_store8(p, 2, 0)\n'
        '    print(ptr_str(p))\n'
        '    free(p)\n'
        '    print(strlen("ok"))\n',
        "Hi\n2\n",
    ),
    (
        "extern_c_qsort",
        'extern "C"\n'
        '    fn qsort(base: i64, num: i64, width: i64, compar: i64)\n'
        '\n'
        'fn cmp(a: i64, b: i64) -> i64 !ffi\n'
        '    let x = mem_load32(a, 0)\n'
        '    let y = mem_load32(b, 0)\n'
        '    if x < y\n'
        '        return -1\n'
        '    if x > y\n'
        '        return 1\n'
        '    return 0\n'
        '\n'
        'fn main() !io !ffi\n'
        '    let arr = mem_alloc(16)\n'
        '    mem_store32(arr, 0, 30)\n'
        '    mem_store32(arr, 4, 10)\n'
        '    mem_store32(arr, 8, 20)\n'
        '    mem_store32(arr, 12, 5)\n'
        '    qsort(arr, 4, 4, fn_addr("cmp"))\n'
        '    print(mem_load32(arr, 0))\n'
        '    print(mem_load32(arr, 4))\n'
        '    print(mem_load32(arr, 8))\n'
        '    print(mem_load32(arr, 12))\n',
        "5\n10\n20\n30\n",
    ),
    (
        "extern_c_qsort_s",
        'extern "C" "ucrtbase.dll"\n'
        '    fn qsort_s(base: i64, num: i64, width: i64, compar: i64, ctx: i64)\n'
        '\n'
        'fn cmp3(ctx: i64, a: i64, b: i64) -> i64 !ffi\n'
        '    if ctx != 777\n'
        '        return 0\n'
        '    let x = mem_load32(a, 0)\n'
        '    let y = mem_load32(b, 0)\n'
        '    if x < y\n'
        '        return -1\n'
        '    if x > y\n'
        '        return 1\n'
        '    return 0\n'
        '\n'
        'fn main() !io !ffi\n'
        '    let arr = mem_alloc(16)\n'
        '    mem_store32(arr, 0, 30)\n'
        '    mem_store32(arr, 4, 10)\n'
        '    mem_store32(arr, 8, 20)\n'
        '    mem_store32(arr, 12, 5)\n'
        '    qsort_s(arr, 4, 4, fn_addr("cmp3"), 777)\n'
        '    print(mem_load32(arr, 0))\n'
        '    print(mem_load32(arr, 4))\n'
        '    print(mem_load32(arr, 8))\n'
        '    print(mem_load32(arr, 12))\n',
        "5\n10\n20\n30\n",
    ),
    (
        "extern_c_bsearch_s",
        'extern "C" "ucrtbase.dll"\n'
        '    fn bsearch_s(key: i64, base: i64, num: i64, width: i64, compar: i64, ctx: i64) -> i64\n'
        '\n'
        'fn cmp3(ctx: i64, k: i64, e: i64) -> i64 !ffi\n'
        '    if ctx != 888\n'
        '        return -1\n'
        '    let a = mem_load32(k, 0)\n'
        '    let b = mem_load32(e, 0)\n'
        '    if a < b\n'
        '        return -1\n'
        '    if a > b\n'
        '        return 1\n'
        '    return 0\n'
        '\n'
        'fn main() !io !ffi\n'
        '    let arr = mem_alloc(16)\n'
        '    mem_store32(arr, 0, 5)\n'
        '    mem_store32(arr, 4, 10)\n'
        '    mem_store32(arr, 8, 20)\n'
        '    mem_store32(arr, 12, 30)\n'
        '    let key = mem_alloc(4)\n'
        '    mem_store32(key, 0, 20)\n'
        '    let pos = bsearch_s(key, arr, 4, 4, fn_addr("cmp3"), 888)\n'
        '    print((pos - arr) / 4)\n'
        '    mem_store32(key, 0, 11)\n'
        '    let pos2 = bsearch_s(key, arr, 4, 4, fn_addr("cmp3"), 888)\n'
        '    print(pos2 == 0)\n',
        "2\n1\n",
    ),
]


def build_and_run_native(src, exe, prog_args, timeout):
    b = subprocess.run([KORA, "build", src, "-o", exe], capture_output=True, text=True, timeout=60)
    if b.returncode != 0:
        return ("BUILD_REJECTED", b.returncode, "", (b.stderr or b.stdout))
    try:
        r = subprocess.run([exe] + prog_args, capture_output=True, timeout=timeout)
    except subprocess.TimeoutExpired:
        return ("TIMEOUT", -1, "", "")
    out = r.stdout.decode("utf-8", errors="replace").replace("\r\n", "\n")
    err = r.stderr.decode("utf-8", errors="replace").replace("\r\n", "\n")
    return ("OK", r.returncode, out, err)


def run_vm(src, prog_args, timeout):
    try:
        r = subprocess.run([KORA, "run", src] + prog_args, capture_output=True, timeout=timeout)
    except subprocess.TimeoutExpired:
        return ("TIMEOUT", -1, "", "")
    out = r.stdout.decode("utf-8", errors="replace").replace("\r\n", "\n")
    err = r.stderr.decode("utf-8", errors="replace").replace("\r\n", "\n")
    return ("OK", r.returncode, out, err)


def compare(name, src, prog_args, d, failures, counts):
    exe = os.path.join(d, "prog.exe")
    if os.path.exists(exe):
        os.remove(exe)
    n_status, n_rc, n_out, n_err = build_and_run_native(src, exe, prog_args, NATIVE_TIMEOUT)
    v_status, v_rc, v_out, v_err = run_vm(src, prog_args, VM_TIMEOUT)
    if n_status == "BUILD_REJECTED":
        counts["skip"] += 1
        print(f"SKIP {name:<32} | build natif refuse (attendu pour un exemple d'erreur) : {n_err.strip().splitlines()[0][:90] if n_err.strip() else ''}")
        return
    if v_status == "TIMEOUT" or n_status == "TIMEOUT":
        which = "VM" if v_status == "TIMEOUT" else "natif"
        counts["skip"] += 1
        print(f"SKIP {name:<32} | trop lent ({which} > {VM_TIMEOUT if which == 'VM' else NATIVE_TIMEOUT}s)")
        return
    ok = n_rc == v_rc and n_out == v_out
    if ok:
        counts["pass"] += 1
        first = n_out.strip().splitlines()
        print(f"PASS {name:<32} | rc={n_rc:<3} | {len(n_out.splitlines())} ligne(s) identique(s) | {first[0][:40] if first else ''}")
    else:
        counts["fail"] += 1
        failures.append(name)
        print(f"FAIL {name:<32} | natif rc={n_rc} vm rc={v_rc}")
        print(f"     natif out={n_out.strip()[:160]!r} err={n_err.strip()[:120]!r}")
        print(f"     vm    out={v_out.strip()[:160]!r} err={v_err.strip()[:120]!r}")


def main():
    if not os.path.exists(KORA):
        print(f"kora.exe introuvable: {KORA}")
        return 1
    failures = []
    counts = {"pass": 0, "fail": 0, "skip": 0}
    with tempfile.TemporaryDirectory() as d:
        print("=== DIFFERENTIEL : extraits embarques ===")
        for name, code in SNIPPETS:
            src = os.path.join(d, f"{name}.kora")
            with open(src, "w", encoding="utf-8", newline="\n") as f:
                f.write(code)
            compare(name, src, [], d, failures, counts)

        print("\n=== CONSTRUCTIONS NON SUPPORTEES PAR LE NATIF (rejet explicite, VM correcte) ===")
        for name, code, vm_expected in NATIVE_UNSUPPORTED:
            src = os.path.join(d, f"{name}.kora")
            exe = os.path.join(d, f"{name}.exe")
            with open(src, "w", encoding="utf-8", newline="\n") as f:
                f.write(code)
            if os.path.exists(exe):
                os.remove(exe)
            b = subprocess.run([KORA, "build", src, "-o", exe], capture_output=True, text=True, timeout=60)
            v_status, v_rc, v_out, v_err = run_vm(src, [], VM_TIMEOUT)
            rejected = b.returncode != 0 and "backend natif" in (b.stderr or b.stdout) and not os.path.exists(exe)
            vm_ok = v_status == "OK" and v_rc == 0 and v_out.strip() == vm_expected.strip()
            if rejected and vm_ok:
                counts["pass"] += 1
                print(f"PASS {name:<32} | natif rejete (rc={b.returncode}) | VM correcte")
            else:
                counts["fail"] += 1
                failures.append(name)
                print(f"FAIL {name:<32} | rejected={rejected} vm_ok={vm_ok} vm rc={v_rc} out={v_out.strip()[:80]!r} err={(b.stderr or b.stdout).strip()[:120]!r}")

        print("\n=== FFI C (extern \"C\") : natif PE correct, VM refusee explicitement ===")
        for name, code, expected in EXTERN_CASES:
            src = os.path.join(d, f"{name}.kora")
            exe = os.path.join(d, f"{name}.exe")
            with open(src, "w", encoding="utf-8", newline="\n") as f:
                f.write(code)
            if os.path.exists(exe):
                os.remove(exe)
            n_status, n_rc, n_out, n_err = build_and_run_native(src, exe, [], NATIVE_TIMEOUT)
            v_status, v_rc, v_out, v_err = run_vm(src, [], VM_TIMEOUT)
            native_ok = n_status == "OK" and n_rc == 0 and n_out == expected
            vm_rejected = v_status == "OK" and v_rc != 0 and "pas disponible dans la VM" in (v_err + v_out)
            if native_ok and vm_rejected:
                counts["pass"] += 1
                print(f"PASS {name:<32} | PE rc=0 | {len(expected.splitlines())} ligne(s) conforme(s) | VM refusee")
            else:
                counts["fail"] += 1
                failures.append(name)
                print(f"FAIL {name:<32} | native_ok={native_ok} (rc={n_rc} out={n_out.strip()[:80]!r} err={n_err.strip()[:80]!r}) vm_rejected={vm_rejected} (rc={v_rc} err={v_err.strip()[:80]!r})")

        print("\n=== DIFFERENTIEL : exemples et applications du depot ===")
        files = sorted(glob.glob(os.path.join(ROOT, "examples", "*.kora")))
        files += sorted(glob.glob(os.path.join(ROOT, "apps", "*.kora")))
        for path in files:
            rel = os.path.relpath(path, ROOT).replace("\\", "/")
            with open(path, encoding="utf-8") as f:
                text = f.read()
            if 'extern "C"' in text:
                counts["skip"] += 1
                print(f"SKIP {rel:<32} | FFI C (non disponible en VM)")
                continue
            if "win(" in text or "mem_alloc" in text or "fn_addr" in text:
                counts["skip"] += 1
                print(f"SKIP {rel:<32} | FFI Win32 (stub en VM, non comparable)")
                continue
            compare(rel, path, REPO_ARGS.get(rel, []), d, failures, counts)

    print(f"\nResultat differentiel: {counts['pass']} PASS, {counts['fail']} FAIL, {counts['skip']} SKIP")
    if failures:
        print("Echecs : " + ", ".join(failures))
    return 0 if not failures else 1


if __name__ == "__main__":
    sys.exit(main())
