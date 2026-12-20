# Contribuer à Kora

Merci de l'intérêt porté à Kora ! Le projet est jeune (V0.1) et les contributions sont
bienvenues : corrections, nouveaux builtins, nouvelles fonctions Win32, benchmarks,
documentation, exemples.

## Prérequis

- **Windows x86-64** (le backend natif produit des PE32+ Windows ; les tests et benchmarks
  utilisent l'API Win32).
- **Rust** stable (`rustup`, https://rustup.rs) pour compiler `kora/`.
- **Python 3.10+** pour les tests et les benchmarks.
- Optionnel : `rustc` pour les benchmarks comparatifs (déjà fourni par Rust).
- Aucun compilateur C n'est nécessaire.

## Mise en route

```powershell
git clone https://github.com/ezekielcaron1-droid/Kora.git
cd Kora
.\build.bat                # = cargo build --release + copie vers bin\kora.exe
.\test.bat                 # tests fonctionnels (batteries, audit sécurité)
.\test.bat -Bench          # ajoute les benchmarks comparatifs Rust/Python
```

Sans Rust, `bin\kora.exe` fonctionne immédiatement.

## Organisation du dépôt

| Chemin | Contenu |
| :--- | :--- |
| `kora/` | compilateur (Rust) : lexer, parseur, sema, VM, backend x86-64 (PE32+ Windows et ELF64 Linux), formateur, CLI |
| `bin/` | binaire local `kora.exe` reconstruit par `scripts/build.ps1` (non versionné ; publié dans les releases) |
| `apps/` | applications écrites en Kora (`calculateur_capacites.kora`, `calculateur_capacites_v2.kora`) |
| `examples/` | petits programmes d'exemple `.kora` |
| `docs/` | vision, architecture, syntaxe, roadmap, décisions, batteries, Win32 FFI, référence |
| `tests/` | `test_batteries.py`, `test_typecheck.py`, `security_audit.py`, `test_differential.py`, `test_linux.py` |
| `bench/` | charges de travail et scripts de benchmark (`bench/results/` = sorties brutes) |
| `scripts/` | `build.ps1`, `test.ps1`, `package.ps1`, `download.ps1` |
| `BENCHMARKS.md` | résultats consolidés |
| `CHANGELOG.md` | historique des versions |

## Règles de style

- **Français** pour les messages du compilateur, la documentation et les commentaires.
- Rust : `cargo fmt` et `cargo clippy` si disponibles ; pas de dépendance externe dans
  `kora/Cargo.toml` (le compilateur doit rester autonome et rapide à compiler).
- Python (tests/bench) : bibliothèque standard uniquement.
- `.kora` : fichiers encodés **UTF-8 sans BOM**, fins de ligne LF, indentation 4 espaces.

## Ajouter un builtin

1. `kora/src/sema.rs` : enregistrer la signature (`fns.insert(...)`) avec ses effets et
   son type de retour ; si le builtin est variadique, ajuster le contrôle d'arité dans
   `check_expr`.
2. `kora/src/x64_pe.rs` : compiler l'appel dans `compile_expr` (branche `Expr::Call`) et,
   si besoin, ajouter le type inféré dans `infer_expr_type`. Un helper runtime éventuel
   doit être émis uniquement s'il est référencé (dead-helper stripping dans
   `compile_to_pe`).
3. `kora/src/vm.rs` : ajouter le cas correspondant pour garder la parité `kora run`.
4. `kora/src/lexer.rs` / `parser.rs` / `fmt.rs` si de la nouvelle syntaxe est introduite.
5. Ajouter un cas dans `tests/test_batteries.py` (natif + VM contre une attente Python),
   relancer les tests et vérifier que les tailles des binaires console n'ont pas bougé.

## Ajouter une fonction Win32

Dans `kora/src/x64_pe.rs`, ajouter le nom dans le bon tableau (`KERNEL32_IMPORTS`,
`USER32_IMPORTS`, `GDI32_IMPORTS` ou `COMDLG32_IMPORTS`) et mettre à jour la longueur
`[&str; N]`. C'est tout : le slot, la table d'imports (filtrée sur les fonctions utilisées)
et le sous-système PE (CUI → GUI) suivent automatiquement.

## Backend Linux (ELF64)

Le codegen x86-64 de `x64_pe.rs` est partagé par les deux cibles : seuls les appels IAT
(`FF 15`) changent de destination. Pour la cible Linux, `elf_linux.rs` fournit les shims des
16 imports kernel32 (appels système directs) et l'assemblage ELF64. Un nouveau builtin ou
helper qui passe par un import kernel32 existant fonctionne donc aussi en ELF ; s'il utilise
la FFI Win32 (`win(...)`), il reste réservé à Windows. Valider sur un hôte Linux avec
`python3 tests/test_linux.py` (job CI `linux-test`) ; sur hôte non Linux, le script rend 0
avec `SKIP`.

## Avant une pull request

- `.\test.bat` passe (0 échec).
- Backend Linux touché (`x64_pe.rs`, `elf_linux.rs`, `main.rs`) : `python3 tests/test_linux.py`
  passe sur un hôte Linux (ou la CI `linux-test`).
- Les benchmarks ne régressent pas (`.\test.bat -Bench` ou `python bench\run_bench.py`).
- `docs/08-REFERENCE-LANGAGE.md` / `CHANGELOG.md` mis à jour si le langage ou la CLI change.
- Un binaire console simple garde sa taille (`hello` = 2 048 octets).

## Publier une version

1. Mettre à jour `CHANGELOG.md` et la version dans `kora/Cargo.toml`.
2. Rédiger les notes dans `.github/release-notes/v<version>.md` (titre, points clés, contenu
   de l'archive, démarrage rapide). Ce fichier devient le texte de la release GitHub.
3. Commiter, puis pousser le tag :

```powershell
git tag -a v0.2.0 -m "Kora v0.2.0"
git push origin v0.2.0
```

Le workflow `.github/workflows/release.yml` reconstruit le compilateur, lance les tests,
fabrique l'archive (`scripts\package.ps1`) et publie la release avec le zip, son `.sha256`
et `bin/kora.exe`. Le nom affiché est `Kora v<version>`.

## Signaler un bug

Ouvrez une issue sur https://github.com/ezekielcaron1-droid/Kora/issues avec :
- le programme `.kora` minimal qui reproduit le problème,
- la commande lancée (`kora build`, `kora run`, `kora check`…),
- le résultat attendu et le résultat obtenu (texte ou capture).
