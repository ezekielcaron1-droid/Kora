# 01 — Vision, objectifs mesurables et compromis

## 1. Énoncé de l'objectif principal

Construire un langage généraliste et *data-oriented* qui réunit en un seul outil :

- la **simplicité d'écriture** de Python ;
- la **vitesse d'exécution et la sobriété mémoire** de C/Rust (et mieux sur les traitements massifs de données) ;
- la **prévisibilité machine** nécessaire pour que des IA génèrent, auditent et réparent du code de manière fiable dès le premier essai.

---

## 2. Vérité d'ingénierie : comment battre réellement C et Rust ?

Soyons lucides : C (`clang -O3`) et Rust (`rustc -O3`) génèrent déjà un code machine scalaire très proche de la limite du matériel grâce à des décennies d'optimisations LLVM.

On **ne bat pas** C et Rust en recopiant leur modèle avec une syntaxe plus jolie. On les bat là où **leurs règles historiques les empêchent d'optimiser automatiquement** :

1. **Aliasing mémoire** : En C, deux pointeurs peuvent pointer au même endroit, ce qui force le compilateur à être pessimiste (sauf usage manuel de `restrict`). En Kora, les valeurs sont **non-aliasées par défaut** (sémantique de valeur + régions explicites).
2. **Disposition des données (AoS vs SoA)** : Le code idiomatique en C/Rust stocke des tableaux de structures (AoS), ce qui provoque des *cache misses*. Kora expose `table[T]` en **Struct-of-Arrays (SoA)** de première classe : colonnes contiguës, alignées SIMD automatiquement.
3. **Effets cachés** : En C/Rust, toute fonction peut faire de l'I/O, allouer ou muter un état global. En Kora, les fonctions sont **pures par défaut** (`!io`, `!alloc`, `!mut` doivent être déclarés) : le compilateur peut fusionner, réordonner, paralléliser et éliminer du code mort à travers les appels.
4. **Coût d'allocation** : Le code Python et même Rust ergonomique (`Box`, `Vec`, `String`, `Arc`) multiplie les allocations heap. Kora privilégie les **arènes/régions lexicales** (allocation en 1 instruction CPU) et la **réutilisation en place** (FBIP).
5. **Contrôle de forme à la compilation** : Les dimensions de tenseurs et préconditions sont vérifiées avant l'exécution, supprimant les vérifications de bornes redondantes dans les boucles chaudes.

> **Règle d'or de transparence** : tant qu'une optimisation n'est pas **mesurée** sur notre suite de benchmarks reproductible contre `rustc -O` et Python 3.11 (puis C `-O3` dès qu'un compilateur C est installé), on ne la déclare pas « plus rapide ».

---

## 3. Objectifs mesurables (KPIs cibles par maturité)

| Métrique | Cible V0.2 (Premier natif) | Cible V1.0 (Maturité) | Référence |
| :--- | :--- | :--- | :--- |
| Vitesse calculs/tableaux/SIMD | >= 0.8x–1.0x `rustc -O` | **1.1x–2.5x plus rapide** que `rustc -O` idiomatique | `rustc -O`, C `-O3` |
| Vitesse code scalaire général | >= 0.6x `rustc -O` | >= **1.0x `rustc -O`** | `rustc -O`, C `-O3` |
| Mémoire RAM à l'exécution (data/CLI) | <= `rustc -O` | **-20 % à -50 %** vs Rust idiomatique | `rustc -O` |
| Taille binaire minimal (« Hello ») | <= 100 Ko (sans libc lourde) | **<= 30 Ko** (statique/minimal) | Rust (~300 Ko–4 Mo par défaut) |
| Vitesse vs Python 3.11 | >= 20x plus rapide | **50x–200x plus rapide** | Python 3.11 |
| Taille de la grammaire | <= 20 mots-clés | <= 25 mots-clés | Rust (~50+), C++ (~90+) |
| Compacité syntaxique (tokens LLM) | <= 1.2x Python | **<= 0.9x–1.0x Python**, <= 0.6x Rust | Mesuré sur 10 tâches types |
| Temps de compilation (1000 lignes) | < 200 ms | **< 50 ms** | `rustc` (plusieurs secondes) |

---

## 4. Ce que le langage REFUSE volontairement (compromis assumés)

Pour atteindre ces objectifs, certains choix doivent être fermes :

- **Pas de ramasse-miettes (GC tracing)** : élimine les pauses imprévisibles et la surcharge mémoire.
- **Pas de hiérarchie orientée objet complexe (héritage multiple, classes abstraites)** : remplacé par des structures simples, des `table` SoA et des interfaces/traits plats.
- **Pas de syntaxe alternative ou redondante** : pas de choix entre boucles obscures, pas de macros procédurales qui cassent l'analyse statique des IA.
- **Pas d'annotations de lifetime virales (`'a`, `'b`)** : la sécurité mémoire repose sur la sémantique de valeur, les régions lexicales et l'analyse statique du compilateur.
- **Pas d'exceptions invisibles** : toutes les erreurs récupérables sont dans le type de retour (`T | Err`) avec propagation concise (`?`).
- **Pas de surcharge cachée** : aucune allocation heap ni copie profonde silencieuse dans une boucle chaude sans visibilité dans le rapport compilateur.

---

## 5. Deux utilisateurs traités à égalité : l'humain et l'IA

- **Pour l'humain** : on lit et écrit un programme comme une recette claire, avec des messages d'erreur courts qui expliquent *exactement* quoi corriger.
- **Pour l'IA** : le compilateur sert d'oracle rapide et structuré (`kora check --json`) qui renvoie la localisation exacte, le type attendu, les effets manquants, la mémoire estimée et un patch de correction déterministe.
