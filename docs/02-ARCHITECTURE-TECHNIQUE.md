# 02 — Architecture technique

## 1. Vue d'ensemble du pipeline

Le compilateur est conçu comme une chaîne modulaire et déterministe, sans état caché :

```
Code source (.kora)
   │
   ▼
[1] Lexer + Formatter canonique (indents ou blocs simples, tokens typés)
   │
   ▼
[2] Parser LL(1) / Pratt  ──► AST structuré (exportable en --json)
   │
   ▼
[3] Analyseur sémantique :
      • Inférence de types locale (Hindley-Milner restreint + shapes)
      • Vérificateur d'effets (!io, !alloc, !mut, !gpu)
      • Vérificateur de contrats (requires / ensures / bornes)
      • Vérificateur de régions & ownership (sans syntaxe de lifetime)
   │
   ▼
[4] HIR (High-Level IR) : désucrage, résolution de traits, abaissement SoA
   │
   ▼
[5] SSA IR (Kora-IR) : représentation maison propre, typée et annotée effets/régions
   │
   ▼
[6] Passes d'optimisation ciblées :
      • Escape Analysis (promotion stack / région)
      • FBIP / Reuse Analysis (réutilisation mémoire en place)
      • Loop Fusion & Dead-Code Elimination (grâce à la pureté par défaut)
      • Vectorisation automatique SIMD (AVX2 / SSE4 / NEON)
      • Bounds-Check Elimination (prouvée par contrats et plages)
   │
   ▼
[7] Backends (stratégie duale) :
      • Backend A : Bytecode rapide / VM (REPL, scripts, tests instantanés)
      • Backend B : Générateur natif AOT (exécutable léger sans runtime lourd)
      • Backend C (optionnel futur) : C / LLVM / WASM / PTX-GPU
```

---

## 2. Gestion mémoire : plus léger que Rust, sans la complexité des lifetimes

### Modèle à 3 niveaux (hiérarchie de coût décroissante)

1. **Stack / Registres (par défaut)**
   - Tous les types scalaires et petites structures immuables vivent directement en registres ou sur la pile.
   - Zéro allocation heap, zéro indirection.

2. **Régions lexicales / Arènes automatiques (`region`)**
   - Un bloc de travail temporaire (ex. parser une requête, traiter une frame, construire un AST) reçoit une arène mémoire contiguë.
   - Allouer = incrémenter un pointeur (1 cycle CPU).
   - Libérer = remettre le pointeur au début à la fin du bloc (O(1), zéro fragmentation, pas de destructeurs en cascade).
   - L'analyse d'échappement interdit qu'une référence vers une région survive à la sortie de cette région.

3. **Ownership affine + FBIP (Functional But In-Place)**
   - Pour les données dynamiques qui survivent à une portée (`str`, `bytes`, `vec`, `tensor`), chaque valeur possède un propriétaire unique.
   - Quand le compilateur prouve qu'une valeur est utilisée pour la dernière fois avant d'en construire une nouvelle du même format (modèle *Perceus*), il **réutilise directement son bloc mémoire en place**.
   - Résultat : code aussi simple à lire qu'en langage fonctionnel/Python, mais empreinte mémoire et vitesse comparables à du C écrit à la main.

### Pourquoi les binaires seront plus petits que Rust ?
- Pas de runtime lourd ni de tables de déroulement d'exceptions (`unwind`) par défaut : les erreurs passent par des retours de valeur.
- Polymorphisme contrôlé : spécialisation uniquement sur les types chauds (ou partage de représentation pour les types de même taille), limitant l'explosion de code due à la monomorphisation.
- Pas de formatage/panic verbeux embarqué dans un binaire minimal.

---

## 3. Système de types, formes (`shape`) et données orientées cache

### Types primitifs
- Entiers signés/non signés : `i8..i64`, `u8..u64`, `int` (alias ergonomique `i64` ou largeur bornée).
- Flottants : `f16`, `f32`, `f64`.
- Autres : `bool`, `byte`, `char`, `str` (UTF-8 immuable / slice), `bytes`.

### Conteneurs orientés performance
- `vec[T]` : tableau dynamique contigu (AoS standard).
- `table[T]` : **Struct-of-Arrays (SoA) natif**. Chaque champ de `T` est stocké dans son propre tampon contigu aligné (32/64 octets), idéal pour le cache L1/L2 et le SIMD.
- `tensor[f32, M, N]` : tenseur avec dimensions symboliques vérifiées à la compilation (zéro crash de *shape mismatch* à l'exécution comme en PyTorch/NumPy).
- `option[T]` et `T | Err` : unions étiquetées compactes (optimisation *niche* pour éviter les octets gaspilleurs).

### Système d'effets (clé de la vitesse et de la sécurité IA)
Une fonction est **pure par défaut** (aucun effet de bord, aucun I/O, aucune allocation heap cachée) :
- `!io` : accès système de fichiers, réseau, console.
- `!alloc` : allocation hors pile/arène locale.
- `!mut` : mutation d'état externe passé en paramètre `mut`.
- `!gpu` : exécution/transfert sur accélérateur.

Un agent IA ou un humain voit immédiatement ce qu'une fonction peut faire en lisant **sa seule signature**.

---

## 4. Stratégie backend réaliste (« from scratch » sans se bloquer)

Écrire de zéro un optimiseur machine rivalisant avec LLVM prend des années. La bonne architecture découple le **front-end / IR / optimiseurs métier** du **backend d'émission** :

1. **Phase 1 (V0.1)** : VM bytecode registre écrite de zéro en Rust — permet de tester la syntaxe, les types, les régions, les effets et le REPL immédiatement.
2. **Phase 2 (V0.2)** : Premier backend natif AOT (émetteur x86-64 Windows PE / Linux ELF minimal *from scratch*, ou option Cranelift pour accélérer la validation avant de remplacer par notre backend natif pur).
3. **Phase 3 (V0.3)** : Émission directe d'instructions SIMD (SSE4.2 / AVX2) et optimisations de boucles sur notre SSA IR maison + FFI C propre.
4. **Phase 4 (V1.0)** : Auto-hébergement (*self-hosting*) du compilateur en Kora + benchmark continu contre `rustc -O` et `clang -O3`.

> **Avantage majeur** : toutes les optimisations différenciantes (SoA, élimination d'aliasing, arènes, FBIP, fusion de boucles, vérification de shapes) vivent dans **notre** SSA IR et profitent à tous les backends.

**État implémenté (V0.1)** : le backend natif x86-64 est écrit de zéro dans `kora/src/x64_pe.rs` (aucun Cranelift) et vise deux formats avec le même code machine (ABI Win64 interne) : **PE32+ Windows** sans CRT (table d'imports kernel32/user32/gdi32/comdlg32) et **ELF64 Linux** sans libc (`kora/src/elf_linux.rs`, `kora build --target linux`) où chaque import kernel32 est remplacé dans l'IAT par un shim en appels système directs (`read`, `write`, `openat`, `fstat`, `mmap`, `munmap`, `clock_gettime`, `nanosleep`, `exit_group`…). L'ELF produit est un `ET_EXEC` à un seul segment `PT_LOAD`, sans `PT_INTERP` ni `PT_DYNAMIC`. Voir [docs/08-REFERENCE-LANGAGE.md](08-REFERENCE-LANGAGE.md) § 13 bis.

---

## 5. Stratégie d'auto-hébergement (Self-Hosting)

Le compilateur d'amorçage (Phase 1–3) est écrit en Rust (`rustc` est déjà installé sur cette machine, rapide, sûr et sans dépendance C).
L'architecture reste strictement simple et modulaire pour qu'en Phase 4, le compilateur puisse être réécrit en Kora et se compiler lui-même (test ultime de maturité, de performance et de compacité mémoire).
