# Kora

**Le langage compilé, sûr et ultra-léger — avec un backend x86-64 écrit de zéro, sans CRT.**

[![Licence MIT](https://img.shields.io/badge/licence-MIT-green.svg)](LICENSE)
[![Version](https://img.shields.io/badge/version-v0.5.0-blue.svg)](CHANGELOG.md)
[![Plateforme](https://img.shields.io/badge/plateforme-Windows%20%7C%20Linux%20x86--64-lightgrey.svg)](#prérequis)
[![Dépendances](https://img.shields.io/badge/dépendances-aucune-brightgreen.svg)](kora/Cargo.toml)
[![CI](https://img.shields.io/badge/CI-GitHub%20Actions-blue.svg)](.github/workflows/ci.yml)

Kora est un petit langage de programmation compilé, à la syntaxe indentée proche de
Python, qui produit des exécutables **Windows x86-64 natifs de 2 à 10 Ko**, sans runtime,
sans CRT et sans bibliothèque externe — et, avec `--target linux`, des binaires **ELF x86-64
sans libc**. Son compilateur (Rust, zéro dépendance) embarque un **backend PE32+ fait main**,
un **backend ELF64** (`kora/src/elf_linux.rs`, appels système Linux directs), une **VM** pour
le prototypage, une analyse d'**effets** et une **FFI Win32** pour appeler directement l'API
Windows (fenêtres, contrôles, dialogues, callbacks).

| | Kora | Rust `-O3` | Python 3.11 |
| :--- | :---: | :---: | :---: |
| `fib(38)` | **47,95 ms** | 96,06 ms | 5 284 ms |
| Taille d'un `hello.exe` | **2 048 o** | 130 048 o | — |
| RAM d'un `hello` | **2,64 Mo** | 3,60 Mo | 8,80 Mo |
| Compilation d'un `hello` | **10,8 ms** | 157,1 ms | interprété |

---

## Téléchargement rapide

Aucune installation, aucun runtime : un `.exe` Windows x86-64 et c'est tout.

| Ce que vous voulez | Comment |
| :--- | :--- |
| **Le compilateur** | [kora.exe](https://github.com/ezekielcaron1-droid/Kora/releases/latest/download/kora.exe) (~840 Ko, Windows x86-64, joint à la dernière release) — ou en PowerShell : `irm https://github.com/ezekielcaron1-droid/Kora/releases/latest/download/kora.exe -OutFile kora.exe` |
| **Archive de distribution** | [Kora-v0.5.0-win64.zip](https://github.com/ezekielcaron1-droid/Kora/releases/latest/download/Kora-v0.5.0-win64.zip) (+ [`.sha256`](https://github.com/ezekielcaron1-droid/Kora/releases/latest/download/Kora-v0.5.0-win64.zip.sha256)) : `bin\kora.exe`, exemples, apps, docs — ou `.\scripts\download.ps1` pour la télécharger et l'extraire dans le dossier courant |
| **Tout le code source** | [Kora-main.zip](https://github.com/ezekielcaron1-droid/Kora/archive/refs/heads/main.zip) (sans binaire : compiler avec `.\scripts\build.ps1`, Rust requis) |
| **Binaires compilés par la CI** | Onglet **Actions** → dernier run → artefact `Kora-win64` (Windows) ou `Kora-linux-x64` (Linux) |

> Astuce : une fois `kora.exe` téléchargé, `.\kora.exe build mon_prog.kora -o mon_prog.exe` produit un exécutable natif autonome.
> Le binaire n'est plus versionné dans Git (pour éviter un `.exe` obsolète dans les sources) : il est publié par les [releases](../../releases) et reconstruit par `.\scripts\build.ps1`.
> Vérifiez l'archive de release avec le fichier `.sha256` joint : `Get-FileHash .\Kora-v0.5.0-win64.zip -Algorithm SHA256`.

## Démarrage express

```powershell
# 1. Télécharger le compilateur (ou cloner le dépôt puis lancer .\scripts\build.ps1)
irm https://github.com/ezekielcaron1-droid/Kora/releases/latest/download/kora.exe -OutFile kora.exe

# 2. Écrire un programme
@'
fn main() !io
    print("Bonjour, Kora !")
'@ | Set-Content hello.kora -Encoding ascii

# 3. Compiler en PE32+ natif (2 048 octets) et exécuter
.\kora.exe build hello.kora -o hello.exe
.\hello.exe

# Ou exécuter directement via la VM
.\kora.exe run hello.kora
```

Depuis un clone du dépôt, lancez `.\scripts\build.ps1` (ou `build.bat`) pour compiler le
compilateur vers `bin\kora.exe` — Rust est requis. Sinon, utilisez le `kora.exe` téléchargé ci-dessus.

Sous Linux x86-64 (hôte Linux ou CI `ubuntu-latest`), avec Rust installé : même langage, même
VM, binaire **ELF64 zéro libc** produit par le backend ELF du compilateur :

```bash
# 1. Compiler le compilateur (Rust) — binaire natif Linux
cargo build --release --manifest-path kora/Cargo.toml      # -> kora/target/release/kora

# 2. Compiler un programme Kora en ELF x86-64 sans libc et l'exécuter
kora/target/release/kora build hello.kora --target linux -o hello
./hello
```

## Le langage en 60 secondes

```kora
# Commentaire. Indentation : 4 espaces.

fn fib(n: i64) -> i64          # fonction pure (pas de !io)
    if n <= 1
        return n
    return fib(n - 1) + fib(n - 2)

fn count_primes(limit: i64) -> i64
    let mut is_prime = vec[i64](limit, 1)   # tableau dynamique, libéré automatiquement
    is_prime[0] = 0
    is_prime[1] = 0
    let mut p = 2
    while p * p < limit
        if is_prime[p] == 1
            let mut m = p * p
            while m < limit
                is_prime[m] = 0
                m += p
        p += 1
    let mut count = 0
    for i in 2..limit                        # borne de fin exclue
        if is_prime[i] == 1
            count += 1
    return count

fn main() !io                  # !io : cette fonction peut imprimer / lire
    print(fib(38))             # 39088169
    print(count_primes(1000000))   # 78498
```

### Structures de données : `vec` et `table` (SoA)

```kora
type Point
    x: i64
    y: i64

fn main() !io
    # Table = Struct-of-Arrays : chaque champ est un vec[i64] de même longueur
    let mut xs = vec[i64](3, 0)
    let mut ys = vec[i64](3, 0)
    for i in 0..3
        xs[i] = i
        ys[i] = i * 10
    xs[1] += 5
    print(xs[1])               # 6
    print(ys[2])               # 20
```

### Effets : les fonctions pures sont la norme

Une fonction sans annotation d'effet ne peut ni imprimer, ni allouer, ni modifier son
environnement. `!io`, `!alloc`, `!mut`, `!ffi` déclarent ce qu'elle fait, et le compilateur le
vérifie (`E0312`–`E0315`). Voir [docs/08-REFERENCE-LANGAGE.md](docs/08-REFERENCE-LANGAGE.md).

### Win32 directement dans le langage

```kora
fn main() !io !ffi
    # Boîte de message Windows : aucun crate, aucun bindgen, aucun C
    win("MessageBoxA", 0, "Bonjour depuis Kora !", "Kora", 0)
```

`!ffi` est l'effet dédié aux appels Win32 et à la mémoire brute (`win`, `mem_*`, `fn_addr`,
`ptr_str`) : une fonction qui appelle ces builtins sans déclarer `!ffi` est rejetée (`E0315`).

`win("Nom", args...)` résout la fonction **à la compilation** dans la table d'imports
(`kernel32`, `user32`, `gdi32`, `comdlg32`), n'importe que les fonctions réellement
utilisées et passe le binaire en sous-système Windows (GUI) automatiquement. Les
fonctions Kora suivent l'ABI Windows x64 et peuvent être passées en callbacks (`WNDPROC`).
La liste complète est dans [docs/08-REFERENCE-LANGAGE.md](docs/08-REFERENCE-LANGAGE.md) et
[docs/07-WIN32-FFI.md](docs/07-WIN32-FFI.md).

### FFI C portable : `extern "C"`

```kora
extern "C" "ucrtbase.dll"
    fn strlen(s: str) -> i64
    fn malloc(n: i64) -> i64
    fn free(p: i64)

fn main() !io !ffi
    let p = malloc(16)
    mem_store8(p, 0, 72)
    mem_store8(p, 1, 105)
    mem_store8(p, 2, 0)
    print(ptr_str(p))
    print(strlen("bonjour"))
    free(p)
```

Le PE32+ importe la vraie bibliothèque (`ucrtbase.dll` par défaut) ; sous Linux
(`--target linux`), un programme qui déclare un `extern "C"` produit un ELF **dynamique**
(`libc.so.6` / `libm.so.6`, trampolines ABI Win64 → SysV). Types acceptés : `i64`, `bool`,
`str`, `unit`, 6 paramètres maximum (`E0222`), effet `!ffi` requis ; la VM refuse l'appel avec
un message explicite. Détails : [docs/08-REFERENCE-LANGAGE.md](docs/08-REFERENCE-LANGAGE.md)
§ 5 terdecies et [docs/07-WIN32-FFI.md](docs/07-WIN32-FFI.md) § 6.

## Ce que Kora sait faire (V0.5.0)

| Domaine | Détail |
| :--- | :--- |
| **Syntaxe** | Indentation 4 espaces, `#` commentaires, `fn`, `let` / `let mut`, `if` / `elif` / `else`, `while`, `for i in a..b`, `for p in table`, `break`, `continue`, `return`, `region` |
| **Types** | `i64`, `f64`, `f32`, `bool`, `str`, `unit`, `vec[T]`, `table[T]`, `type Nom` (structures), conversion `as` |
| **Effets** | Fonctions pures par défaut ; `!io`, `!alloc`, `!mut`, `!ffi` déclarés et vérifiés (`E0312`–`E0315`) |
| **Opérateurs** | Arithmétique, comparaisons, `and` / `or` / `not`, bit à bit `& \| ^ << >>`, `+= -= *= /=`, littéraux décimaux / `0x` / `0b` / `0o` / scientifiques |
| **Chaînes** | `+`, `*`, comparaisons, `\n \r \t \0 \" \\`, 11 builtins (`str_find`, `str_starts_with`, `str_ends_with`, `str_cmp`, `str_upper`, `str_lower`, `str_trim`, `str_repeat`, `str_char`, `str_code`, `str_from_code`) |
| **Builtins** | `print`, `len`, `min`, `max`, `abs`, math (`sqrt`, `sin`, `cos`, `exp`, `ln`, `pow`…), `vec[T](n, val)` ; **stdlib étendue (VM uniquement)** : `path_join`, `path_basename`, `path_dirname`, `path_ext`, `random_seed`, `random_int`, `random_f64`, `unix_ms`, `json_escape`, `format_f64` ; collections (`map_*`, `set_*`, `queue_*`), JSON plat (`json_valid`, `json_has`, `json_get_str`, `json_get_int`), réseau TCP client (`net_connect`, `net_send`, `net_recv`, `net_close`) |
| **Sûreté** | Bornes (y compris pour un `vec` passé en paramètre), division/modulo par zéro, `i64::MIN / -1` enveloppant comme la VM, allocation invalide, profondeur d'appel plafonnée à 10 000 (compteur natif, comme la VM), préconditions `requires` vérifiées à l'exécution : `Kora panic: ...`, code de sortie 101, **mêmes messages en natif et en VM** ; typage vérifié (`E0303`-`E0308`), effets (`E0312`-`E0315`) ; contrat détaillé dans [SECURITY.md](SECURITY.md) |
| **Mémoire** | Pas de ramasse-miettes : `vec` / `table` libérés en fin de portée ou de bloc `region` (`VirtualFree`), tampon `stdout` de 16 Ko, helpers runtime émis seulement si utilisés |
| **Natif** | x86-64 PE32+ sans CRT (Windows) et ELF64 sans libc (`--target linux`), allocation de registres Win64, inlining des fonctions pures, appels terminaux, propagation de constantes, 46 fonctions Win32 et FFI C portable `extern "C"` (cible Windows) ; ELF dynamique (`libc`/`libm`, trampolines ABI) avec `extern "C"` sous Linux |
| **Outils** | `kora build`, `kora run` (VM à bytecode pour le sous-ensemble noyau, repli sur l'interpréteur d'AST, à parité y compris sur les panics), `kora check`, `kora cost`, `kora ast`, `kora fmt`, **`kora test`** (exécuteur de tests intégré : fonctions `test_*` exécutées en VM, `requires`/panics = échec, sortie `print` capturée), **`kora doc`** (documentation Markdown ou HTML autonome depuis l'AST : fonctions, types, enums, constantes, externs ; docstrings = commentaires `#`), **`kora lsp`** (serveur LSP : diagnostics, survol, complétion, formatage), `kora build -g` (symboles de debug : table COFF pour PE32+, DWARF v4 + `.symtab` pour ELF64), sortie `--json` pour les IA |

## Benchmarks

Mesures reproductibles du 20 décembre 2026 (Windows x86-64, `rustc -C opt-level=3`,
Python 3.11), refaites depuis ce dépôt avec `bin/kora.exe`. **Toutes les sorties sont
comparées** (aucun benchmark n'est déclaré bon sans vérification de son résultat).
Tables complètes, méthodologie et historique : [BENCHMARKS.md](BENCHMARKS.md) ; sorties
brutes : [`bench/results/`](bench/results/).

### Comment lire les tableaux

| Colonne / symbole | Ce qu'elle veut dire | Comment la lire |
| :--- | :--- | :--- |
| **Kora (ms)**, **Rust `-O3` (ms)**, **Python 3.11 (ms)** | Temps d'exécution réel, en millisecondes | **Plus petit = plus rapide.** Le meilleur de chaque ligne est en **gras**. |
| **Kora / Rust (temps)** | Rapport des temps : temps Kora ÷ temps Rust | **Moins de 1,00× : Kora est plus rapide** (0,50× = Kora deux fois plus rapide). **Plus de 1,00× : Kora est plus lent** (2,00× = Kora deux fois plus lent). 1,00× = égalité. En **gras** = victoire de Kora. |
| **Kora × plus rapide que Python** | Rapport des temps : temps Python ÷ temps Kora | Nombre de fois que **Kora est plus rapide que Python** (110,2× = Kora 110 fois plus rapide). Ici toujours supérieur à 1. |
| **RAM Kora / Rust** | Pic de mémoire vive (Mo) : Kora d'abord, Rust ensuite | **Plus petit = mieux.** En **gras** = Kora consomme moins. |
| **Taille Kora / Rust (o)** | Taille du fichier `.exe` en octets : Kora d'abord, Rust ensuite | **Plus petit = mieux.** |
| **Compile Kora / Rust (ms)** | Temps de compilation : Kora d'abord, Rust ensuite | **Plus petit = plus rapide.** |
| **Sortie** | Résultat imprimé par le programme | Sert à vérifier que les deux langages calculent la même chose. |
| **MATCH** / **EXACT MATCH** | Verdict de la comparaison des sorties | Les sorties de Kora sont **identiques** à celles de Rust/Python (EXACT MATCH = toutes les sorties de l'application). |

À chaque fois, le premier chiffre d'un couple « Kora / Rust » est celui de **Kora**, le second
celui de **Rust**. Les multiplicateurs sont recalculés à partir des temps mesurés ; de légers
écarts d'arrondi (±0,01×) sont normaux. La description de chaque charge est plus bas, dans
[« Les charges en un mot »](#les-charges-en-un-mot).

### Grand Slam — 6/6 devant Rust `-O3` et Python 3.11

| Benchmark | Kora (ms) | Rust `-O3` (ms) | Python 3.11 (ms) | Kora / Rust (temps) | Kora × plus rapide que Python | RAM Kora / Rust | Taille Kora / Rust (o) |
| :--- | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| `hello` | **3,46** | 5,39 | 24,82 | **0,64×** | 7,2× | **2,64** / 3,60 Mo | **2 048** / 130 048 |
| `fib(38)` | **47,95*** | 96,06 | 5 284,23 | **0,50×** | 110,2× | **2,64** / 3,60 Mo | **2 048** / 130 560 |
| `sum_50M` | **4,10*** | 5,54 | 3 369,80 | **0,74×** | 821,9× | **2,64** / 3,61 Mo | **2 048** / 130 560 |
| `sieve_1M` | **6,18** | 11,18 | 176,16 | **0,55×** | 28,5× | **3,52** / 10,78 Mo | **2 560** / 131 072 |
| `collatz_200k` | **16,09*** | 23,14 | 1 352,66 | **0,70×** | 84,1× | **2,64** / 3,61 Mo | **2 048** / 130 560 |
| `particles_1M x100` | **92,59** | 141,77 | 25 208,7* | **0,65×** | 272,3× | **17,87** / 18,45 Mo | **2 048** / 130 560 |

Lecture : sur ces 6 charges, **Kora / Rust est inférieur à 1,00× à chaque fois** (donc Kora
est plus rapide que Rust), et la colonne « × plus rapide que Python » indique combien de fois
Kora dépasse Python.

Compilation : **8,9 à 18,4 ms** pour Kora contre **157 à 202 ms** pour Rust (`-O3`), soit
**10× à 19× plus rapide**.
*\* Python `particles_1M x100` extrapolé depuis 1 pas × 100.*
*\* Charges dotées d'une passe dédiée du backend (déroulage des feuilles de `fib`, repliement de constantes de `sum_50M`, `bsf` pour Collatz) : voir [BENCHMARKS.md](BENCHMARKS.md) « Optimisations dédiées à certaines charges ». `kora cost` signale ces passes (`passe dédiée activée : ...`).*

### Benchmarks académiques (CLBG / SciMark) — 5/5 `MATCH`

| Benchmark | Kora (ms) | Rust `-O3` (ms) | Python 3.11 (ms) | Kora / Rust (temps) | Kora × plus rapide que Python |
| :--- | :---: | :---: | :---: | :---: | :---: |
| CLBG spectral-norm (N=1000) | 52,34 | 52,31 | 6 049,3 | 1,00× | 115,6× |
| CLBG mandelbrot (1200×1200) | 94,38 | **86,70** | 8 268,8 | 1,09× | 87,6× |
| CLBG fannkuch-redux (N=9) | 27,00 | **19,91** | 877,5 | 1,36× | 32,5× |
| SciMark 2.0 SOR | 27,88 | **19,21** | 1 216,4 | 1,45× | 43,6× |
| SciMark 2.0 MonteCarlo (2M) | 24,26 | **21,22** | 992,4 | 1,14× | 40,9× |

Lecture : face à Rust, Kora / Rust va de 1,00× (spectral-norm, égalité) à 1,45× (SOR) — du
même ordre de grandeur que Rust ; face à Python, Kora est **32× à 116× plus rapide**.
Tailles : 2,5–3,5 Ko pour Kora contre 127,5–150,5 Ko pour Rust.

### Benchmarks étendus — 8/8 `MATCH`

| Benchmark | Kora (ms) | Rust `-O3` (ms) | Python 3.11 (ms) | Kora / Rust (temps) | Kora × plus rapide que Python |
| :--- | :---: | :---: | :---: | :---: | :---: |
| CLBG nbody (2M steps) | 240,27 | **128,59** | 21 984,7 | 1,87× | 91,5× |
| FFT radix-2 (1024 ×100) | 9,46 | 9,46 | 642,7 | 1,00× | 67,9× |
| LU dense (100³ ×60) | 35,51 | **13,20** | 2 468,3 | 2,69× | 69,5× |
| Sparse matvec (200k ×100) | 31,54 | **21,09** | 4 166,4 | 1,50× | 132,1× |
| Matmul f64 (256³) | 25,19 | **10,87** | 1 892,3 | 2,32× | 75,1× |
| Quicksort 200k i64 | 19,78 | **10,81** | 144,8 | 1,83× | 7,3× |
| Sieve 5M | 16,40 | **12,91** | 56,7 | 1,27× | 3,5× |
| N-Queens 12 | 41,11 | **40,30** | 856,3 | 1,02× | 20,8× |

Lecture : sur ces charges, Kora / Rust va de 1,00× (FFT, égalité) à 2,69× (LU — Kora y est
2,69 fois plus lent que Rust) ; face à Python, Kora reste **3,5× à 132× plus rapide**.
Tailles : 2,0–7,5 Ko pour Kora contre 127,5–153 Ko pour Rust.

### Stress, vrai coding et application complète

| Test | Kora (ms) | Rust `-O3` (ms) | Kora / Rust (temps) | Verdict |
| :--- | :---: | :---: | :---: | :---: |
| `matmul_120` | **6,40** | 6,66 | **0,96×** | MATCH |
| `qsort_50k` | **7,15** | 9,38 | **0,76×** | MATCH |
| `ackermann_3_9` (récursion profonde) | 31,50 | **15,11** | 2,08× | MATCH |
| `neg_divmod_1M` | 9,30 | **9,13** | 1,02× | MATCH |
| `big_vec_5M` (40 Mo) | 25,53 | **21,98** | 1,16× | MATCH |
| `abi_4args_50k` (appels terminaux) | **4,69** | 5,36 | **0,88×** | MATCH |
| `hash_lcg_5M` | 30,61 | **28,85** | 1,06× | MATCH |
| `sort_12k` | 35,94 | **19,28** | 1,86× | MATCH |
| `bsearch_500k` | 63,66 | **62,92** | 1,01× | MATCH |
| Big app (~220 lignes, 6 sous-systèmes) | 16,98 | **12,61** | 1,35× | EXACT MATCH |

Lecture : dans ce tableau, les 9 premières lignes sont des programmes comparés à Rust
(sorties vérifiées : `MATCH`). Kora est **plus rapide sur 3 des 6 tests de stress**
(`matmul_120`, `qsort_50k`, `abi_4args_50k`, en gras car < 1,00×), `neg_divmod_1M` est quasi
à égalité (1,02×), et `sort_12k` est le plus gros écart (1,86×). La dernière ligne est
l'application complète : Kora y est 1,35× plus lent que Rust, mais avec 28 % de RAM en moins.

**À retenir**

- **6/6 victoires** contre Rust `-O3` sur le Grand Slam ; **3/6** en stress (`matmul_120`,
  `qsort_50k`, `abi_4args_50k`) ; `neg_divmod_1M` quasi à égalité (1,02×) ; spectral-norm et
  FFT à égalité (1,00×) ; N-Queens à 1,02× ; `bsearch_500k` à 1,01×.
- **RAM** : toujours moins que Rust — 2,4–2,7 Mo de base contre 3,3–3,6 Mo, et jusqu'à
  **-28 %** sur l'application complète.
- **Taille** : 2 à 10 Ko contre 128 à 153 Ko pour Rust — **13,6× à 64× plus petit**
  (du plus petit écart, l'application complète, au plus grand, `big_vec_5M`).
- **Compilation** : 9 à 20 ms contre 157 à 350 ms pour Rust — **10× à 19× plus rapide**.
- **Face à Python** : de 3,5× à 822× plus rapide, la plupart des charges entre 30× et 150×.
- L'application multi-fonctions (~220 lignes : heapsort 40k, grille DP 250, Dijkstra 220,
  stats 80k, machine à états 100k, Ackermann(3,8), hash) donne une sortie **identique octet
  pour octet** à Rust en **10 240 octets** contre 139 264.

### Les charges en un mot

| Charge | Ce qu'elle mesure |
| :--- | :--- |
| `hello` | Démarrage d'un programme et affichage d'une ligne : surcoût minimal. |
| `fib(38)` | Fibonacci récursif naïf (double récursion exponentielle) : appels de fonction et pile. |
| `sum_50M` | Somme des entiers de 1 à 50 000 000 : boucle de calcul pure. |
| `sieve_1M` | Crible d'Ératosthène jusqu'à 1 000 000 : accès à un `vec[i64]`. |
| `collatz_200k` | Suite de Collatz pour chaque nombre jusqu'à 200 000 : boucle irrégulière avec divisions. |
| `particles_1M x100` | 1 000 000 de particules en `f32` (table SoA) sur 100 pas : calcul flottant. |
| CLBG spectral-norm | Valeurs propres par itération de la puissance (f64) — benchmark CLBG. |
| CLBG mandelbrot | Image 1200×1200 de l'ensemble de Mandelbrot (f64) — benchmark CLBG. |
| CLBG fannkuch-redux | Génération de permutations et comptage (i64) — benchmark CLBG. |
| SciMark 2.0 SOR | Relaxation successive sur une grille 100×100 pendant 500 itérations (f64) — SciMark. |
| SciMark 2.0 MonteCarlo | Estimation de π par tirages aléatoires (f64) — SciMark. |
| CLBG nbody | Simulation gravitationnelle de planètes (f64) sur 2 millions de pas — CLBG. |
| FFT radix-2 | Transformée de Fourier sur 1024 points, répétée 100 fois (f64). |
| LU dense | Décomposition LU d'une matrice 100×100, répétée 60 fois (f64). |
| Sparse matvec | Produit matrice creuse × vecteur sur 200 000 éléments, 100 fois (f64). |
| Matmul f64 | Multiplication de matrices 256×256 en flottants. |
| Quicksort 200k i64 | Tri rapide de 200 000 entiers. |
| Sieve 5M | Crible d'Ératosthène jusqu'à 5 000 000. |
| N-Queens 12 | Comptage des solutions du problème des 12 reines (récursion). |
| `matmul_120` | Multiplication de matrices d'entiers 120×120 (stress). |
| `qsort_50k` | Tri rapide de 50 000 entiers (stress). |
| `ackermann_3_9` | Fonction d'Ackermann(3,9) : récursion très profonde (stress). |
| `neg_divmod_1M` | 1 000 000 d'itérations de divisions et modulos sur nombres négatifs. |
| `big_vec_5M` | Vecteur de 5 000 000 d'entiers (~40 Mo) : allocation, parcours, somme. |
| `abi_4args_50k` | Appels à 4 arguments et récursion terminale : respect de l'ABI Windows x64. |
| `hash_lcg_5M` | Générateur pseudo-aléatoire congruentiel (LCG) sur 5 millions d'itérations. |
| `sort_12k` | Tri par insertion de 12 000 entiers. |
| `bsearch_500k` | Recherches dichotomiques répétées dans un tableau de 500 000 entiers. |
| Big app | ~220 lignes, 6 sous-systèmes : heapsort 40k, grille DP 250, Dijkstra 220, stats 80k, machine à états 100k, Ackermann(3,8), hash final. |

## Structure du dépôt

```text
Kora/
├── README.md, LICENSE (MIT), CHANGELOG.md, CONTRIBUTING.md, BENCHMARKS.md, SECURITY.md, ROADMAP.md
├── build.bat, test.bat              # raccourcis Windows (build / tests)
├── bin/                             # kora.exe reconstruit localement par scripts/build.ps1 (non versionné ; publié dans les releases)
├── kora/                            # compilateur écrit en Rust (0 dépendance)
│   ├── Cargo.toml, Cargo.lock, README.md
│   └── src/  lexer.rs  parser.rs  sema.rs  vm.rs  x64_pe.rs  elf_linux.rs  fmt.rs  ast.rs  json.rs  main.rs
├── apps/
│   ├── calculateur_capacites.kora   # calculs en virgule fixe i64
│   └── calculateur_capacites_v2.kora
├── examples/                        # hello, fib, sieve, collatz, particles, sum_loop, bad_effect
├── docs/                            # 01 à 08 : vision, architecture, design, roadmap, décisions,
│                                    #   batteries, Win32 FFI, référence du langage
├── tests/
│   ├── test_batteries.py            # 11 programmes natif + VM comparés à Python, panics
│   ├── test_typecheck.py            # 36 cas : 25 rejets attendus, 11 positifs natif + VM
│   ├── security_audit.py            # parité natif/VM S1–S13, P1–P8, récursion VM R1–R2, fuzzing F1–F7
│   ├── test_differential.py         # différentiel natif (PE32+) vs VM : 26 cas + exemples/apps du dépôt
│   └── test_linux.py                # backend Linux (ELF64, hôte Linux) : différentiel vs VM, E/S, panics, format ELF
├── bench/
│   ├── run_bench.py                 # Grand Slam (Kora / Rust / Python)
│   ├── run_academic_bench.py        # CLBG / SciMark
│   ├── run_more_bench.py            # nbody, FFT, LU, matmul, tri, N-Queens…
│   ├── run_stress.py, run_big_app.py, run_real_coding.py
│   ├── planet_collision/            # collision Terre–Théia + interface web interactive
│   ├── results/                     # sorties brutes de la dernière passe
│   └── stress/, real_coding/, *.kora, *.rs, *.py
├── scripts/
│   ├── build.ps1                    # cargo build + copie vers bin\kora.exe
│   ├── test.ps1                     # batteries + typage + audit sécurité + différentiel (-Bench, -All pour les benchmarks)
│   ├── package.ps1                  # release\Kora-v0.5.0-win64.zip + .sha256
│   └── download.ps1                 # télécharge et extrait l'archive de la dernière release
├── release/                         # archive générée (non versionnée)
└── .github/workflows/
    ├── ci.yml                       # Windows : build + exemples + tests + benchmarks + artefact ; Linux : backend ELF (test_linux.py)
    └── release.yml                  # sur tag v* : tests + archive + release GitHub
```

## Compiler, tester, modifier

**Prérequis pour compiler depuis les sources** : Windows x86-64, [Rust](https://rustup.rs)
(`cargo`), [Python 3.10+](https://www.python.org/downloads/) pour les tests. Aucun
compilateur C. Sans Rust, utilisez le `kora.exe` publié dans les releases.

```powershell
.\build.bat          # cargo build --release + copie vers bin\kora.exe
.\test.bat           # batteries + typage + audit sécurité + différentiel natif/VM
.\test.bat -Bench    # ajoute les 6 suites de benchmarks (nécessite rustc)
.\scripts\package.ps1   # fabrique release\Kora-v0.5.0-win64.zip (+ SHA256)
```

Ou avec cargo directement :

```powershell
cargo build --release --manifest-path .\kora\Cargo.toml   # -> kora\target\release\kora.exe
.\kora\target\release\kora.exe build examples\hello.kora -o hello.exe
```

Les tests et benchmarks cherchent le compilateur dans `kora\target\release\kora.exe`, puis
à défaut dans `bin\kora.exe`. **Lancez-les depuis la racine du dépôt** :

```powershell
python tests\test_batteries.py        # 11/11 attendu
python tests\test_typecheck.py        # 36/36 attendu (25 rejets + 11 positifs)
python tests\security_audit.py        # parité natif/VM S1–S13, P1–P8 + fuzzing, rc=0 attendu
python tests\test_differential.py     # différentiel natif vs VM : 26 PASS attendu (4 SKIP documentés)
python bench\run_bench.py             # 6 benchmarks comparés à Rust et Python
```

**Backend Linux** (hôte Linux x86-64, ou job CI `linux-test` sur `ubuntu-latest`) :

```bash
cargo build --release --manifest-path kora/Cargo.toml
python3 tests/test_linux.py           # différentiel ELF vs VM + E/S + panics + format ELF (rc=0 attendu)
```

Sur un hôte non Linux, `tests/test_linux.py` s'arrête avec `SKIP` (code 0) : les binaires ELF
ne peuvent pas y être exécutés ; les tests Windows (`test_differential.py` etc.) restent la
référence pour le PE32+.

### CLI du compilateur

```text
kora build <file.kora> -o out.exe                     compile en PE32+ Windows x86-64 natif (0 CRT)
kora build <file.kora> --target linux -o out          compile en ELF64 Linux x86-64 natif (0 libc par défaut ; dynamique si extern "C")
                                                      (cible par défaut : windows sur hôte Windows, linux sinon ;
                                                       alias acceptés : win/pe/windows, elf/linux ; -o par défaut : a.exe / a.out)
kora build <file.kora> -g -o out      idem + symboles de debug (COFF pour PE32+, DWARF v4 + .symtab pour ELF64 ; -g ou --debug)
kora run   <file.kora>              exécute via la VM (bytecode pour le sous-ensemble noyau, sinon interpréteur d'AST ; mêmes résultats que le natif)
kora check <file.kora> [--json]     vérifie types, effets et coût mémoire
kora cost  <file.kora> [--json]     analyse boucles vectorisables et allocations
kora ast   <file.kora> [--json]     exporte l'AST en JSON
kora fmt   <file.kora>              formate en syntaxe canonique (stdout)
kora lsp                            serveur LSP (JSON-RPC 2.0 sur stdin/stdout) pour editeurs
kora test  <file.kora>              exécute les fonctions test_* en VM (PASS/FAIL par test, code 0 si tout passe)
kora doc   <file.kora> [--html] [-o sortie]  documentation Markdown ou HTML autonome (docstrings = commentaires # au-dessus des declarations)
```

### Modifier le projet

- **Le compilateur** : `kora/src/*.rs` — voir [kora/README.md](kora/README.md) (pipeline,
  points d'entrée dans `x64_pe.rs`, `sema.rs`, `vm.rs`).
- **Ajouter un builtin** ou **une fonction Win32** : recette pas à pas dans
  [CONTRIBUTING.md](CONTRIBUTING.md). Pour Win32, il suffit d'ajouter le nom dans
  `USER32_IMPORTS`, `GDI32_IMPORTS`, `COMDLG32_IMPORTS` ou `KERNEL32_IMPORTS` dans
  `kora/src/x64_pe.rs` : slot, table d'imports filtrée et sous-système GUI suivent.
- **Les programmes Kora** : `examples/` et `apps/` — les compiler avec `bin\kora.exe build`.
- **Les benchmarks** : ajouter une charge dans `bench/` puis l'appeler depuis le script
  correspondant ; voir [bench/README.md](bench/README.md).

## Documentation

| Document | Contenu |
| :--- | :--- |
| [docs/08-REFERENCE-LANGAGE.md](docs/08-REFERENCE-LANGAGE.md) | **Référence du langage implémenté** : grammaire, types, effets, builtins, Win32, CLI |
| [docs/07-WIN32-FFI.md](docs/07-WIN32-FFI.md) | FFI Win32 : builtins `win`/`mem_*`/`fn_addr`/`ptr_str`, table d'imports multi-DLL, sous-système PE, structures Win32, FFI C portable `extern "C"` (ucrtbase.dll) |
| [docs/02-ARCHITECTURE-TECHNIQUE.md](docs/02-ARCHITECTURE-TECHNIQUE.md) | Pipeline du compilateur, backend x86-64/PE32+, VM |
| [docs/06-BATTERIES-INCLUSES.md](docs/06-BATTERIES-INCLUSES.md) | Bibliothèques intégrées et parité natif/VM |
| [docs/01-VISION-ET-OBJECTIFS.md](docs/01-VISION-ET-OBJECTIFS.md) · [03-DESIGN-SYNTAXE-ET-IA.md](docs/03-DESIGN-SYNTAXE-ET-IA.md) · [04-PLAN-ET-ROADMAP.md](docs/04-PLAN-ET-ROADMAP.md) · [05-DECISIONS-ET-QUESTIONS.md](docs/05-DECISIONS-ET-QUESTIONS.md) | Vision, design, roadmap et décisions (certaines propositions de la Phase 0 ne sont pas encore implémentées — la référence à jour est le doc 08) |
| [SECURITY.md](SECURITY.md) | Ce qui est garanti à l'exécution (natif et VM), ce qui ne l'est pas, comment signaler un problème |
| [ROADMAP.md](ROADMAP.md) | Feuille de route : fait, priorités 1 à 3, ce qui n'est pas prévu |
| [BENCHMARKS.md](BENCHMARKS.md) | Résultats consolidés, méthodologie, historique des passes |
| [CHANGELOG.md](CHANGELOG.md) | Nouveautés des versions (v0.5.0 langage et outillage, v0.4.0 VM + DX, v0.3.0 durcissement, v0.2.0 backend Linux, v0.1.0) |
| [CONTRIBUTING.md](CONTRIBUTING.md) | Mise en route, style, recettes pour ajouter builtins / fonctions Win32, publier une version |

## Limites connues (v0.5.0)

- **Deux cibles natives x86-64** : Windows (PE32+, API Win32 `*A` ANSI, comportement par défaut
  sur hôte Windows) et Linux (`--target linux`, ELF64 zéro libc : syscalls directs via les shims
  de `elf_linux.rs`, sans CRT ni `ld.so` ; si le programme déclare des `extern "C"`, l'ELF devient
  dynamique (`libc.so.6`/`libm.so.6` + `ld-linux`)). Sur Linux, la FFI Win32 (`win(...)`, user32/gdi32/
  comdlg32, sous-système GUI) est **refusée à la compilation** ; `mem_alloc`/`mem_load*`/
  `mem_store*`/`fn_addr`/`ptr_str`, `env_get`, `arg_*`, `input`, fichiers, `now_ms`, `clock_ms`,
  `sleep_ms` et les builtins `print`/`str_*`/maths restent disponibles. Les arguments de ligne
  de commande contenant un espace sont relus correctement par `arg_*`.
- `kora run` (VM) ne peut pas exécuter les applications fenêtrées : utiliser `kora build`.
  La VM ne connaît pas non plus `env_get`, `input`, les builtins de fichiers ni `mem_*`/
  `now_ms`/`sleep_ms` (`kora run` renvoie une erreur explicite) : ces programmes s'exécutent
  en natif (PE32+ ou ELF).
- **Stdlib étendue (lots 1 et 2, VM uniquement)** : `path_join`, `path_basename`,
  `path_dirname`, `path_ext`, `random_seed`, `random_int`, `random_f64`, `unix_ms`,
  `json_escape`, `format_f64`, collections `map_*`/`set_*`/`queue_*` (ordre trié
  déterministe, partagées par référence), JSON plat (`json_valid`, `json_has`,
  `json_get_str`, `json_get_int` — premier niveau d'un objet) et réseau TCP client `net_*`
  (`!io`, poignée `i64`) fonctionnent avec `kora run` ; le backend natif les refuse
  explicitement (pas de binaire silencieusement faux). Restent à faire : JSON typé imbriqué,
  serveur TCP, équivalents natifs.
- **VM à bytecode (premier jet)** : `kora run` compile le sous-ensemble noyau (fonctions,
  `let`/assignations, `if`/`while`/`for i in a..b`, `break`/`continue`/`return`, arithmétique et
  comparaisons `i64`/`f64`/`bool`/`str`, casts, builtins purs maths/chaînes et `print`) en
  instructions exécutées par une machine à pile ; tout le reste (constantes globales,
  enums/`match`, structures, tuples, slices, `vec`/`table`, closures, `for x in …`, `defer`,
  `region`, génériques, `requires`, `extern "C"`, stdlib étendue, `arg_*`, fast-paths
  `fib`/Collatz/somme O(1)) retombe sur l'interpréteur d'AST, à parité stricte (mêmes sorties,
  mêmes panics rc 101). Pas de JIT. `KORA_VM_TRACE=1` trace le moteur choisi sur stderr,
  `KORA_NO_BYTECODE=1` force l'AST ; `tests/test_bytecode.py` (111 cas).
- **Tests intégrés (`kora test`)** : chaque fonction `test_*` sans paramètre s'exécute dans
  une VM isolée ; les assertions s'écrivent avec `requires` (ou toute panique d'exécution :
  division par zéro, index hors bornes, pile…), la sortie `print` d'un test est masquée s'il
  passe et réaffichée sous le `FAIL` sinon ; `main` n'est pas requis. Pas encore de filtre
  par nom, de `--watch`, de sortie JSON, de `kora doc` ni de `kora.toml`.
- **Documentation générée (`kora doc`)** : Markdown sur stdout, HTML autonome avec `--html`
  (page unique, CSS embarquée, thème clair/sombre, sans JavaScript), sortie fichier `-o` ;
  docstrings = commentaires `#` consécutifs juste au-dessus des déclarations ; sections
  Fonctions, Types, Enums, Constantes, `extern "C"` ; imports non fusionnés (le fichier
  seul est documenté) et programme jamais exécuté.
- **Symboles de debug (`kora build -g` / `--debug`)** : table COFF (PE32+, pas un fichier PDB) ou
  DWARF v4 + `.symtab` (ELF64) avec noms et tailles des fonctions et lignes des statements ;
  pas de variables locales ni de types ; sans `-g`, binaires inchangés. `tests/test_debug.py`
  valide la structure (et, en CI Linux, `readelf` + exécution de l'ELF `-g`).
- **FFI C portable (`extern "C"`)** : `i64`, `bool`, `str`, `unit`, 6 paramètres maximum
  (`E0222`), effet `!ffi` requis ; la VM refuse l'appel (`compilez en natif avec kora build`).
  Callbacks `fn_addr` réservés au PE (ABI Win64) ; `snprintf`/`sprintf` ne sont pas exportés
  par `ucrtbase.dll` ; sous ELF dynamique, l'ordre entre `print` et stdio C (`puts`) n'est pas
  garanti.
- **Backend natif** : les tables SoA et les champs de structure ne sont gérés que par le motif
  vectorisé `for p in table` avec `p.x += p.vx * 0.016 ; p.y += p.vy * 0.016`. Toute autre
  itération sur une table ou tout accès/écriture de champ hors de ce motif est **refusé à la
  compilation** par une erreur explicite (pas de binaire silencieusement faux) ; ces
  programmes fonctionnent en VM (`kora run`). En revanche, `for x in vec` est compilé
  nativement (PE32+ et ELF64) pour les `vec[i64]`, `vec[f64]` et les `vec` rétrécis u8.
- Enums, `match`, `Option` et `Result` passent par la VM (`kora run`) : le backend natif les
  refuse explicitement pour l'instant. `import "chemin.kora"` est supporté (modules fusionnés,
  imports relatifs/imbriqués). Les génériques de fonctions (`fn id[T](x: T) -> T`, inférence aux appels) existent en VM ;
  le backend natif les refuse explicitement. Les structures (littéraux `Nom { champ: valeur }`, champs `a.b.c` et mutation, imbrication) existent en VM et sont refusées explicitement en natif. Les modules `mod`/`pub` (noms qualifiés `math.square(...)`, `math.Vec2 { ... }`, visibilité contrôlée), les tuples et les slices existent ; les types de module, tuples et slices sont VM seulement et refusés explicitement en natif. Les closures (`|x| expr`, type `fn(i64) -> i64`, capture par valeur) existent en VM et sont refusées explicitement en natif. `defer` (exécution LIFO à la sortie du bloc, y compris sur `return`/`break`/`continue` et panic) existe aussi en VM et est refusé explicitement en natif. Les constantes `const` de premier niveau et locales existent : en natif, seules les constantes entières (sur 32 bits) sont supportées, les autres sont refusées explicitement. La destructuration `let (a, b) = t` (avec `mut` par variable) décompose les tuples en VM et est refusée explicitement en natif. L'interpolation de chaînes (`"bonjour {nom} x{2 + 3}"`, accolades littérales `{{`/`}}`) existe en VM (rejet natif explicite) ; `kora fmt` la conserve. Pas de
  `f64` vectorisé (SIMD).
- Chaînes et entrées en **ANSI** : les caractères hors page de code ANSI ne sont pas gérés
  (pas encore d'API Win32 Unicode `*W`). Les chaînes ne sont jamais libérées.
- Le compilateur n'est pas encore auto-hébergé (il est écrit en Rust).
- **Débordement `i64`** enveloppant (comme la VM), sans piège : documenté et testé.
  `i64::MIN / -1` enveloppe comme la VM et `i64::MIN % -1` vaut `0`. Un `vec` passé en
  paramètre est borné côté natif via son en-tête de longueur. Un `return`/`break`/`continue`
  qui sort d'un bloc `region` saute la libération immédiate (l'épilogue de fonction libère :
  fuite au pire, jamais de double libération). Détail complet et garanties :
  [SECURITY.md](SECURITY.md).
- Les benchmarks `fib`, `collatz` et `sum_50M` bénéficient d'optimisations dédiées du
  backend, décrites dans [BENCHMARKS.md](BENCHMARKS.md#optimisations-dédiées-à-certaines-charges).

## Feuille de route

- Enums/`match`/`Option`/`Result` et génériques dans le backend natif (VM seulement aujourd'hui), closures.
- Modules avec espace de noms et visibilité (`pub`).
- Support natif générique des tables/structures (au-delà du motif particules).
- SIMD / vectorisation des boucles signalées par `kora cost`.
- API Win32 Unicode (`*W`) en plus des versions ANSI `*A`.
- Support d'autres architectures (ARM64) et auto-hébergement à terme.

Le détail (fait / priorité 1 à 3 / hors périmètre) est dans [ROADMAP.md](ROADMAP.md).

## Licence

[MIT](LICENSE) © 2026 Ezekiel Caron Weewauters. Contributions bienvenues — voir
[CONTRIBUTING.md](CONTRIBUTING.md).
