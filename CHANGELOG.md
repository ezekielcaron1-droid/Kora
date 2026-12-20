# Changelog

Toutes les évolutions notables de Kora. Format inspiré de [Keep a Changelog](https://keepachangelog.com/fr/1.1.0/).

## [0.1.0] — 2026-12-20

Première version publique. Le langage, le compilateur, la VM, le backend natif et les
bibliothèques intégrées sont fonctionnels.

### Langage
- Syntaxe indentée (4 espaces), commentaires `#`, fonctions `fn`, `let` / `let mut`, `if` / `elif` / `else`, `while`, `for i in a..b`, `for p in table`, `break`, `continue`, `return`, `region`, `requires` (parsé).
- Types `i64`, `f64`, `f32`, `bool`, `str`, `unit`, `vec[T]`, `table[T]` (Struct-of-Arrays), `type Nom` (structures), conversion `as`.
- Système d'effets : fonctions pures par défaut, `!io`, `!alloc`, `!mut` déclarés et vérifiés (`E0312`).
- Opérateurs bit à bit `& | ^ << >>`, décalage droit arithmétique, priorités façon Python, `elif`, `and` / `or` / `not`.
- Littéraux entiers décimaux, hexadécimaux `0xFF`, binaires `0b1010`, octaux `0o17`, flottants scientifiques `1.5e-3`.
- Chaînes : `+` (concaténation), `*` (répétition), six comparaisons, échappements `\n \r \t \0 \" \\`.
- 11 builtins chaîne : `str_find`, `str_starts_with`, `str_ends_with`, `str_cmp`, `str_upper`, `str_lower`, `str_trim`, `str_repeat`, `str_char`, `str_code`, `str_from_code`.
- `min` / `max` sur `i64`, `f64` et `str`.

### Compilateur et runtime natif
- Compilateur écrit en Rust : lexer, parseur (garde anti-débordement de pile à 100 niveaux), analyse sémantique à effets, formateur canonique (`kora fmt`), export AST JSON (`kora ast`), rapport de coût (`kora cost`), mode `--json` pour les IA.
- Backend x86-64 PE32+ écrit de zéro, **sans CRT ni bibliothèque externe** : exécutables de 2 à 10 Ko.
- Allocation de registres Win64 callee-saved (`rbx`, `rsi`, `rdi`, `r12`–`r15`, `XMM6`–`XMM15`), inlining des fonctions pures, optimisation d'appels terminaux, passage d'arguments zéro-spill, propagation de constantes.
- Vérifications à l'exécution : index hors bornes, division/modulo par zéro, allocation invalide → panic propre (`rc=101`) avec vidage du tampon `stdout`.
- `vec` et `table` libérés automatiquement en fin de portée (RAII `VirtualFree`), tampon `stdout` de 16 Ko en `.bss`.
- VM complète (`kora run`) alignée sur le natif (mêmes opérateurs, mêmes builtins et mêmes messages).
- 6 suites de benchmarks comparant Kora à Rust `-O3` et Python 3.11 (voir `BENCHMARKS.md`).

### Win32 (FFI natif)
- Table d'imports multi-DLL : `kernel32`, `user32`, `gdi32`, `comdlg32` (46 fonctions), filtrée sur les fonctions réellement utilisées ; binaires console inchangés.
- Sous-système PE automatique : CUI (3) par défaut, WINDOWS (2) dès qu'un import hors kernel32 est utilisé.
- Builtins FFI : `win("Nom", args...)`, `mem_alloc`, `mem_load64/32/8`, `mem_store64/32/8`, `fn_addr("nom")`, `ptr_str(ptr)`.
- Les fonctions Kora suivent l'ABI Windows x64 complète et peuvent être passées comme callbacks (`WNDPROC`).

### Tests
- `tests/test_batteries.py` : 11 programmes natif + VM comparés à Python, tests de panics.
- `tests/security_audit.py` : 16 cas (8 attaques mémoire/arithmétiques, contournement d'effet, 7 entrées malformées).
- Suites de benchmarks : `bench/run_bench.py`, `run_academic_bench.py`, `run_more_bench.py`, `run_stress.py`, `run_big_app.py`, `run_real_coding.py`.
