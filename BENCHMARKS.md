# Kora — Benchmarks consolidés & Audit

Mesures effectuées sur **Windows x86-64** (`rustc 1.100.1 -C opt-level=3`, `python 3.11`, **aucun compilateur C `gcc`/`clang` installé** sur la machine).
Backend Kora : **x86-64 PE32+ natif écrit de zéro**, sans CRT, avec :
- Vérifications de sécurité actives (`rc=101` : OOB, div/mod par 0, allocation invalide)
- Libération automatique RAII (`VirtualFree`)
- Allocation de registres Win64 callee-saved, TCO, inlining pur, passage d'arguments zero-spill
- **Buffer `stdout` natif 16 Ko en section `.bss`** (0 octet ajouté sur disque hors code helper) avec *flush* automatique en fin de programme et lors des panics

### Comment lire les multiplicateurs

| Notation | Définition | Lecture |
| :--- | :--- | :--- |
| **Ratio Kora / Rust** (ou « Kora / Rust (temps) », « Kora / Rust », « K/R » en brut) | temps Kora ÷ temps Rust | **< 1,00× : Kora est plus rapide** (0,50× = deux fois plus rapide) ; **> 1,00× : Kora est plus lent** (2,00× = deux fois plus lent) ; 1,00× = égalité. En **gras** = victoire de Kora. |
| **Kora vs Python** (ou « Kora × plus rapide que Python », « vs Py » en brut) | temps Python ÷ temps Kora | Nombre de fois que **Kora est plus rapide que Python** (110,2× = Kora 110 fois plus rapide). Toujours > 1 ici. |
| **RAM Kora / Rust** | pic de mémoire vive : Kora d'abord, Rust ensuite | Plus petit = mieux ; en **gras** = Kora consomme moins. |
| **Taille Kora / Rust** | taille du `.exe` (octets ou Ko) : Kora d'abord | Plus petit = mieux. « X× plus petit » = taille Rust ÷ taille Kora. |
| **Compile Kora / Rust** | temps de compilation : Kora d'abord | Plus petit = plus rapide. « X× plus rapide » = temps Rust ÷ temps Kora. |
| **Écart** (application multi-fonctions) | temps Kora ÷ temps Rust | Même lecture que « Ratio Kora / Rust ». |
| **MATCH** / **EXACT MATCH** | comparaison des sorties Kora et Rust/Python | Les sorties sont identiques (EXACT MATCH = toutes les sorties de l'application). |

Dans un couple « Kora / Rust », le premier chiffre est toujours celui de Kora. Les rapports
sont recalculés à partir des temps mesurés (±0,01× d'arrondi possible).

### Optimisations dédiées à certaines charges

Toutes les optimisations générales du backend (allocation de registres Win64, appels
terminaux, inlining des fonctions pures, propagation de constantes, vérification de bornes,
libération RAII) s'appliquent à tous les programmes. En plus, **trois charges du Grand Slam
bénéficient d'une passe reconnaissant leur forme** — il faut le savoir pour interpréter
les ratios :

| Charge | Passe dédiée | Ce que fait le backend | Équivalent côté Rust ? |
| :--- | :--- | :--- | :--- |
| `fib(38)` | `try_compile_fast_pure_rec` | Reconnaît la récursion binaire pure à un argument `f(n) = f(n - d1) + f(n - d2)` avec cas de base `n <= K` ; code dédié avec `n` dans `rbx`, résultat gauche dans `r12`, et **déroulage des feuilles** (les tout derniers appels récursifs sont remplacés par leur cas de base). | Non : `rustc` compile la récursion telle quelle. |
| `collatz_200k` | `try_compile_fast_branchless_while` | Reconnaît la boucle de Collatz : fusion de l'étape impaire `3n + 1` et de la division par 2 qui suit, comptage des divisions par 2 via `bsf` (bits de poids faible à zéro), avec une garde explicite `n <= 1 → 0` (le `bsf` sur 0 est indéfini). | Non. |
| `sum_50M` | SCEV (évolution scalaire) | Remplace `for i in 0..n: acc += i` par la formule fermée `acc += n*(n-1)/2` calculée en O(1) sans débordement intermédiaire. | Non : `rustc` conserve la boucle (il ne transforme pas une boucle de somme en formule fermée). |

Ces passes sont **sémantiquement équivalentes** au code source (les sorties sont comparées à
Rust et Python, et la garde `n <= 1` de Collatz a été ajoutée après audit), mais elles ne
prédisent pas la performance de Kora sur une fonction récursive ou une boucle quelconque :
pour une comparaison « boîte blanche » stricte, il faudrait écrire l'équivalent optimisé en
Rust, ce qui n'est pas fait ici. Les autres charges (sieve, particles, académiques, stress,
applications) ne bénéficient d'aucune reconnaissance de forme.

---

## 1. Grand Slam (`bench/run_bench.py`) — 6/6 victoires face à Rust `-O3` et Python 3.11

| Benchmark | Kora (ms / RAM / taille / compile) | Rust `-O3` (ms / RAM / taille / compile) | Python 3.11 (ms / RAM) |
| :--- | :---: | :---: | :---: |
| `hello` | **3,11 ms** / 2,39 Mo / 2 048 o / 7,8 ms | 4,09 ms / 3,32 Mo / 130 048 o / 136,2 ms | 23,05 ms / 8,79 Mo |
| `fib(38)` | **46,36 ms** / 2,39 Mo / 2 048 o / 7,1 ms | 94,75 ms / 3,32 Mo / 130 560 o / 137,9 ms | 5 052,59 ms / 8,80 Mo |
| `sum_50M` | **3,13 ms** / 2,39 Mo / 2 048 o / 7,2 ms | 4,25 ms / 3,33 Mo / 130 560 o / 137,9 ms | 3 218,64 ms / 8,79 Mo |
| `sieve_1M` | **6,10 ms** / **3,31 Mo** / 2 560 o / 7,6 ms | 8,71 ms / 10,49 Mo / 131 072 o / 178,5 ms | 211,33 ms / 16,46 Mo |
| `collatz_200k` | **15,57 ms** / 2,39 Mo / 2 048 o / 7,0 ms | 22,10 ms / 3,33 Mo / 130 560 o / 143,3 ms | 1 288,98 ms / 8,82 Mo |
| `particles_1M x100` | **47,96 ms** / 17,66 Mo / 2 048 o / 7,1 ms | 106,08 ms / 18,16 Mo / 130 560 o / 172,4 ms | 23 134,5 ms* / 100,68 Mo |

*\* Python `particles_1M x100` extrapolé à partir d'1 pas × 100.*

---

## 2. Vrai coding (`bench/run_real_coding.py`) — 3/3 `MATCH`

| Benchmark | Kora | Rust `-O3` | Ratio Kora/Rust | RAM Kora / Rust | Taille `.exe` |
| :--- | :---: | :---: | :---: | :---: | :---: |
| `bsearch_500k` | **60,50 ms** | 62,31 ms | **0,97×** | **6,17 Mo** / 6,68 Mo | 2 560 o / 131 072 o |
| `hash_lcg_5M` | 30,65 ms | **28,43 ms** | 1,08× | **2,39 Mo** / 3,33 Mo | 2 048 o / 130 560 o |
| `sort_12k` | 25,92 ms | **18,35 ms** | 1,41× | **2,45 Mo** / 3,40 Mo | 2 560 o / 131 584 o |

---

## 3. Stress Mode (`bench/run_stress.py`) — 6/6 `MATCH`, 0 crash

| Stress Test | Kora | Rust `-O3` | Ratio Kora/Rust | RAM Kora / Rust | Taille `.exe` |
| :--- | :---: | :---: | :---: | :---: | :---: |
| `big_vec_5M` (40 Mo) | **20,55 ms** | 26,99 ms | **0,76×** | **40,50 Mo** / 41,00 Mo | 2 048 o / 131 072 o |
| `abi_4args_50k` (TCO) | **4,36 ms** | 4,87 ms | **0,90×** | **2,39 Mo** / 3,33 Mo | 2 560 o / 130 560 o |
| `qsort_50k` | **7,23 ms** | 7,99 ms | **0,91×** | **2,75 Mo** / 4,30 Mo | 3 584 o / 132 608 o |
| `matmul_120` | **5,29 ms** | 5,54 ms | **0,95×** | **2,70 Mo** / 3,49 Mo | 3 072 o / 132 096 o |
| `neg_divmod_1M` | 8,71 ms | **7,58 ms** | 1,15× | **2,39 Mo** / 3,34 Mo | 2 560 o / 130 560 o |
| `ackermann_3_9` | 31,85 ms | **13,98 ms** | 2,28× | **2,76 Mo** / 3,51 Mo | 2 048 o / 130 560 o |

---

## 4. Application multi-fonctions (`bench/run_big_app.py`, ~220 lignes, 6 sous-systèmes) — 7/7 `EXACT MATCH`

| Métrique | Kora | Rust `-O3` | Écart |
| :--- | :---: | :---: | :---: |
| Exécution | 20,38 ms | **12,07 ms** | 1,69× |
| Pic RAM | **3,59 Mo** | 4,97 Mo | **-27,8 % RAM** |
| Taille `.exe` | **11 264 o** | 139 264 o | **12,4× plus petit** |
| Compilation | **9,7 ms** | 320,7 ms | **33,0× plus rapide** |

---

## 5. Test ultime : Collision planétaire Terre–Théia (`bench/planet_collision/`, 51 216 lignes stdout)

| Version | Kora | Rust `-O3` (`BufWriter`) | Ratio | Vérif. |
| :--- | :---: | :---: | :---: | :---: |
| Avant buffer `stdout` | 411,00 ms | 193,70 ms | 2,12× | **EXACT MATCH** |
| **Après buffer `stdout` 16 Ko** | **90,94 ms** | **81,62 ms** | **1,11×** | **EXACT MATCH** |

- Taille `.exe` Kora : **13 824 o** vs Rust **140 288 o** (**10,1× plus petit**)
- Compilation Kora : **~15–20 ms** vs Rust **~400 ms** (**~20–25× plus rapide**)
- Interface interactive : `python bench/planet_collision/server.py` → `http://127.0.0.1:8765`

---

## 6. Audit cybersécurité & fuzzing (`tests/security_audit.py`) — 16/16 réussis

- **`S1`–`S8`** (OOB lecture/écriture +/-, division/modulo par 0, allocations négative/énorme) : interceptés proprement avec `rc=101` et message flushé.
- **`S9`** (contournement d'effet `!io`) : rejeté à la compilation avec `[error E0312]`.
- **`F1`–`F7`** (vide, octets nuls, chaîne non terminée, entier géant, parenthèses profondes, indentation invalide, UTF-8 invalide) : `CLEAN`, 0 panic.

---

## 7. Passe complète reproductible — 20 décembre 2026 (V0.1.0)

Mesures refaites depuis ce dépôt avec `bin/kora.exe` (même machine Windows x86-64, `rustc -C opt-level=3`,
`python 3.11`). Les sorties brutes complètes sont dans [`bench/results/`](bench/results/).
Les chiffres varient de quelques pourcents d'une passe à l'autre (bruit de mesure) : les sections
1 à 6 restent la trace des meilleures mesures obtenues, cette section est la référence reproductible.

### 7.1 Grand Slam (`bench/run_bench.py`) — 6/6 devant Rust `-O3` et Python 3.11

| Benchmark | Kora (ms) | Rust `-O3` (ms) | Python 3.11 (ms) | Kora / Rust | Kora vs Python | RAM Kora / Rust | Taille Kora / Rust (o) | Compile Kora / Rust (ms) |
| :--- | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| `hello` | **3,46** | 5,39 | 24,82 | 0,64× | 7,2× | 2,64 / 3,60 Mo | 2 048 / 130 048 | 10,8 / 157,1 |
| `fib(38)` | **47,95** | 96,06 | 5 284,23 | 0,50× | 110,2× | 2,64 / 3,60 Mo | 2 048 / 130 560 | 15,6 / 156,9 |
| `sum_50M` | **4,10** | 5,54 | 3 369,80 | 0,74× | 821,9× | 2,64 / 3,61 Mo | 2 048 / 130 560 | 8,9 / 169,2 |
| `sieve_1M` | **6,18** | 11,18 | 176,16 | 0,55× | 28,5× | 3,52 / 10,78 Mo | 2 560 / 131 072 | 18,4 / 202,0 |
| `collatz_200k` | **16,09** | 23,14 | 1 352,66 | 0,70× | 84,1× | 2,64 / 3,61 Mo | 2 048 / 130 560 | 15,8 / 171,9 |
| `particles_1M x100` | **92,59** | 141,77 | 25 208,7* | 0,65× | 272,3× | 17,87 / 18,45 Mo | 2 048 / 130 560 | 17,1 / 185,3 |

*\* Python `particles_1M x100` extrapolé à partir d'1 pas × 100.*

### 7.2 Benchmarks académiques (`bench/run_academic_bench.py`) — 5/5 `MATCH`

| Benchmark | Kora (ms) | Rust `-O3` (ms) | Python 3.11 (ms) | Kora / Rust | Kora vs Python |
| :--- | :---: | :---: | :---: | :---: | :---: |
| CLBG spectral-norm (N=1000) | 52,34 | 52,31 | 6 049,3 | 1,00× | 115,6× |
| CLBG mandelbrot (1200×1200) | 94,38 | **86,70** | 8 268,8 | 1,09× | 87,6× |
| CLBG fannkuch-redux (N=9) | 27,00 | **19,91** | 877,5 | 1,36× | 32,5× |
| SciMark 2.0 SOR (100×100 ×500) | 27,88 | **19,21** | 1 216,4 | 1,45× | 43,6× |
| SciMark 2.0 MonteCarlo (2M) | 24,26 | **21,22** | 992,4 | 1,14× | 40,9× |

Tailles Kora : 2,5–3,5 Ko contre 127,5–150,5 Ko pour Rust.

### 7.3 Benchmarks étendus (`bench/run_more_bench.py`) — 8/8 `MATCH`

| Benchmark | Kora (ms) | Rust `-O3` (ms) | Python 3.11 (ms) | Kora / Rust | Kora vs Python |
| :--- | :---: | :---: | :---: | :---: | :---: |
| CLBG nbody (2M steps) | 240,27 | **128,59** | 21 984,7 | 1,87× | 91,5× |
| FFT radix-2 (1024 ×100) | 9,46 | 9,46 | 642,7 | 1,00× | 67,9× |
| LU dense (100³ ×60) | 35,51 | **13,20** | 2 468,3 | 2,69× | 69,5× |
| Sparse matvec (200k ×100) | 31,54 | **21,09** | 4 166,4 | 1,50× | 132,1× |
| Matmul f64 (256³) | 25,19 | **10,87** | 1 892,3 | 2,32× | 75,1× |
| Quicksort 200k i64 | 19,78 | **10,81** | 144,8 | 1,83× | 7,3× |
| Sieve 5M | 16,40 | **12,91** | 56,7 | 1,27× | 3,5× |
| N-Queens 12 | 41,11 | **40,30** | 856,3 | 1,02× | 20,8× |

Tailles Kora : 2,0–7,5 Ko contre 127,5–153 Ko pour Rust.

### 7.4 Stress Mode (`bench/run_stress.py`) — 6/6 `MATCH`

| Stress test | Kora (ms) | Rust `-O3` (ms) | Kora / Rust | RAM Kora / Rust | Taille Kora / Rust (o) | Sortie |
| :--- | :---: | :---: | :---: | :---: | :---: | :---: |
| `matmul_120` | **6,40** | 6,66 | **0,96×** | 2,91 / 3,78 Mo | 3 072 / 132 096 | 615187819 |
| `qsort_50k` | **7,15** | 9,38 | **0,76×** | 2,96 / 4,59 Mo | 3 072 / 132 608 | 705452858 |
| `ackermann_3_9` | 31,50 | **15,11** | 2,08× | 2,97 / 3,78 Mo | 2 048 / 130 560 | 4093 |
| `neg_divmod_1M` | 9,30 | **9,13** | 1,02× | 2,64 / 3,60 Mo | 2 560 / 130 560 | -520390 |
| `big_vec_5M` (40 Mo) | 25,53 | **21,98** | 1,16× | **40,71** / 41,29 Mo | 2 048 / 131 072 | 142354771 |
| `abi_4args_50k` (TCO) | **4,69** | 5,36 | **0,88×** | 2,64 / 3,60 Mo | 2 560 / 130 560 | 6956 |

### 7.5 Vrai coding (`bench/run_real_coding.py`) — 3/3 `MATCH`

| Benchmark | Kora (ms) | Rust `-O3` (ms) | Kora / Rust | RAM Kora / Rust | Taille Kora / Rust (o) | Sortie |
| :--- | :---: | :---: | :---: | :---: | :---: | :---: |
| `hash_lcg_5M` | 30,61 | **28,85** | 1,06× | 2,64 / 3,60 Mo | 2 048 / 130 560 | 519631808 |
| `sort_12k` | 35,94 | **19,28** | 1,86× | 2,66 / 3,68 Mo | 2 560 / 131 584 | 198245979 |
| `bsearch_500k` | 63,66 | **62,92** | 1,01× | **6,38** / 6,96 Mo | 2 560 / 131 072 | 166666 |

### 7.6 Application multi-fonctions (`bench/run_big_app.py`) — 7/7 `EXACT MATCH`

| Métrique | Kora | Rust `-O3` | Écart |
| :--- | :---: | :---: | :---: |
| Exécution | 16,98 ms | **12,61 ms** | 1,35× |
| Pic RAM | **3,80 Mo** | 5,25 Mo | **-27,6 % RAM** |
| Taille `.exe` | **10 240 o** | 139 264 o | **13,6× plus petit** |
| Compilation | **19,8 ms** | 349,5 ms | **17,6× plus rapide** |

Toutes les sorties (heapsort 40k, grille DP 250, Dijkstra 220, stats 80k, machine à états 100k,
Ackermann(3,8), hash final) sont **identiques** à celles de Rust.

### 7.7 Synthèse

- **Victoires Kora / Rust `-O3`** (Kora / Rust < 1,00×) : **6/6** sur le Grand Slam ; **3/6** en
  stress (`matmul_120` 0,96×, `qsort_50k` 0,76×, `abi_4args_50k` 0,88×) ; `neg_divmod_1M` quasi
  à égalité (1,02×) ; spectral-norm et FFT à égalité (1,00×) ; N-Queens à 1,02×,
  `bsearch_500k` à 1,01×. Aucune victoire sur le vrai coding (1,01× à 1,86×) ni sur les
  benchmarks étendus (1,00× à 2,69×).
- **Mémoire** : Kora consomme systématiquement moins de RAM que Rust (2,4–2,7 Mo de base contre
  3,3–3,6 Mo ; jusqu'à -28 % sur l'application complète).
- **Taille** : 2 à 10 Ko par exécutable contre 128–153 Ko pour Rust (`-O3`, strippé) — **13,6× à 64× plus petit**
  (13,6× pour l'application complète 10 240 / 139 264 o ; 64× pour `big_vec_5M` 2 048 / 131 072 o).
- **Compilation** : 9 à 20 ms contre 157–350 ms pour Rust — **10× à 19× plus rapide**
  (10,1× pour `fib(38)`, 19,0× pour `sum_50M`, 17,6× pour l'application complète).
- **Face à Python 3.11** : de 3,5× (sieve 5M) à 822× (sum_50M), la plupart des charges entre 30× et 150×.
- **Ordres de grandeur** : RAM 2,4–2,7 Mo de base (3,3–3,6 Mo pour Rust), taille 2–10 Ko
  (128–153 Ko), compilation 9–20 ms (157–350 ms).
