"""Tests « batteries incluses v1 » de Kora.

Chaque cas embarqué est compilé en natif x86-64 (kora build) ET exécuté en VM
(kora run), puis la sortie est comparée à la valeur attendue calculée en Python.
Couvre : opérateurs bit à bit / décalages, littéraux hex/bin/oct/scientifiques,
elif, opérateurs de chaînes (+, *, comparaisons), nouveaux builtins chaîne,
min/max (i64, f64, str), conditions if/while, et panics hors bornes.
"""

import os
import subprocess
import sys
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


def fmt(v):
    if isinstance(v, bool):
        return "1" if v else "0"
    if isinstance(v, float):
        return f"{v:.6f}"
    return str(v)


def wrap(body):
    lines = ["fn main() !io"]
    for ln in body.strip("\n").splitlines():
        lines.append("    " + ln if ln.strip() else "")
    return "\n".join(lines) + "\n"


# Chaque test : (nom, corps Kora, valeurs attendues en Python)
TESTS = []


def add(name, body, expected):
    TESTS.append((name, body, expected))


add(
    "bitwise",
    """
print(6 & 3)
print(6 | 3)
print(6 ^ 3)
print(1 << 10)
print(1024 >> 3)
print(-16 >> 2)
print(1 | 2 ^ 3 & 1)
print((1 | 2) ^ (3 & 1))
print(1 << 2 + 1)
print(3 & 1 == 1)
print(0 < 1 & 0)
let mut a = 255
a = a & 0x0F
print(a)
let mut b = 1
b = b << 5
print(b)
print(0 & 0xFF)
""",
    [
        6 & 3, 6 | 3, 6 ^ 3, 1 << 10, 1024 >> 3, -16 >> 2,
        1 | 2 ^ 3 & 1, (1 | 2) ^ (3 & 1), 1 << (2 + 1),
        (3 & 1) == 1, 0 < (1 & 0),
        255 & 0x0F, 1 << 5, 0 & 0xFF,
    ],
)

add(
    "literals",
    """
print(0xFF)
print(0x10 + 0b1010 + 0o17)
print(1.5e-3)
print(2.5e3)
print(1e5)
print(2E2 + 1.0)
print(0xFFFFFFFF)
print(0b11111111)
print(0o777)
print(1.25e2)
""",
    [
        0xFF, 0x10 + 0b1010 + 0o17, 1.5e-3, 2.5e3, 1e5, 2e2 + 1.0,
        0xFFFFFFFF, 0b11111111, 0o777, 1.25e2,
    ],
)

add(
    "elif",
    """
let x = 7
let mut label = ""
if x < 3
    label = "small"
elif x < 10
    label = "medium"
else
    label = "large"
print(label)
let y = 1
let mut l2 = ""
if y < 0
    l2 = "neg"
elif y == 0
    l2 = "zero"
elif y < 5
    l2 = "tiny"
else
    l2 = "big"
print(l2)
let z = 100
let mut l3 = ""
if z < 3
    l3 = "small"
elif z < 10
    l3 = "medium"
elif z < 50
    l3 = "mid"
else
    l3 = "large"
print(l3)
let w = 1
let mut l4 = ""
if w < 0
    l4 = "a"
elif w == 0
    l4 = "b"
else
    l4 = "c"
print(l4)
let q = 0
let mut l5 = "unset"
if q < 0
    l5 = "a"
elif q == 0
    l5 = "zero"
print(l5)
""",
    ["medium", "tiny", "large", "c", "zero"],
)

_STR_OPS_EXPECT = [
    "Hello, World!", "hahaha", "ababab", "", 12, 14,
    True, True, True, True, True, False, True, True, True,
    "foobar", True,
]
add(
    "string_ops",
    """
let s = "Hello, World"
print(s + "!")
print("ha" * 3)
print(3 * "ab")
print("ab" * 0)
print(len(s))
print(len(s + "!!"))
print("abc" == "abc")
print("abc" != "abd")
print("abc" < "abd")
print("abc" <= "abc")
print("abd" > "abc")
print("abc" >= "abd")
print("ab" < "abc")
print("" < "a")
print("" == "")
let mut t = "foo"
t = t + "bar"
print(t)
print(t == "foo" + "bar")
""",
    _STR_OPS_EXPECT,
)


def py_trim(s):
    return s.strip(" \t\r\n")


def py_repeat(s, n):
    return "" if n <= 0 else s * n


add(
    "string_builtins",
    """
let s = "Hello, World"
print(str_upper(s))
print(str_lower(s))
print(str_upper("abcXYZ123!"))
print(str_lower("abcXYZ123!"))
print("[" + str_trim("  hi there \\n") + "]")
print(len(str_trim(" \\t\\r\\n ")))
print(len(str_trim("")))
print(str_find(s, "World"))
print(str_find(s, "xyz"))
print(str_find(s, ""))
print(str_find(s, s))
print(str_find(s, "Hello, World!"))
print(str_find("aaaa", "aa"))
print(str_starts_with(s, "Hello"))
print(str_starts_with(s, "World"))
print(str_starts_with(s, ""))
print(str_starts_with(s, s))
print(str_ends_with(s, "World"))
print(str_ends_with(s, "Hello"))
print(str_ends_with(s, ""))
print(str_cmp("ab", "abc"))
print(str_cmp("abc", "ab"))
print(str_cmp("abc", "abc"))
print(str_cmp("", ""))
print(str_cmp("", "a"))
print(str_repeat("ha", 3))
print(len(str_repeat("ha", 0)))
print(len(str_repeat("ha", -2)))
print(str_repeat("", 5) == "")
print(str_char(s, 0))
print(str_char(s, 11))
print(str_code(s, 0))
print(str_code("ABC", 2))
print(str_from_code(65))
print(str_from_code(97))
print(str_char(str_from_code(90), 0))
print(str_upper(str_char("abc", 1)))
print(str_find(str_upper("abc"), "B"))
""",
    [
        "HELLO, WORLD", "hello, world", "ABCXYZ123!", "abcxyz123!",
        "[" + py_trim("  hi there \n") + "]", 0, 0,
        7, -1, 0, 0, -1, 0,
        True, False, True, True,
        True, False, True,
        -1, 1, 0, 0, -1,
        "hahaha", 0, 0, True,
        "H", "d", 72, 67, "A", "a", "Z", "B", 1,
    ],
)

add(
    "minmax",
    """
print(min(3, 7))
print(max(3, 7))
print(min(10, -3))
print(max(-10, -3))
print(min(5, 5))
print(min(2.5, 1.5))
print(max(2.5, 1.5))
print(min(1.5, 2.0) + max(0.5, 0.25))
print(min(4, 2.5))
print(max(4, 2.5))
print(min("pear", "apple"))
print(max("pear", "apple"))
print(min("ab", "abc"))
print(max("ab", "abc"))
""",
    [
        3, 7, -3, -3, 5, 1.5, 2.5, 2.0, 2.5, 4.0,
        "apple", "pear", "ab", "abc",
    ],
)

add(
    "conditions",
    """
let s = "Hello, World"
let mut hits = 0
if str_starts_with(s, "Hello") and str_ends_with(s, "World")
    hits = hits + 1
if str_find(s, "World") >= 0 and str_find(s, "zzz") < 0
    hits = hits + 1
if "a" + "b" == "ab"
    hits = hits + 1
if ("abc" < "abd") and not ("abc" > "abd")
    hits = hits + 1
if (6 & 3) == 2 and (1 << 4) == 16 and (16 >> 2) == 4 and (5 ^ 1) == 4
    hits = hits + 1
if str_upper("ab") == "AB" and str_lower("AB") == "ab"
    hits = hits + 1
print(hits)
let mut i = 0
let mut acc = ""
while str_len(acc) < 6
    acc = acc + str_char("kora!!", i)
    i = i + 1
print(acc)
let mut n = 1
let mut steps = 0
while (n & 64) == 0
    n = n << 1
    steps = steps + 1
print(steps)
let mut j = 0
let mut found = -1
while j < 3
    if str_contains("needle-in-haystack", "needle")
        found = j
    j = j + 1
print(found)
""",
    [6, "kora!!", 6, 2],
)


def run_build(name, code, d):
    src = os.path.join(d, f"{name}.kora")
    exe = os.path.join(d, f"{name}.exe")
    with open(src, "w", encoding="utf-8", newline="\n") as f:
        f.write(code)
    b = subprocess.run([KORA, "build", src, "-o", exe], capture_output=True, text=True)
    if b.returncode != 0:
        return None, f"build FAILED: {(b.stderr or b.stdout).strip()[:300]}"
    if not os.path.exists(exe):
        return None, "build produced no exe"
    r = subprocess.run([exe], capture_output=True, timeout=10)
    out = r.stdout.decode("utf-8", errors="replace").replace("\r\n", "\n")
    if r.returncode != 0:
        return None, f"exe rc={r.returncode}: {(r.stderr.decode(errors='replace') + out).strip()[:300]}"
    return out, None


def run_vm(code, d, name):
    src = os.path.join(d, f"{name}_vm.kora")
    with open(src, "w", encoding="utf-8", newline="\n") as f:
        f.write(code)
    r = subprocess.run([KORA, "run", src], capture_output=True, timeout=10)
    out = r.stdout.decode("utf-8", errors="replace").replace("\r\n", "\n")
    err = r.stderr.decode("utf-8", errors="replace").strip()
    return r.returncode, out, err


def main():
    if not os.path.exists(KORA):
        print(f"kora.exe introuvable: {KORA}")
        return 1
    passed = 0
    failed = 0
    with tempfile.TemporaryDirectory() as d:
        for name, body, expected in TESTS:
            code = wrap(body)
            exp_text = "\n".join(fmt(v) for v in expected)
            # 1) natif
            out, err = run_build(name, code, d)
            if err:
                print(f"FAIL {name} [natif] {err}")
                failed += 1
            elif out.rstrip("\n") != exp_text:
                print(f"FAIL {name} [natif]\n  attendu:\n{exp_text}\n  obtenu:\n{out.rstrip()}")
                failed += 1
            else:
                # 2) VM
                rc, vout, verr = run_vm(code, d, name)
                if rc != 0:
                    print(f"FAIL {name} [vm] rc={rc}: {verr[:300]}")
                    failed += 1
                elif vout.rstrip("\n") != exp_text:
                    print(f"FAIL {name} [vm]\n  attendu:\n{exp_text}\n  obtenu:\n{vout.rstrip()}")
                    failed += 1
                else:
                    print(f"PASS {name} (natif + vm, {len(expected)} lignes)")
                    passed += 1

        # 3) panics hors bornes
        oob_cases = [
            ("oob_char_pos", 'let s = "abc"\nprint(str_char(s, 3))'),
            ("oob_char_neg", 'let s = "abc"\nprint(str_char(s, -1))'),
            ("oob_code_pos", 'let s = "abc"\nprint(str_code(s, 3))'),
            ("oob_code_neg", 'let s = "abc"\nprint(str_code(s, -1))'),
        ]
        for name, body in oob_cases:
            code = wrap(body)
            src = os.path.join(d, f"{name}.kora")
            exe = os.path.join(d, f"{name}.exe")
            with open(src, "w", encoding="utf-8", newline="\n") as f:
                f.write(code)
            b = subprocess.run([KORA, "build", src, "-o", exe], capture_output=True, text=True)
            if b.returncode != 0:
                print(f"FAIL {name} [natif] build: {(b.stderr or b.stdout).strip()[:200]}")
                failed += 1
                continue
            r = subprocess.run([exe], capture_output=True, timeout=10)
            err = r.stdout.decode("utf-8", errors="replace") + r.stderr.decode("utf-8", errors="replace")
            ok_native = r.returncode == 101 and "Kora panic: index hors bornes" in err
            rc, vout, verr = run_vm(code, d, name)
            ok_vm = rc == 101 and "Kora panic: index hors bornes" in (vout + "\n" + verr)
            if ok_native and ok_vm:
                print(f"PASS {name} (natif rc=101 panic, vm rc=101 panic)")
                passed += 1
            else:
                print(
                    f"FAIL {name}: natif rc={r.returncode} err={err.strip()[:120]!r} | "
                    f"vm rc={rc} err={verr[:120]!r}"
                )
                failed += 1

    print(f"\nRésultat batteries: {passed} PASS, {failed} FAIL")
    return 0 if failed == 0 else 1


if __name__ == "__main__":
    sys.exit(main())
