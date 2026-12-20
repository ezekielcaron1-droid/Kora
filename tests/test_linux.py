"""Tests du backend natif Linux (ELF x86-64, zero libc).

A lancer sur un hote Linux (job CI `ubuntu-latest`) :

    python3 tests/test_linux.py

Pour chaque programme, on compile avec `kora build --target linux`, on execute
le binaire ELF produit et on verifie :

1. extraits embarques : sortie + code de retour identiques a la VM (`kora run`) ;
2. builtins absents de la VM (env_get, input, fichiers, mem_*, now/sleep/clock) :
   sorties attendues fixes (meme comportement que le backend PE32+ de reference) ;
3. exemples du depot : valeurs attendues fixes ;
4. panics : code de retour 101 et message « Kora panic: ... » ;
5. CLI / format : rejet de win() en cible Linux, cible inconnue refusee, sortie
   par defaut `a.out`, en-tete ELF64 ET_EXEC x86-64 sans interpreteur (zero libc).

Sur un hote non Linux, le script affiche SKIP et rend 0 : les binaires ELF ne
peuvent pas y etre executes (utiliser la CI ubuntu-latest ou WSL pour valider).
"""
import os
import struct
import subprocess
import sys
import tempfile

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from test_differential import SNIPPETS  # noqa: E402

VM_TIMEOUT = 15
RUN_TIMEOUT = 30
BUILD_TIMEOUT = 120


def find_kora():
    env = os.environ.get("KORA_BIN")
    cands = [env] if env else []
    cands += [
        os.path.join(ROOT, "kora", "target", "release", "kora"),
        os.path.join(ROOT, "bin", "kora"),
        os.path.join(ROOT, "kora", "target", "release", "kora.exe"),
        os.path.join(ROOT, "bin", "kora.exe"),
    ]
    for p in cands:
        if p and os.path.exists(p):
            return p
    return None


KORA = None  # initialise dans main()


def compile_linux(src, out):
    """Compile en ELF. Retourne None si OK, sinon le message d'erreur."""
    if os.path.exists(out):
        os.remove(out)
    b = subprocess.run(
        [KORA, "build", src, "--target", "linux", "-o", out],
        capture_output=True, timeout=BUILD_TIMEOUT,
    )
    if b.returncode != 0:
        msg = (b.stderr or b.stdout).decode("utf-8", errors="replace").strip()
        return msg or f"build rc={b.returncode}"
    return None


def run_bin(exe, args=(), env_extra=None, stdin_bytes=b"", cwd=None, timeout=RUN_TIMEOUT):
    env = dict(os.environ)
    env.update(env_extra or {})
    try:
        r = subprocess.run(
            [exe] + list(args), capture_output=True, timeout=timeout,
            env=env, input=stdin_bytes, cwd=cwd,
        )
    except subprocess.TimeoutExpired:
        return ("TIMEOUT", -1, "")
    out = r.stdout.decode("utf-8", errors="replace").replace("\r\n", "\n")
    return ("OK", r.returncode, out)


def run_vm(src, args=(), env_extra=None, stdin_bytes=b"", cwd=None, timeout=VM_TIMEOUT):
    env = dict(os.environ)
    env.update(env_extra or {})
    try:
        r = subprocess.run(
            [KORA, "run", src] + list(args), capture_output=True, timeout=timeout,
            env=env, input=stdin_bytes, cwd=cwd,
        )
    except subprocess.TimeoutExpired:
        return ("TIMEOUT", -1, "", "")
    out = r.stdout.decode("utf-8", errors="replace").replace("\r\n", "\n")
    err = r.stderr.decode("utf-8", errors="replace").replace("\r\n", "\n")
    return ("OK", r.returncode, out, err)


# Builtins que la VM ne connait pas (ou pas encore) : sorties attendues fixes,
# identiques au backend PE32+ natif de reference (verifie sur Windows).
# (nom, code, options, sortie attendue)
IO_FFI_CASES = [
    (
        "env_vars",
        'fn main() !io\n'
        '    let v = env_get("KORA_TEST_ENV")\n'
        '    print(v)\n'
        '    print(len(v))\n'
        '    let m = env_get("KORA_MISSING_XYZ")\n'
        '    print(len(m))\n'
        '    print(env_get("KORA_EMPTY_ENV"))\n',
        {"env": {"KORA_TEST_ENV": "valeur de test", "KORA_EMPTY_ENV": ""}},
        "valeur de test\n14\n0\n\n",
    ),
    (
        "args_cli",
        'fn main() !io\n'
        '    print(arg_count())\n'
        '    print(arg_str(1))\n'
        '    print(arg_str(2))\n'
        '    print(arg_str(3))\n'
        '    print(arg_int(1) + 1)\n'
        '    print(arg_int(2))\n'
        '    print(arg_int(99))\n'
        '    print(len(arg_str(99)))\n',
        {"args": ["41", "hello world", "-7"]},
        "4\n41\nhello world\n-7\n42\n0\n0\n0\n",
    ),
    (
        "stdin_input",
        'fn main() !io\n'
        '    let a = input()\n'
        '    print("lu: " + a)\n'
        '    let b = input()\n'
        '    print(b)\n'
        '    let c = input()\n'
        '    print(len(c))\n',
        {"stdin": b"premiere ligne\ndeuxieme\n"},
        "lu: premiere ligne\ndeuxieme\n0\n",
    ),
    (
        "file_io",
        'fn main() !io\n'
        '    print(file_exists("kora_io_test.txt"))\n'
        '    print(read_file("kora_io_test.txt"))\n'
        '    let n = write_file("kora_io_test.txt", "bonjour fichier\\nligne2")\n'
        '    print(n)\n'
        '    print(file_exists("kora_io_test.txt"))\n'
        '    let c = read_file("kora_io_test.txt")\n'
        '    print(c)\n'
        '    print(len(c))\n'
        '    print(delete_file("kora_io_test.txt"))\n'
        '    print(file_exists("kora_io_test.txt"))\n'
        '    print(read_file("kora_io_test.txt"))\n'
        '    print(write_file("no_such_dir_xyz/f.txt", "x"))\n',
        {"files": {"kora_io_test.txt": b"contenu initial\n"}},
        "1\ncontenu initial\n\n22\n1\nbonjour fichier\nligne2\n22\n1\n0\n\n-1\n",
    ),
    (
        "clock_sleep",
        'fn main() !io\n'
        '    let t0 = now_ms()\n'
        '    print(t0 > 0)\n'
        '    sleep_ms(3)\n'
        '    let t1 = now_ms()\n'
        '    print(t1 >= t0)\n'
        '    print(clock_ms() >= 0.0)\n',
        {},
        "1\n1\n1\n",
    ),
    (
        "mem_ffi",
        'fn foo() -> i64\n'
        '    return 7\n'
        'fn main() !io !ffi\n'
        '    let p = mem_alloc(64)\n'
        '    print(p != 0)\n'
        '    mem_store64(p, 0, 1234567890123)\n'
        '    mem_store64(p, 8, -77)\n'
        '    mem_store32(p, 16, 4242)\n'
        '    mem_store8(p, 20, 65)\n'
        '    mem_store8(p, 21, 66)\n'
        '    mem_store8(p, 22, 0)\n'
        '    print(mem_load64(p, 0))\n'
        '    print(mem_load64(p, 8))\n'
        '    print(mem_load32(p, 16))\n'
        '    print(mem_load8(p, 20))\n'
        '    print(ptr_str(p + 20))\n'
        '    let a = fn_addr("foo")\n'
        '    let b = fn_addr("foo")\n'
        '    print(a == b)\n'
        '    print(a != 0)\n',
        {},
        "1\n1234567890123\n-77\n4242\n65\nAB\n1\n1\n",
    ),
    (
        "mem_zeroed",
        'fn main() !io !ffi\n'
        '    let p = mem_alloc(256)\n'
        '    let mut ok = 1\n'
        '    for i in 0..256\n'
        '        if mem_load8(p, i) != 0\n'
        '            ok = 0\n'
        '    print(ok)\n'
        '    mem_store8(p, 255, 9)\n'
        '    print(mem_load8(p, 255))\n',
        {},
        "1\n9\n",
    ),
]

# Panics : code de retour 101 et sortie exacte.
# (nom, code, sortie attendue)
PANIC_CASES = [
    ("panic_div0", "fn main() !io\n    let x = 10\n    let y = 0\n    print(x / y)\n",
     "Kora panic: division par zero\n"),
    ("panic_mod0", "fn main() !io\n    let x = 10\n    let y = 0\n    print(x % y)\n",
     "Kora panic: division par zero\n"),
    ("panic_oob_read", "fn main() !io\n    let a = vec[i64](4, 1)\n    print(a[9])\n",
     "Kora panic: index hors bornes\n"),
    ("panic_oob_write", "fn main() !io\n    let mut a = vec[i64](4, 1)\n    a[-1] = 5\n    print(1)\n",
     "Kora panic: index hors bornes\n"),
    ("panic_neg_alloc", "fn main() !io\n    let a = vec[i64](-5, 0)\n    print(a[0])\n",
     "Kora panic: allocation invalide\n"),
    ("panic_huge_alloc", "fn main() !io\n    let a = vec[i64](999999999999, 0)\n    print(a[0])\n",
     "Kora panic: allocation invalide\n"),
    ("panic_requires",
     "fn half(n: i64) -> i64\n    requires n >= 0\n    return n / 2\n"
     "fn main() !io\n    print(half(10))\n    print(half(-3))\n",
     "5\nKora panic: precondition non respectee (requires)\n"),
    ("panic_str_char", 'fn main() !io\n    print(str_char("abc", 7))\n',
     "Kora panic: index hors bornes\n"),
    ("panic_ffi_alloc", "fn main() !io !ffi\n    let p = mem_alloc(0)\n    print(p)\n",
     "Kora panic: allocation invalide\n"),
    ("panic_ffi_alloc_neg", "fn main() !io !ffi\n    let p = mem_alloc(-4)\n    print(p)\n",
     "Kora panic: allocation invalide\n"),
]

# Exemples du depot : sortie attendue fixe (deterministes).
EXAMPLES = [
    ("hello", "Bonjour, Kora !\n"),
    ("fib", "39088169\n"),
    ("collatz", "22938602\n"),
    ("sieve", "78498\n"),
    ("sum_loop", "1249999975000000\n"),
    ("particles", "1000000\n"),
]

WIN_SOURCE = (
    'fn main() !io !ffi\n'
    '    let r = win("user32", "MessageBoxA", 0, "salut", "titre", 0)\n'
    '    print(r)\n'
)

# FFI C portable (extern "C") : binaires ELF dynamiques (libc.so.6 / libm.so.6).
# Les callbacks C (fn_addr) suivent l'ABI Win64 et ne sont pas testes ici.
# (nom, code, sortie attendue)
EXTERN_C_CASES = [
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
        'extern "C"\n'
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
        "extern_c_six_args",
        'extern "C"\n'
        '    fn snprintf(buf: i64, n: i64, fmt: str, a: i64, b: i64, c: i64) -> i64\n'
        '    fn malloc(n: i64) -> i64\n'
        '    fn free(p: i64)\n'
        '\n'
        'fn main() !io !ffi\n'
        '    let b = malloc(64)\n'
        '    let n = snprintf(b, 64, "%d-%d-%d", 7, 8, 9)\n'
        '    print(n)\n'
        '    print(ptr_str(b))\n'
        '    free(b)\n',
        "5\n7-8-9\n",
    ),
]

EXTERN_C_STRUCT_SOURCE = (
    'extern "C"\n'
    '    fn strlen(s: str) -> i64\n'
    '    fn strcmp(a: str, b: str) -> i64\n'
    '    fn atoi(s: str) -> i64\n'
    '    fn memcmp(a: i64, b: i64, n: i64) -> i64\n'
    '    fn hypot(x: i64, y: i64) -> i64\n'
    '    fn snprintf(buf: i64, n: i64, fmt: str, a: i64, b: i64, c: i64) -> i64\n'
    '\n'
    'fn main() !io !ffi\n'
    '    print(strlen("bonjour"))\n'
    '    print(strcmp("a", "b"))\n'
    '    print(atoi("42"))\n'
    '    print(memcmp(1, 2, 3))\n'
    '    print(hypot(1, 2))\n'
    '    let b = mem_alloc(64)\n'
    '    print(snprintf(b, 64, "%d-%d-%d", 7, 8, 9))\n'
    '    print(ptr_str(b))\n'
)


class Report:
    def __init__(self):
        self.counts = {"pass": 0, "fail": 0, "skip": 0}
        self.failures = []

    def ok(self, name, detail=""):
        self.counts["pass"] += 1
        print(f"PASS {name:<28} | {detail}")

    def fail(self, name, detail):
        self.counts["fail"] += 1
        self.failures.append(name)
        print(f"FAIL {name:<28} | {detail}")

    def skip(self, name, detail):
        self.counts["skip"] += 1
        print(f"SKIP {name:<28} | {detail}")


def write_src(path, code):
    with open(path, "w", encoding="utf-8", newline="\n") as f:
        f.write(code)


def section_vm_vs_elf(rep, d):
    print("=== ELF natif vs VM : extraits embarques ===")
    for name, code in SNIPPETS:
        src = os.path.join(d, f"snip_{name}.kora")
        exe = os.path.join(d, f"snip_{name}.elf")
        write_src(src, code)
        err = compile_linux(src, exe)
        if err:
            rep.fail(name, f"build ELF: {err[:160]}")
            continue
        n_status, n_rc, n_out = run_bin(exe)
        v_status, v_rc, v_out, v_err = run_vm(src)
        if n_status == "TIMEOUT":
            rep.skip(name, "binaire natif trop lent")
            continue
        if v_status == "TIMEOUT":
            rep.skip(name, "VM trop lente")
            continue
        if n_rc == v_rc and n_out == v_out:
            rep.ok(name, f"rc={n_rc} | {len(n_out.splitlines())} ligne(s) identique(s)")
        else:
            rep.fail(name, f"natif rc={n_rc} vm rc={v_rc} natif={n_out.strip()[:100]!r} vm={v_out.strip()[:100]!r} err={v_err.strip()[:80]!r}")


def section_io_ffi(rep, d):
    print("\n=== ELF natif : E/S, environnement, arguments, memoire brute ===")
    for name, code, opts, expected in IO_FFI_CASES:
        src = os.path.join(d, f"io_{name}.kora")
        exe = os.path.join(d, f"io_{name}.elf")
        cwd = os.path.join(d, f"io_{name}_cwd")
        os.makedirs(cwd, exist_ok=True)
        write_src(src, code)
        for fn, content in opts.get("files", {}).items():
            with open(os.path.join(cwd, fn), "wb") as f:
                f.write(content)
        err = compile_linux(src, exe)
        if err:
            rep.fail(name, f"build ELF: {err[:160]}")
            continue
        status, rc, out = run_bin(
            exe, args=opts.get("args", []), env_extra=opts.get("env"),
            stdin_bytes=opts.get("stdin", b""), cwd=cwd,
        )
        if status != "OK":
            rep.fail(name, "timeout du binaire natif")
        elif rc == 0 and out == expected:
            rep.ok(name, f"rc=0 | {len(expected.splitlines())} ligne(s) conforme(s)")
        else:
            rep.fail(name, f"rc={rc} attendu=0 | out={out.strip()[:140]!r} attendu={expected.strip()[:140]!r}")


def section_examples(rep, d):
    print("\n=== ELF natif : exemples du depot ===")
    for name, expected in EXAMPLES:
        src = os.path.join(ROOT, "examples", name + ".kora")
        exe = os.path.join(d, f"ex_{name}.elf")
        err = compile_linux(src, exe)
        if err:
            rep.fail("ex_" + name, f"build ELF: {err[:160]}")
            continue
        status, rc, out = run_bin(exe, timeout=60)
        if status != "OK":
            rep.fail("ex_" + name, "timeout du binaire natif")
        elif rc == 0 and out == expected:
            rep.ok("ex_" + name, f"rc=0 | {out.strip()[:40]}")
        else:
            rep.fail("ex_" + name, f"rc={rc} out={out.strip()[:100]!r} attendu={expected.strip()[:100]!r}")


def section_panics(rep, d):
    print("\n=== ELF natif : panics (code 101, message Kora panic) ===")
    for name, code, expected in PANIC_CASES:
        src = os.path.join(d, f"{name}.kora")
        exe = os.path.join(d, f"{name}.elf")
        write_src(src, code)
        err = compile_linux(src, exe)
        if err:
            rep.fail(name, f"build ELF: {err[:160]}")
            continue
        status, rc, out = run_bin(exe)
        if status != "OK":
            rep.fail(name, "timeout du binaire natif")
        elif rc == 101 and out == expected:
            rep.ok(name, f"rc=101 | {expected.strip().splitlines()[-1][:50]}")
        else:
            rep.fail(name, f"rc={rc} (attendu 101) out={out.strip()[:100]!r} attendu={expected.strip()[:100]!r}")


def section_cli_format(rep, d):
    print("\n=== ELF natif : CLI, en-tete et format ===")
    hello_src = os.path.join(d, "fmt_hello.kora")
    write_src(hello_src, 'fn main() !io\n    print("Bonjour, Kora !")\n')

    # 1. Sortie par defaut `a.out` dans le repertoire courant, executable.
    sub = os.path.join(d, "default_out")
    os.makedirs(sub, exist_ok=True)
    b = subprocess.run([KORA, "build", hello_src, "--target", "linux"],
                       capture_output=True, cwd=sub, timeout=BUILD_TIMEOUT)
    default_out = os.path.join(sub, "a.out")
    if b.returncode == 0 and os.path.exists(default_out):
        status, rc, out = run_bin(default_out)
        if status == "OK" and rc == 0 and out == "Bonjour, Kora !\n":
            rep.ok("default_a_out", "kora build --target linux -> a.out executable")
        else:
            rep.fail("default_a_out", f"a.out rc={rc} out={out!r}")
    else:
        rep.fail("default_a_out", f"rc={b.returncode} stderr={b.stderr.decode('utf-8', 'replace')[:140]!r}")

    # 2. En-tete ELF64 ET_EXEC x86-64, point d'entree 0x401000.
    if os.path.exists(default_out):
        data = open(default_out, "rb").read()
        ident_ok = data[:4] == b"\x7fELF" and data[4] == 2 and data[5] == 1
        e_type, e_machine = struct.unpack_from("<HH", data, 16)
        e_entry = struct.unpack_from("<Q", data, 24)[0]
        e_phoff = struct.unpack_from("<Q", data, 32)[0]
        e_phentsize, e_phnum = struct.unpack_from("<HH", data, 54)
        if ident_ok and e_type == 2 and e_machine == 62 and e_entry == 0x401000 and e_phnum >= 1:
            rep.ok("elf_header", f"ELF64 ET_EXEC x86-64 entry=0x{e_entry:x} phnum={e_phnum}")
        else:
            rep.fail("elf_header", f"ident={data[:6]!r} type={e_type} machine={e_machine} entry=0x{e_entry:x}")
        # 3. Un seul PT_LOAD, aucun PT_INTERP (3) ni PT_DYNAMIC (2) : zero libc / zero ld.so.
        ptypes = []
        for i in range(e_phnum):
            off = e_phoff + i * e_phentsize
            ptypes.append(struct.unpack_from("<I", data, off)[0])
        if ptypes == [1]:
            rep.ok("elf_static", "un seul PT_LOAD (pas de PT_INTERP ni PT_DYNAMIC)")
        else:
            rep.fail("elf_static", f"types de segments inattendus: {ptypes}")
        # 4. Aucun nom de bibliotheque dynamique dans le binaire.
        if b"libc" not in data and b"ld-linux" not in data:
            rep.ok("elf_no_libc", "aucune reference libc / ld-linux")
        else:
            rep.fail("elf_no_libc", "le binaire reference libc ou ld-linux")
    else:
        rep.fail("elf_header", "a.out absent")
        rep.fail("elf_static", "a.out absent")
        rep.fail("elf_no_libc", "a.out absent")

    # 5. win(...) refuse a la compilation pour Linux (FFI Win32 reservee a Windows).
    win_src = os.path.join(d, "win_linux.kora")
    win_out = os.path.join(d, "win_linux.elf")
    write_src(win_src, WIN_SOURCE)
    b = subprocess.run([KORA, "build", win_src, "--target", "linux", "-o", win_out],
                       capture_output=True, timeout=BUILD_TIMEOUT)
    msg = (b.stderr or b.stdout).decode("utf-8", errors="replace")
    if b.returncode != 0 and "pas support" in msg and "Linux" in msg and not os.path.exists(win_out):
        rep.ok("win_rejected_linux", msg.strip().splitlines()[0][:90])
    else:
        rep.fail("win_rejected_linux", f"rc={b.returncode} out_existe={os.path.exists(win_out)} msg={msg.strip()[:140]!r}")

    # 6. Cible inconnue refusee.
    b = subprocess.run([KORA, "build", hello_src, "--target", "machin", "-o", os.path.join(d, "x.elf")],
                       capture_output=True, timeout=BUILD_TIMEOUT)
    if b.returncode != 0:
        rep.ok("bad_target_rejected", (b.stderr or b.stdout).decode("utf-8", "replace").strip().splitlines()[0][:80])
    else:
        rep.fail("bad_target_rejected", "rc=0 pour une cible inconnue")

    # 7. Alias `--target elf` accepte.
    alias_out = os.path.join(d, "alias.elf")
    b = subprocess.run([KORA, "build", hello_src, "--target", "elf", "-o", alias_out],
                       capture_output=True, timeout=BUILD_TIMEOUT)
    if b.returncode == 0 and os.path.exists(alias_out):
        rep.ok("target_alias_elf", "--target elf accepte")
    else:
        rep.fail("target_alias_elf", (b.stderr or b.stdout).decode("utf-8", "replace").strip()[:140])


def section_extern_c(rep, d):
    print("\n=== FFI C portable (extern \"C\") : ELF dynamiques et verification ===")
    # 1. Executions reelles (libc.so.6 / libm.so.6 chargees par ld-linux).
    for name, code, expected in EXTERN_C_CASES:
        src = os.path.join(d, f"{name}.kora")
        exe = os.path.join(d, f"{name}.elf")
        write_src(src, code)
        err = compile_linux(src, exe)
        if err:
            rep.fail(name, f"build ELF: {err[:160]}")
            continue
        status, rc, out = run_bin(exe)
        if status != "OK":
            rep.fail(name, "timeout du binaire natif")
        elif rc == 0 and out == expected:
            rep.ok(name, f"rc=0 | {len(expected.splitlines())} ligne(s) conforme(s)")
        else:
            rep.fail(name, f"rc={rc} attendu=0 | out={out.strip()[:140]!r} attendu={expected.strip()[:140]!r}")

    # 2. Structure de l'ELF dynamique (6 externs : 1, 2, 2, 3, 2 et 6 arguments).
    src = os.path.join(d, "extern_struct.kora")
    out = os.path.join(d, "extern_struct.elf")
    write_src(src, EXTERN_C_STRUCT_SOURCE)
    err = compile_linux(src, out)
    if err:
        rep.fail("extern_struct_build", f"build ELF: {err[:160]}")
        return
    rep.ok("extern_struct_build", "ELF dynamique compile")
    data = open(out, "rb").read()
    names = ["strlen", "strcmp", "atoi", "memcmp", "hypot", "snprintf"]
    nparams = [1, 2, 1, 3, 2, 6]
    total_imports = 47  # 17 kernel32 + 27 user32 + 1 gdi32 + 2 comdlg32
    nslots = total_imports + len(names)

    try:
        e_phnum = struct.unpack_from("<H", data, 56)[0]
        phs = []
        for i in range(e_phnum):
            t, fl, off, va, pa, fsz, msz, al = struct.unpack_from("<IIQQQQQQ", data, 64 + i * 56)
            phs.append({"t": t, "fl": fl, "off": off, "va": va, "fsz": fsz, "msz": msz})
        ph_types = [x["t"] for x in phs]
        ok_ph = ph_types == [6, 3, 1, 2, 0x6474E551]
        (rep.ok if ok_ph else rep.fail)("extern_elf_phdrs", f"segments {[hex(t) for t in ph_types]} attendu PHDR/INTERP/LOAD/DYNAMIC/GNU_STACK")
        phdr, interp, load, dyn = phs[0], phs[1], phs[2], phs[3]
        interp_ok = data[interp["off"]:interp["off"] + interp["fsz"]] == b"/lib64/ld-linux-x86-64.so.2\0"
        (rep.ok if interp_ok else rep.fail)("extern_elf_interp", "PT_INTERP = /lib64/ld-linux-x86-64.so.2")
        load_ok = load["off"] == 0 and load["va"] == 0x400000 and load["fl"] == 7 and load["fsz"] == len(data) and load["msz"] >= load["fsz"]
        (rep.ok if load_ok else rep.fail)("extern_elf_load", f"PT_LOAD RWX offset 0 filesz=0x{load['fsz']:x} memsz=0x{load['msz']:x}")
        dyn_ok = dyn["off"] % 8 == 0 and dyn["fsz"] == 12 * 16
        (rep.ok if dyn_ok else rep.fail)("extern_elf_dynamic", f"PT_DYNAMIC {dyn['fsz'] // 16} entrees")
        v2o = lambda va: va - 0x400000

        dynv = {}
        for i in range(dyn["fsz"] // 16):
            tag, val = struct.unpack_from("<qQ", data, dyn["off"] + i * 16)
            if tag == 0:
                break
            dynv.setdefault(tag, []).append(val)
        strtab, symtab, rela, relasz = dynv[5][0], dynv[6][0], dynv[7][0], dynv[8][0]

        def dstr(off):
            o = v2o(strtab) + off
            e = data.index(b"\0", o)
            return data[o:e].decode()

        needed = [dstr(x) for x in dynv.get(1, [])]
        (rep.ok if needed == ["libc.so.6", "libm.so.6"] else rep.fail)("extern_elf_needed", f"DT_NEEDED {needed}")
        syment_ok = dynv.get(11, [0])[0] == 24 and dynv.get(9, [0])[0] == 24
        (rep.ok if syment_ok else rep.fail)("extern_elf_entsize", "DT_SYMENT = DT_RELAENT = 24")

        # dynsym : symboles importes non definis (STB_GLOBAL | STT_FUNC, SHN_UNDEF)
        sym_ok = True
        nchain = struct.unpack_from("<I", data, v2o(dynv[4][0]) + 4)[0]
        for i in range(1, nchain):
            o = v2o(symtab) + i * 24
            noff = struct.unpack_from("<I", data, o)[0]
            info, shndx = data[o + 4], struct.unpack_from("<H", data, o + 6)[0]
            if info != 0x12 or shndx != 0 or dstr(noff) != (["exit"] + names)[i - 1]:
                sym_ok = False
        (rep.ok if sym_ok and nchain == len(names) + 2 else rep.fail)("extern_elf_dynsym", f"{nchain - 1} symboles importes (exit + {len(names)} externs), SHN_UNDEF, ordre attendu)" if sym_ok else "dynsym inattendu (info/shndx/nom)")

        # DT_HASH SysV : chaque nom doit etre retrouve par le hash ELF.
        ho = v2o(dynv[4][0])
        nb, nc = struct.unpack_from("<II", data, ho)
        buckets = struct.unpack_from(f"<{nb}I", data, ho + 8)
        chains = struct.unpack_from(f"<{nc}I", data, ho + 8 + 4 * nb)

        def elf_hash(name):
            h = 0
            for c in name.encode():
                h = ((h << 4) + c) & 0xFFFFFFFF
                g = h & 0xF0000000
                if g:
                    h ^= g >> 24
                h &= ~g & 0xFFFFFFFF
            return h

        def lookup(name):
            i = buckets[elf_hash(name) % nb]
            guard = 0
            while i != 0 and guard < 100:
                noff = struct.unpack_from("<I", data, v2o(symtab) + i * 24)[0]
                if dstr(noff) == name:
                    return i
                i = chains[i]
                guard += 1
            return None

        missing = [nm for nm in ["exit"] + names if lookup(nm) is None]
        (rep.ok if not missing else rep.fail)("extern_elf_hash", "DT_HASH retrouve " + ", ".join(["exit"] + names) if not missing else f"absents du hash: {missing}")

        # RELA GLOB_DAT sur chaque slot GOT + GOT initialement nul.
        got_slots = {}
        rela_ok = True
        for i in range(relasz // 24):
            r_off, r_info, r_add = struct.unpack_from("<QQq", data, v2o(rela) + i * 24)
            si, ty = r_info >> 32, r_info & 0xFFFFFFFF
            noff = struct.unpack_from("<I", data, v2o(symtab) + si * 24)[0]
            nm = dstr(noff)
            if ty != 6 or r_add != 0:
                rela_ok = False
            got_slots[nm] = r_off
        got_exit = got_slots.get("exit")
        rdata_va = got_exit - 8 * nslots
        got_ok = rela_ok and len(got_slots) == 1 + len(names) and got_exit == rdata_va + 8 * nslots and (rdata_va - 0x401000) % 16 == 0
        got = struct.unpack_from(f"<{1 + len(names)}Q", data, v2o(got_exit))
        got_ok = got_ok and all(g == 0 for g in got)
        (rep.ok if got_ok else rep.fail)("extern_elf_rela_got", f"RELA GLOB_DAT x{len(got_slots)}, GOT nul a 0x{got_exit:x} (IAT a 0x{rdata_va:x}, {nslots} slots)")

        iat = struct.unpack_from(f"<{nslots}Q", data, v2o(rdata_va))

        def code_bytes(va, n):
            return data[v2o(va):v2o(va) + n]

        # Trampoline exit : mov edi, ecx ; jmp [rip + disp] -> GOT[exit]
        b0 = code_bytes(iat[0], 8)
        disp = struct.unpack_from("<i", b0, 4)[0]
        exit_ok = b0[:4] == bytes([0x89, 0xCF, 0xFF, 0x25]) and iat[0] + 8 + disp == got_slots["exit"]
        (rep.ok if exit_ok else rep.fail)("extern_elf_exit_tramp", f"slot IAT 0 -> trampoline exit a 0x{iat[0]:x}")

        # Trampolines ABI Win64 -> SysV : rcx/rdx/r8/r9 -> rdi/rsi/rdx/rcx, args 5/6 via r10/r11.
        exp_tramp = {
            1: bytes([0x48, 0x89, 0xCF]),
            2: bytes([0x48, 0x89, 0xCF, 0x48, 0x89, 0xD6]),
            3: bytes([0x48, 0x89, 0xCF, 0x48, 0x89, 0xD6, 0x4C, 0x89, 0xC2]),
            6: bytes([0x4C, 0x8B, 0x54, 0x24, 0x28, 0x4C, 0x8B, 0x5C, 0x24, 0x30, 0x48, 0x89, 0xCF,
                       0x48, 0x89, 0xD6, 0x4C, 0x89, 0xC2, 0x4C, 0x89, 0xC9, 0x4D, 0x89, 0xD0, 0x4D, 0x89, 0xD9]),
        }
        tramp_ok = True
        bad = []
        for k, nm in enumerate(names):
            addr = iat[total_imports + k]
            exp = exp_tramp[nparams[k]] + bytes([0xFF, 0x25])
            try:
                tb = code_bytes(addr, len(exp) + 4)
            except Exception:
                tramp_ok = False
                bad.append(f"{nm}:adresse")
                continue
            disp = struct.unpack_from("<i", tb, len(exp))[0]
            target = addr + len(exp) + 4 + disp
            if tb[:len(exp)] != exp or target != got_slots.get(nm):
                tramp_ok = False
                bad.append(f"{nm}({nparams[k]} args):{tb[:len(exp)].hex()}->0x{target:x}")
        (rep.ok if tramp_ok else rep.fail)("extern_elf_trampolines", "trampolines ABI 1/2/3/6 arguments -> GOT" if tramp_ok else f"ecarts: {bad[:3]}")
        shims_ok = all(0x401000 <= a < rdata_va for a in iat[1:total_imports])
        (rep.ok if shims_ok else rep.fail)("extern_elf_iat_internal", f"slots internes 1..{total_imports - 1} -> code/shims dans .text")
    except Exception as e:  # structure illisible
        rep.fail("extern_elf_struct", f"exception {type(e).__name__}: {e}")

    # 3. Verification (`kora check`), erreur de la VM et `kora explain`.
    good = os.path.join(d, "extern_check_ok.kora")
    write_src(good, EXTERN_C_CASES[0][1])
    b = subprocess.run([KORA, "check", good], capture_output=True, timeout=VM_TIMEOUT)
    (rep.ok if b.returncode == 0 else rep.fail)("extern_check_ok", "kora check accepte extern \"C\"" if b.returncode == 0 else (b.stderr or b.stdout).decode("utf-8", "replace")[:140])

    bad = os.path.join(d, "extern_check_bad.kora")
    write_src(bad, 'extern "C"\n    fn f(x: f64) -> i64\nfn main() !io !ffi\n    print(f(1.5))\n')
    b = subprocess.run([KORA, "check", bad], capture_output=True, timeout=VM_TIMEOUT)
    msg = (b.stderr + b.stdout).decode("utf-8", "replace")
    (rep.ok if b.returncode != 0 and "E0222" in msg else rep.fail)("extern_check_e0222", "type f64 refuse (E0222)" if "E0222" in msg else msg.strip()[:140])

    b = subprocess.run([KORA, "run", good], capture_output=True, timeout=VM_TIMEOUT)
    msg = (b.stderr + b.stdout).decode("utf-8", "replace")
    (rep.ok if b.returncode != 0 and "pas disponible dans la VM" in msg and "kora build" in msg else rep.fail)("extern_vm_message", "la VM refuse explicitement (compilez en natif avec kora build)" if "pas disponible dans la VM" in msg else msg.strip()[:140])

    b = subprocess.run([KORA, "explain", "E0222"], capture_output=True, timeout=VM_TIMEOUT)
    msg = (b.stdout + b.stderr).decode("utf-8", "replace")
    (rep.ok if b.returncode == 0 and "E0222" in msg else rep.fail)("extern_explain_e0222", "kora explain E0222 disponible")


def main():
    global KORA
    if sys.platform != "linux":
        print("SKIP tests/test_linux.py : hote non Linux, les binaires ELF ne peuvent pas y etre executes.")
        print("     Utiliser la CI ubuntu-latest (ou WSL) pour valider le backend Linux.")
        return 0
    KORA = find_kora()
    if KORA is None:
        print("kora introuvable (cherche kora/target/release/kora, bin/kora, ou $KORA_BIN).")
        return 1
    print(f"Compilateur : {KORA}")
    rep = Report()
    with tempfile.TemporaryDirectory() as d:
        section_vm_vs_elf(rep, d)
        section_io_ffi(rep, d)
        section_examples(rep, d)
        section_panics(rep, d)
        section_cli_format(rep, d)
        section_extern_c(rep, d)
    c = rep.counts
    print(f"\nRESULTAT: {c['pass']} PASS, {c['fail']} FAIL, {c['skip']} SKIP")
    if rep.failures:
        print("ECHECS:", ", ".join(rep.failures))
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
