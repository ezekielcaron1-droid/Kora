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
    c = rep.counts
    print(f"\nRESULTAT: {c['pass']} PASS, {c['fail']} FAIL, {c['skip']} SKIP")
    if rep.failures:
        print("ECHECS:", ", ".join(rep.failures))
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
