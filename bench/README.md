# bench/ — benchmarks reproductibles

Toutes les mesures comparent **Kora** (backend natif `kora build`) à **Rust `-O3`**
(`rustc -C opt-level=3`) et, pour `run_bench.py`, à **Python 3.11**. Les résultats
consolidés sont dans [BENCHMARKS.md](../BENCHMARKS.md) ; les sorties brutes de la dernière
passe sont dans [`results/`](results/).

## Prérequis

- Python 3.10+ (mesure temps, RAM via `GetProcessMemoryInfo`, compilation).
- `rustc` dans le `PATH` pour les références Rust (`rustup`).
- Le compilateur Kora : `kora/target/release/kora.exe` (après `cargo build --release` ou
  `scripts/build.ps1`) ou à défaut `bin/kora.exe` (reconstruit par `scripts/build.ps1`).
- **Lancer les scripts depuis la racine du dépôt** : `python bench/run_bench.py`.

Les binaires générés vont dans `build/` (ignoré par git).

## Suites

| Script | Contenu | Critère |
| :--- | :--- | :--- |
| `run_bench.py` | Grand Slam : `hello`, `fib(38)`, `sum_50M`, `sieve_1M`, `collatz_200k`, `particles_1M x100` | 6/6 vs Rust `-O3` et Python 3.11 |
| `run_academic_bench.py` | CLBG / SciMark : mandelbrot, fannkuch-redux, SOR, MonteCarlo, nbody, FFT, LU… | sorties comparées |
| `run_more_bench.py` | nbody, FFT, LU, sparse mat-vec, matmul f64 256³, quicksort 200k, sieve 5M, N-Queens 12 | 8/8 `MATCH` |
| `run_stress.py` | big_vec 5M (40 Mo), ABI 4 args (TCO), qsort 50k, matmul 120, neg_divmod, Ackermann(3,9) | 6/6 `MATCH` |
| `run_big_app.py` | application multi-fonctions (~220 lignes, 6 sous-systèmes), sortie hachée | 7/7 `EXACT MATCH` |
| `run_real_coding.py` | `bsearch_500k`, `hash_lcg_5M`, `sort_12k` | 3/3 `MATCH` |
| `planet_collision/` | collision Terre–Théia (51 216 lignes de sortie) + interface web interactive (`server.py` → http://127.0.0.1:8765) | `EXACT MATCH` |

Les charges de travail `.kora`, `.rs` et `.py` correspondantes sont dans `bench/`,
`bench/stress/`, `bench/real_coding/` et `bench/planet_collision/`.

## Régénérer les résultats

```powershell
# Depuis la racine du depot
python bench\run_bench.py
python bench\run_academic_bench.py
python bench\run_more_bench.py
python bench\run_stress.py
python bench\run_big_app.py
python bench\run_real_coding.py
```

Ou tout d'un coup : `.\scripts\test.ps1 -Bench` (ou `test.bat -Bench`).
