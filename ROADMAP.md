# Feuille de route de Kora

Synthèse des retours externes (quatre relectures du dépôt en décembre 2026) et de l'état
réel du code, vérifié par la suite de tests. La référence du langage à jour reste
[`docs/08-REFERENCE-LANGAGE.md`](docs/08-REFERENCE-LANGAGE.md).

## Déjà fait (v0.1.0 → v0.5.0)

- **v0.5.0 (langage, outillage et VM à bytecode)** : fonctionnalités de langage en VM
  (enums/`match`/`Option`/`Result`, génériques, structures, tuples, slices, modules `mod`/`pub`,
  closures, `defer`, `const`, destructuration, interpolation) ; **FFI C portable `extern "C"`**
  (PE32+ via `ucrtbase.dll`, ELF dynamique `libc`/`libm` avec trampolines ABI Win64 → SysV) ;
  serveur **LSP** `kora lsp` (diagnostics, survol, complétion, formatage) ; **symboles de
  debug** `kora build -g|--debug` (table COFF pour PE32+, DWARF v4 + `.symtab` pour ELF64,
  statique et dynamique) ; **stdlib étendue** (VM uniquement, refus natif explicite : chemins
  `path_join`/`path_basename`/`path_dirname`/`path_ext`, hasard
  `random_seed`/`random_int`/`random_f64`, `unix_ms`, `json_escape`, `format_f64` ;
  collections `map_*`/`set_*`/`queue_*` ; JSON plat `json_valid`/`json_has`/`json_get_str`/
  `json_get_int` ; réseau TCP client `net_*`) ; **VM à bytecode** (premier jet : sous-ensemble
  noyau compilé en instructions avec repli à parité sur l'interpréteur d'AST, `kora run` ;
  pas de JIT, `tests/test_bytecode.py` 111 cas) ; **tests intégrés** `kora test` (fonctions
  `test_*` exécutées en VM isolée, `requires`/panics = échec, sortie `print` capturée,
  `tests/test_kora_test.py` 34 cas) ; **documentation generee** `kora doc` (Markdown ou HTML
  autonome depuis l'AST, docstrings = commentaires `#`, `tests/test_kora_doc.py` 46 cas).
  Voir CHANGELOG.md.
- **Restant à faire (listes v0.5.0)** : JIT et extension du bytecode au reste du langage ;
  natif : accès de champs hors motif, enums/`match`, génériques, structures, tuples, slices,
  closures, `defer`, destructuration, interpolation et équivalents natifs de la stdlib
  étendue ; stdlib : JSON typé imbriqué, serveur TCP ; réduction de la taille ELF ;
  SIMD/vectorisation réelle ; allocation de registres avancée ; packaging Linux/scoop/winget ;
  `kora test --watch`, `kora.toml`, `kora doc --serve` ; auto-hébergement ; macOS (Mach-O)
  et ARM64.

- **v0.4.0 (VM + DX)** : fast-paths VM alignés sur le natif (récursion pure forme `fib` :
  `kora run examples/fib.kora` ≈ 0,12 s ; boucle de Collatz ≈ 0,09 s ; sommes `for i in a..b
  { s += i }` O(1) ≈ 0,008 s) ; diagnostics avec extrait de code souligné (`^^^`) pour
  lexer/parseur/vérificateur ; `kora explain E0xxx` / `kora --explain E0xxx` (catalogue
  E0000-E0315) ; `for x in vec` compilé nativement (PE32+ et ELF64). Voir CHANGELOG.md.

- **v0.3.0 (durcissement, liste de corrections v0.2.0)** : compteur de profondeur d'appel
  natif (panic rc 101 à 10 000 appels, parité VM) ; littéral `-9223372036854775808`
  (`i64::MIN`) ; `fn_addr(main)` → erreur ciblée `E0307` ; PE `.rdata` en lecture seule ;
  `DllCharacteristics = NX_COMPAT` ; `SetConsoleOutputCP(65001)` au démarrage Windows (shim
  no-op ELF) ; `kora.exe.sha256` publié dans la release ; docs/07 en `!io !ffi` ; README
  Grand Slam avec astérisques « passes dédiées ».
- **Restant à faire (relevé dans les listes v0.3.0)** : horloge `QueryPerformanceCounter`
  (résolution ~15,6 ms de `GetTickCount64`), découpage ELF en deux segments `PT_LOAD`
  RX (texte + rodata) / RW (bss), tests unitaires Rust (`cargo test`), harnais de tests
  multi-plateforme (binaires `kora.exe` en dur), passes dédiées signalées par `kora cost`,
  test des callbacks Win32 sur un vrai Windows, fuzzing étendu, LSP (livré en v0.5.0),
  fonctionnalités de langage (génériques, enums + `match`, `Option`/`Result`, modules,
  closures, slices), FFI C portable, DWARF, JIT / VM rapide, binaires ARM64/Wasm.

- **Parité VM / natif sur les erreurs d'exécution** : index hors bornes (lecture et
  écriture), division et modulo par zéro, allocation invalide → même message
  `Kora panic: ...` et code de sortie `101` sur les deux backends
  (`tests/security_audit.py`, S1–S8).
- **Pile de la VM** : exécution sur un thread à pile de 64 Mo et profondeur d'appel limitée
  à 10 000 → `Kora panic: debordement de pile (recursion trop profonde)` au lieu d'un crash
  (R1-R2).
- **Pile du natif (v0.3.0)** : compteur de profondeur dans le `.bss` (`BSS_CALL_DEPTH_OFF`),
  incrémenté au prologue et décrémenté à l'épilogue (y compris fast-path récursif) ; au-delà
  de 10 000 appels actifs, même panic `Kora panic: debordement de pile (recursion trop
  profonde)` et code de sortie 101 que la VM, au lieu d'un segfault (rc 139) par débordement
  de la pile native. Validé par `tests/test_differential.py` (`rec(5000)` et `rec(20000)`).
- **Vérificateur de types appliqué** : annotations (`E0303`), affectations, éléments de
  `vec`, arguments (`E0307`), retours (`E0306`), opérateurs sur `str` (`E0304`), indices et
  tailles non entiers (`E0305`), tables non mutables (`E0201`), `requires` non booléen
  (`E0308`), FFI sans `!ffi` (`E0315`) ; 25 cas négatifs et 11 cas positifs dans
  `tests/test_typecheck.py`.
- **Conversion implicite `i64 → f64`** cohérente partout (variable annotée, affectation,
  argument, retour, fonction inlinée) sur les deux backends ; `f64 → i64` exige `as i64`.
- **Garde `n <= 1`** dans la passe Collatz du backend (le `bsf` sur 0 est indéfini).
- **Honnêteté des benchmarks** : les optimisations dédiées (déroulage des feuilles de `fib`,
  `bsf` pour Collatz, repliement de constantes de `sum_50M`) sont documentées dans
  `BENCHMARKS.md` ; ratios et totaux recalculés à partir des temps mesurés.
- **Fuzzing du compilateur** : 7 entrées malformées testées à chaque CI (F1–F7).
- **Sécurité documentée** : `SECURITY.md` (garanti / non garanti) et ce document.
- **`i64::MIN / -1`** : natif aligné sur la VM — division enveloppante (`i64::MIN`),
  `i64::MIN % -1` = `0`, pour `/`, `%` et `/=`, `%=` (helper `emit_div_mod_checked`) ; couvert
  par P1, P2, P3.
- **Bornes des `vec` en paramètre** : en-tête de longueur de 8 octets avant les données
  (`[ptr-8] = len`), relu dans le prologue natif ; `.len` / `len(v)` sur un `vec` natif
  fonctionnent aussi (S10, S11, P6, P7). Les tables SoA restent sans en-tête (alignement SIMD).
- **`requires` vérifié à l'exécution** (VM et natif, panic `precondition non respectee
  (requires)`, rc 101 ; fast paths et inlining désactivés pour ces fonctions ; condition
  non booléenne → `E0308`).
- **`region` effectif** : les `vec` alloués dans le bloc sont libérés en fin de bloc (sans
  double libération ; un saut hors du bloc laisse au pire une fuite jusqu'à l'épilogue).
- **Effet `!ffi` dédié** (`E0315`) pour `win`, `mem_*`, `fn_addr`, `ptr_str`.
- **Arguments CLI en VM** : `arg_count` / `arg_str` / `arg_int` (parité avec le natif pour
  `apps/calculateur_capacites_v2.kora`).
- **Backend natif honnête** : itération sur table hors motif vectorisé particules
  (`p.x += p.vx * 0.016 ; p.y += p.vy * 0.016`) et accès/écriture de champ
  non résolus → erreur de compilation explicite « backend natif » au lieu d'un no-op silencieux.
- **Tests différentiels natif ↔ VM** (`tests/test_differential.py`) : 18 extraits embarqués,
  3 constructions non supportées par le natif (rejet explicite + VM correcte), et les
  `examples/*.kora` / `apps/*.kora` du dépôt (sorties + codes de retour comparés ; SKIP
  documenté pour l'exemple d'erreur, la FFI et les VM trop lentes).
- **Binaire hors Git** : `bin/kora.exe` retiré du suivi (reconstruit par `scripts/build.ps1`,
  publié dans les releases GitHub et téléchargé par `scripts/download.ps1`).
- **Backend ELF x86-64 (Linux)** : `kora build --target linux` produit un ELF64 `ET_EXEC` sans
  libc (appels système directs via les shims de `kora/src/elf_linux.rs` : `read`/`write`/
  `openat`/`fstat`/`mmap`/`munmap`/`clock_gettime`/`nanosleep`/`exit_group`…), même codegen
  x86-64 que le PE32+. Builtins E/S, `env_get`, `arg_*`, `mem_*`/`fn_addr`/`ptr_str`,
  `now_ms`/`clock_ms`/`sleep_ms` ; `win(...)` refusé à la compilation (FFI Win32 réservée à
  Windows). Validé par `tests/test_linux.py` sur `ubuntu-latest` (différentiel vs VM, E/S,
  panics rc 101, rejet de `win()`, en-tête/format ELF).

## Priorité 1 — fiabilité du backend natif

- **Diagnostics plus riches** : extraits de code colorés, suggestions applicables
  (les champs `patch_line`/`patch_with` existent déjà dans `Diagnostic`).
- Tests unitaires Rust (`cargo test`) pour le lexer, le parseur et le vérificateur.
- Support natif générique des tables/structures (champs, `for p in table` quelconque,
  itération de table hors motif) : aujourd'hui refusé explicitement sauf le motif particules.
- Libération des chaînes construites à l'exécution (aujourd'hui jamais libérées).

## Priorité 2 — langage et outillage

- `ensures` (clauses de sortie) en complément de `requires` ; arène réelle pour `region`.
- `match`, `Result`/`Option`, gestion d'erreurs (`?`), modules/imports, génériques simples,
  closures.
- `%=`, `&=`, `|=`, `^=`, `<<=`, `>>=`.
- `vec` redimensionnables, `map`/`dict`, `str_split`, conversions `f64 ↔ str`.
- API Win32 Unicode (`*W`) en plus des versions ANSI `*A`.
- Affichage `stderr` distinct et `debug`/`assert`.
- Serveur de langage (LSP) et coloration syntaxique pour éditeurs.

## Priorité 3 — performance et portabilité

- SIMD réellement utilisé pour `f64` (aujourd'hui SSE2 scalaire pour les `f64`, SIMD pour
  les `f32` des tables SoA) ; vectorisation des boucles signalées par `kora cost`.
- Support d'autres architectures que x86-64 (ex. ARM64 Linux) ; le backend ELF x86-64 étant
  fait, la cible Linux est disponible via `kora build --target linux`.
- Auto-hébergement à terme (le compilateur est aujourd'hui écrit en Rust, sans dépendance).
- Réduire les optimisations spécifiques à un benchmark au profit de passes générales
  (spécialisation d'appels, force brute des défauts bien choisis).

## Ce qui n'est pas prévu à court terme

- Ramasse-miettes (les `vec`/`table` restent libérés par portée ; les chaînes ne sont
  toujours pas libérées).
- Bac à sable d'exécution : un programme Kora a les droits de l'utilisateur.
- Bibliothèque standard étendue hors des builtins listés dans `docs/08`.
