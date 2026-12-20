"""Tests de `kora doc <file.kora>` (documentation generee depuis l'AST).

Stdlib uniquement. Verifie : Markdown par defaut (titre, sections, signatures avec `pub`,
effets, `requires`, membres, variantes, constantes, extern "C"), HTML autonome (`--html`,
DOCTYPE, CSS embarquee, aucune ressource externe, echappement), sortie fichier `-o`,
docstrings = commentaires `#` consecutifs au-dessus de la declaration, sections vides
omises, fichier sans `main`, imports non fusionnes, aucune execution du programme, fichier
absent, usage.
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


def run_doc(files, main, extra=None):
    """Ecrit `files` (dict nom -> source) dans un dossier temporaire et lance `kora doc`."""
    d = tempfile.mkdtemp(prefix="kora_doc_")
    for name, src in files.items():
        with open(os.path.join(d, name), "w", encoding="utf-8", newline="\n") as f:
            f.write(src)
    path = os.path.join(d, main)
    p = subprocess.run(
        [KORA, "doc", path] + (extra or []),
        capture_output=True,
        timeout=TIMEOUT,
    )
    out = p.stdout.decode("utf-8", "replace").replace("\r\n", "\n")
    err = p.stderr.decode("utf-8", "replace").replace("\r\n", "\n")
    return p.returncode, out, err, path, d


DEMO = """# Demonstration de la generation de documentation.
# Deuxieme ligne de docstring.

const BASE: i64 = 40

# Un point 2D.
type Point
    x: f64
    y: f64

# Resultat d'une operation.
enum Res
    Ok(i64)
    Err(str)

# Calcule le double d'un nombre.
# Requiert une valeur positive.
fn double(x: i64) -> i64
    requires x >= 0
    return x * 2

# Affiche un message.
fn say(msg: str) !io
    print(msg)

mod math
    # Carre un nombre (visible).
    pub fn square(v: i64) -> i64
        return v * v

    # Cache en interne.
    fn secret() -> i64
        return 42

# Addition C.
extern "C"
    fn abs_c(n: i64) -> i64

fn main() !io
    print("ne doit pas etre execute")
"""

# ------------------------------------------------------------------ 1) Markdown par defaut
rc, out, err, path, _ = run_doc({"demo.kora": DEMO}, "demo.kora")
lines = out.splitlines()
check("md_rc", rc == 0 and err.strip() == "", f"rc={rc} err={err!r}")
check("md_title", lines[:1] == ["# Documentation de `demo.kora`"], repr(lines[:2]))
check("md_sections", all(s in lines for s in [
    "## Fonctions", "## Types", "## Enums", "## Constantes", '## Fonctions externes (`extern "C"`)'
]), repr(out[:400]))
check("md_fn_signature", "### `double(x: i64) -> i64`" in lines, repr(out))
check("md_fn_effects", "### `say(msg: str) !io`" in lines, repr(out))
check("md_fn_pub_module", "### `pub math.square(v: i64) -> i64`" in lines, repr(out))
check("md_fn_module_prive", "### `math.secret() -> i64`" in lines, repr(out))
check("md_docstring_multi",
      "Calcule le double d'un nombre." in lines and "Requiert une valeur positive." in lines,
      repr(out))
check("md_parametres", "  - `x` : `i64`" in lines, repr(out))
check("md_precondition", "  - `x >= 0`" in lines, repr(out))
check("md_effets_aucun", "- **Effets** : aucun" in lines, repr(out))
check("md_effets_io", "- **Effets** : `!io`" in lines, repr(out))
check("md_type_membres", "### `Point`" in lines and "  - `x: f64`" in lines and "  - `y: f64`" in lines, repr(out))
check("md_enum_variantes", "### `enum Res`" in lines and "  - `Ok(i64)`" in lines and "  - `Err(str)`" in lines, repr(out))
check("md_const", "### `const BASE: i64 = 40`" in lines, repr(out))
check("md_extern", '### `extern "C" abs_c(n: i64) -> i64`' in lines and "- **Effets** : `!ffi`" in lines, repr(out))
check("md_sans_execution", "ne doit pas etre execute" not in out, "")

# ------------------------------------------------------------------ 2) HTML autonome
rc, out, err, path, _ = run_doc({"demo.kora": DEMO}, "demo.kora", ["--html"])
check("html_rc", rc == 0 and err.strip() == "", f"rc={rc}")
check("html_doctype_charset",
      out.startswith("<!DOCTYPE html>") and '<meta charset="utf-8">' in out
      and '<meta name="viewport"' in out, repr(out[:120]))
check("html_title", "<title>Kora - Documentation de demo.kora</title>" in out, "")
check("html_standalone",
      "<style>" in out and "<script" not in out.lower() and "http://" not in out and "https://" not in out,
      "")
check("html_sections", all(s in out for s in [
    "<h2>Fonctions</h2>", "<h2>Types</h2>", "<h2>Enums</h2>", "<h2>Constantes</h2>",
    "<h2>Fonctions externes (extern &quot;C&quot;)</h2>"
]), "")
check("html_articles_ids", '<article class="item" id="fn-double">' in out
      and '<article class="item" id="type-Point">' in out
      and '<article class="item" id="fn-math-square">' in out
      and '<article class="item" id="extern-abs-c">' in out, "")
check("html_echappe_signature",
      "<h3><code>double(x: i64) -&gt; i64</code></h3>" in out
      and "<h3><code>pub math.square(v: i64) -&gt; i64</code></h3>" in out, "")
check("html_doc_paragraphs",
      '<p class="doc">Calcule le double d\'un nombre.\nRequiert une valeur positive.</p>' in out, "")
check("html_meta", "<dt>Pr&eacute;conditions</dt><dd><code>x &gt;= 0</code></dd>" in out
      and "<dt>Effets</dt><dd><code>!io</code></dd>" in out
      and "<dt>Effets</dt><dd>aucun</dd>" in out, "")
check("html_nav", all(a in out for a in [
    '<a href="#fonctions">', '<a href="#types">', '<a href="#enums">',
    '<a href="#constantes">', '<a href="#externs">'
]), "")
check("html_sans_execution", "ne doit pas etre execute" not in out, "")

# ------------------------------------------------------------------ 3) sortie -o
d = tempfile.mkdtemp(prefix="kora_doc_o_")
src_path = os.path.join(d, "demo.kora")
with open(src_path, "w", encoding="utf-8", newline="\n") as f:
    f.write(DEMO)
md_path = os.path.join(d, "sortie.md")
p1 = subprocess.run([KORA, "doc", src_path, "-o", md_path], capture_output=True, timeout=TIMEOUT)
md_stdout = subprocess.run([KORA, "doc", src_path], capture_output=True, timeout=TIMEOUT)
md_o = open(md_path, encoding="utf-8").read().replace("\r\n", "\n") if os.path.exists(md_path) else ""
check("o_markdown_rc", p1.returncode == 0 and os.path.exists(md_path), f"rc={p1.returncode}")
check("o_markdown_identique", md_o == md_stdout.stdout.decode("utf-8", "replace").replace("\r\n", "\n"), "")
check("o_markdown_message",
      "Documentation Markdown ecrite" in p1.stdout.decode("utf-8", "replace") and md_path in p1.stdout.decode("utf-8", "replace"),
      repr(p1.stdout.decode("utf-8", "replace")))
html_path = os.path.join(d, "sortie.html")
p2 = subprocess.run([KORA, "doc", src_path, "--html", "-o", html_path], capture_output=True, timeout=TIMEOUT)
html_o = open(html_path, encoding="utf-8").read() if os.path.exists(html_path) else ""
check("o_html_rc", p2.returncode == 0 and html_o.startswith("<!DOCTYPE html>"), f"rc={p2.returncode}")
check("o_html_message", "Documentation HTML ecrite" in p2.stdout.decode("utf-8", "replace"), "")
p3 = subprocess.run([KORA, "doc", "-o", os.path.join(d, "avant.md"), src_path], capture_output=True, timeout=TIMEOUT)
check("o_avant_fichier", p3.returncode == 0 and os.path.exists(os.path.join(d, "avant.md")), f"rc={p3.returncode}")

# ------------------------------------------------------------------ 4) echappement HTML
rc, out, err, _, _ = run_doc({"esc.kora": "# A < B & C > D \"quote\" <script>alert(1)</script>\nfn f() -> i64\n    return 1\n"}, "esc.kora", ["--html"])
check("html_echappe_docstring",
      "A &lt; B &amp; C &gt; D &quot;quote&quot; &lt;script&gt;alert(1)&lt;/script&gt;" in out
      and "<script>" not in out, "")
rc, out, err, _, _ = run_doc({"esc.kora": "# A < B & C > D\nfn f() -> i64\n    return 1\n"}, "esc.kora")
check("md_docstring_brute", "A < B & C > D" in out, "")

# ------------------------------------------------------------------ 5) sections vides omises
rc, out, err, _, _ = run_doc({"simple.kora": "fn seul(a: i64, b: str) -> bool\n    return a > 0\n"}, "simple.kora")
check("sections_vides_omises",
      "## Fonctions" in out and "## Types" not in out and "## Enums" not in out
      and "## Constantes" not in out and "Fonctions externes" not in out, repr(out))
check("sans_docstring_aucun_bloc", "### `seul(a: i64, b: str) -> bool`" in out and out.count("### `") == 1, repr(out))
check("sans_main_ok", rc == 0 and err.strip() == "", f"rc={rc} err={err!r}")
rc, out, err, _, _ = run_doc({"simple.kora": "fn seul(a: i64, b: str) -> bool\n    return a > 0\n"}, "simple.kora", ["--html"])
check("html_sans_docstring", '<p class="doc">' not in out and '<article class="item" id="fn-seul">' in out, "")

# ------------------------------------------------------------------ 6) imports non fusionnes
rc, out, err, _, _ = run_doc({
    "principal.kora": 'import "aide.kora"\n\n# Fonction principale.\nfn principale() -> i64\n    return 1\n',
    "aide.kora": "# Ne doit pas apparaitre.\nfn fonction_importee() -> i64\n    return 2\n",
}, "principal.kora")
check("imports_ignores", rc == 0 and "principale" in out and "aide.kora" not in out
      and "fonction_importee" not in out and "Ne doit pas apparaitre" not in out, repr(out))

# ------------------------------------------------------------------ 7) commentaires non contigus
rc, out, err, _, _ = run_doc({"com.kora": "# Doc de f.\n\n# Commentaire separe.\n\nfn f() -> i64\n    return 1\n"}, "com.kora")
check("docstring_non_contigu", "Doc de f." not in out and "Commentaire separe" not in out, repr(out))
rc, out, err, _, _ = run_doc({"com.kora": "# Ligne 1.\n# Ligne 2.\nfn g() -> i64\n    return 1\n"}, "com.kora")
check("docstring_contigu", "Ligne 1.\nLigne 2." in out, repr(out))

# ------------------------------------------------------------------ 8) fichier absent / usage
p = subprocess.run([KORA, "doc", "fichier_qui_n_existe_pas.kora"], capture_output=True, timeout=TIMEOUT)
check("fichier_absent", p.returncode == 1 and "Erreur lecture" in p.stderr.decode("utf-8", "replace"), f"rc={p.returncode}")
p = subprocess.run([KORA], capture_output=True, timeout=TIMEOUT)
usage = p.stderr.decode("utf-8", "replace")
check("usage_lists_doc", p.returncode == 1 and "kora doc" in usage and "--html" in usage, f"rc={p.returncode}")

# ------------------------------------------------------------------ 9) erreur de syntaxe
rc, out, err, _, _ = run_doc({"bad.kora": "fn f( -> i64\n    return 1\n"}, "bad.kora")
check("syntaxe_refusee", rc == 1 and out.strip() == "" and err.strip() != "", f"rc={rc}")

# ------------------------------------------------------------------ resume
print()
if failures:
    print("Echecs : " + ", ".join(failures))
print(f"Resultat kora doc: {results['pass']} PASS, {results['fail']} FAIL")
sys.exit(1 if results["fail"] else 0)
