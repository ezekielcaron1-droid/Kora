"""Tests de `kora test <file.kora>` (executeur de tests integre, VM).

Stdlib uniquement. Verifie : decouverte des fonctions `test_*` (ordre de declaration),
succes/echec via `requires` et panics d'execution (rc 101 -> FAIL), capture de la sortie
`print` (masquee si le test reussit, affichee indentee de 4 espaces en cas d'echec),
tests avec parametres refuses, fichier sans test, erreur de verification (sema) sans
execution, constantes de premier niveau visibles dans `requires`, absence de `main`
acceptee sans avertissement, code de retour et ligne de resume, usage.
"""
import os
import subprocess
import sys
import tempfile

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


def run_test_cmd(src, extra=None):
    """Ecrit `src` dans un fichier temporaire et lance `kora test <fichier>`."""
    d = tempfile.mkdtemp(prefix="kora_test_")
    path = os.path.join(d, "sample.kora")
    with open(path, "w", encoding="utf-8", newline="\n") as f:
        f.write(src)
    p = subprocess.run(
        [KORA, "test", path] + (extra or []),
        capture_output=True,
        timeout=TIMEOUT,
    )
    out = p.stdout.decode("utf-8", "replace").replace("\r\n", "\n")
    err = p.stderr.decode("utf-8", "replace").replace("\r\n", "\n")
    return p.returncode, out, err, path


def summary_line(path, passed, failed):
    return f"Kora test {path}: {passed} PASS, {failed} FAIL"


# ------------------------------------------------------------------ 1) succes de base
rc, out, err, path = run_test_cmd(
    "fn helper(x: i64) -> i64\n"
    "    return x * 2\n"
    "\n"
    "fn test_add() -> i64\n"
    "    requires 1 + 1 == 2\n"
    "    return 0\n"
    "\n"
    "fn test_helper() -> i64\n"
    "    requires helper(21) == 42\n"
    "    return 0\n"
)
lines = out.splitlines()
check("pass_basic_rc", rc == 0, f"rc={rc}")
check("pass_basic_lines",
      lines[:2] == ["PASS test_add", "PASS test_helper"] and summary_line(path, 2, 0) in lines,
      repr(lines))
check("pass_basic_stderr", err.strip() == "", repr(err))

# ------------------------------------------------------------------ 2) echec requires + poursuite
rc, out, err, path = run_test_cmd(
    "fn test_ok() -> i64\n"
    "    requires 2 > 1\n"
    "    return 0\n"
    "\n"
    "fn test_ko() -> i64\n"
    "    requires 2 < 1\n"
    "    return 0\n"
    "\n"
    "fn test_after() -> i64\n"
    "    requires 1 == 1\n"
    "    return 0\n"
)
lines = out.splitlines()
check("fail_requires_rc", rc == 1, f"rc={rc}")
check("fail_requires_pass_lines",
      [l for l in lines if l.startswith("PASS ")] == ["PASS test_ok", "PASS test_after"],
      repr(lines))
check("fail_requires_fail_line",
      "FAIL test_ko  (Kora panic: precondition non respectee (requires))" in lines,
      repr(lines))
check("fail_requires_summary", summary_line(path, 2, 1) in lines, repr(lines))
check("fail_requires_continues",
      lines.index("PASS test_ok") < lines.index("PASS test_after"), repr(lines))

# ------------------------------------------------------------------ 3) panics d'execution
rc, out, err, path = run_test_cmd(
    "fn test_div() -> i64\n"
    "    let z: i64 = 0\n"
    "    return 10 / z\n"
    "\n"
    "fn test_bounds() -> i64\n"
    "    let v = vec[i64](2, 0)\n"
    "    return v[5]\n"
    "\n"
    "fn test_wrap() -> i64\n"
    "    requires true\n"
    "    return 0\n"
)
check("panic_runtime_rc", rc == 1, f"rc={rc}")
check("panic_division",
      "FAIL test_div  (Kora panic: division par zero)" in out.splitlines(), repr(out))
check("panic_bounds",
      "FAIL test_bounds  (Kora panic: index hors bornes)" in out.splitlines(), repr(out))
check("panic_then_pass",
      "PASS test_wrap" in out.splitlines() and summary_line(path, 1, 2) in out.splitlines(),
      repr(out))

# ------------------------------------------------------------------ 4) capture masquee si succes
rc, out, err, path = run_test_cmd(
    "fn chatty() !io\n"
    "    print(\"bruit interne\")\n"
    "\n"
    "fn test_silencieux() !io\n"
    "    requires true\n"
    "    chatty()\n"
    "\n"
    "fn test_void() !io\n"
    "    print(\"encore masque\")\n"
)
check("capture_hidden_rc", rc == 0, f"rc={rc}")
check("capture_hidden_no_output", "bruit interne" not in out and "encore masque" not in out,
      repr(out))
check("capture_hidden_pass_lines",
      out.splitlines()[:2] == ["PASS test_silencieux", "PASS test_void"]
      and summary_line(path, 2, 0) in out.splitlines(), repr(out))

# ------------------------------------------------------------------ 5) capture affichee en echec
rc, out, err, path = run_test_cmd(
    "fn trace() !io\n"
    "    print(\"etape 1\")\n"
    "    print(\"etape 2\")\n"
    "\n"
    "fn check_pos(x: i64) -> i64\n"
    "    requires x > 0\n"
    "    return x\n"
    "\n"
    "fn test_echo() !io\n"
    "    trace()\n"
    "    check_pos(-5)\n"
)
lines = out.splitlines()
check("capture_fail_rc", rc == 1, f"rc={rc}")
fi = next((i for i, l in enumerate(lines) if l.startswith("FAIL test_echo")), -1)
check("capture_fail_line",
      fi >= 0 and "Kora panic: precondition non respectee (requires)" in lines[fi],
      repr(lines))
check("capture_fail_indented_output",
      fi >= 0 and lines[fi + 1:fi + 3] == ["    etape 1", "    etape 2"], repr(lines))
check("capture_fail_not_raw", "etape 1" not in lines, repr(lines))

# ------------------------------------------------------------------ 6) test_* avec parametre
rc, out, err, path = run_test_cmd(
    "fn test_bad(x: i64) -> i64\n"
    "    requires x > 0\n"
    "    return 0\n"
    "\n"
    "fn test_good() -> i64\n"
    "    requires true\n"
    "    return 0\n"
)
lines = out.splitlines()
check("param_test_rc", rc == 1, f"rc={rc}")
check("param_test_fail_line",
      "FAIL test_bad  (un test `test_*` ne prend pas de parametre)" in lines, repr(lines))
check("param_test_others_run",
      "PASS test_good" in lines and summary_line(path, 1, 1) in lines, repr(lines))

# ------------------------------------------------------------------ 7) aucun test
rc, out, err, path = run_test_cmd(
    "fn main() !io\n"
    "    print(\"hi\")\n"
)
check("no_tests_rc", rc == 1, f"rc={rc}")
check("no_tests_stdout_empty", out.strip() == "", repr(out))
check("no_tests_stderr", "aucun test" in err, repr(err))
check("no_tests_main_not_run", "hi" not in out, repr(out))

# ------------------------------------------------------------------ 8) erreur sema : rien n'est execute
rc, out, err, path = run_test_cmd(
    "fn test_x() -> i64\n"
    "    let x: i64 = \"abc\"\n"
    "    return x\n"
)
check("sema_error_rc", rc == 1, f"rc={rc}")
check("sema_error_stderr", "[error E0303]" in err and "sample.kora:" in err, repr(err))
check("sema_error_no_run", "PASS " not in out and "FAIL " not in out, repr(out))

# ------------------------------------------------------------------ 9) constantes de premier niveau
rc, out, err, path = run_test_cmd(
    "const BASE: i64 = 40\n"
    "\n"
    "fn test_const() -> i64\n"
    "    requires BASE + 2 == 42\n"
    "    return 0\n"
)
check("const_in_requires_rc", rc == 0, f"rc={rc}")
check("const_in_requires_pass", "PASS test_const" in out.splitlines(), repr(out))

# ------------------------------------------------------------------ 10) sans main : pas d'avertissement
rc, out, err, path = run_test_cmd(
    "fn test_seul() -> i64\n"
    "    requires 3 == 3\n"
    "    return 0\n"
)
check("no_main_rc", rc == 0, f"rc={rc}")
check("no_main_no_warning", "W0001" not in err and err.strip() == "", repr(err))

# ------------------------------------------------------------------ 11) usage
p = subprocess.run([KORA], capture_output=True, timeout=TIMEOUT)
usage_err = p.stderr.decode("utf-8", "replace")
check("usage_lists_test", p.returncode == 1 and "kora test" in usage_err and "test_*" in usage_err,
      f"rc={p.returncode}")

# ------------------------------------------------------------------ resume
print()
if failures:
    print("Echecs : " + ", ".join(failures))
print(f"Resultat kora test: {results['pass']} PASS, {results['fail']} FAIL")
sys.exit(1 if results["fail"] else 0)
