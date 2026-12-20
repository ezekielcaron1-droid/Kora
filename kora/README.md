# kora/ — le compilateur Kora

Compilateur écrit en Rust (édition 2021, **aucune dépendance externe**). Point d'entrée :
`src/main.rs`. Compilation : `cargo build --release` (binaire `target/release/kora.exe`).

## Pipeline

```
source .kora
  -> lexer.rs      jetons (indentation, littéraux, chaînes, opérateurs)
  -> parser.rs     AST (descente récursive, garde de profondeur 100)
  -> sema.rs       types, effets (!io/!alloc/!mut/!ffi), diagnostics E0xxx, statistiques de coût
  -> vm.rs         exécution interprétée (kora run)
  -> x64_pe.rs     génération x86-64 + assemblage PE32+ sans CRT (kora build)
  -> fmt.rs        formateur canonique (kora fmt)
  -> json.rs       utilitaires d'échappement JSON (--json)
```

| Fichier | Lignes (env.) | Rôle |
| :--- | :---: | :--- |
| `x64_pe.rs` | ~7 000 | backend natif : encodeur x86-64, allocation de registres, helpers runtime, table d'imports multi-DLL, PE32+ |
| `sema.rs` | ~1 100 | analyse sémantique, signatures des builtins, effets, rapport de coût |
| `parser.rs` | ~800 | parseur et AST |
| `vm.rs` | ~700 | machine virtuelle (parité de sortie avec le natif) |
| `lexer.rs` | ~600 | lexer |
| `fmt.rs`, `ast.rs`, `main.rs`, `json.rs` | — | formateur, AST, CLI, JSON |

## Commandes CLI

```
kora check <file.kora> [--json]   vérifie types, effets et coût mémoire
kora cost  <file.kora> [--json]   analyse boucles vectorisables et allocations
kora ast   <file.kora> [--json]   exporte l'AST en JSON
kora fmt   <file.kora>            formate en syntaxe canonique (stdout)
kora run   <file.kora>            exécute via la VM
kora build <file.kora> -o out.exe compile en PE32+ Windows x86-64 natif (0 CRT)
```

## Modifier le compilateur

1. Éditer `src/*.rs`.
2. `cargo build --release --manifest-path kora/Cargo.toml` (ou `.\build.bat` à la racine,
   qui met aussi à jour `bin\kora.exe`).
3. `python tests\test_batteries.py`, `python tests\test_typecheck.py`,
   `python tests\security_audit.py`, `python tests\test_differential.py` puis les benchmarks
   (`bench\`).

Points d'entrée utiles dans `x64_pe.rs` :
- `KERNEL32_IMPORTS`, `USER32_IMPORTS`, `GDI32_IMPORTS`, `COMDLG32_IMPORTS` et
  `win32_slot()` : fonctions Win32 appelables par `win("Nom", ...)`.
- `compile_expr()` (bras `Expr::Call`) : compilation des builtins (`print`, chaînes,
  `win`, `mem_*`, `fn_addr`, `ptr_str`…).
- `build_pe()` : construction du PE (sections, imports, sous-système CUI/GUI, relocations).
- `emit_batteries_helpers()` et suivants : helpers runtime (chaînes, `exp`/`ln`/`pow`, …),
  émis uniquement s'ils sont référencés (dead-helper stripping).

Voir [docs/02-ARCHITECTURE-TECHNIQUE.md](../docs/02-ARCHITECTURE-TECHNIQUE.md),
[docs/07-WIN32-FFI.md](../docs/07-WIN32-FFI.md) et
[docs/08-REFERENCE-LANGAGE.md](../docs/08-REFERENCE-LANGAGE.md).
