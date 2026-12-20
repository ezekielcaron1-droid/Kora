# 04 — Plan directeur et feuille de route

## Vue d'ensemble des phases

Chaque phase se termine par un livrable **exécutable, testé et mesuré** avant de passer à la suivante.

---

### Phase 0 — Cadrage et spécification *(EN COURS)*
- **Objectif** : figer la vision, les KPIs, l'architecture mémoire/IR, la syntaxe minimale et les décisions structurantes.
- **Livrables** : `README.md` + `docs/01` à `docs/05`.
- **Critère de sortie** : validation des décisions ouvertes de `docs/05-DECISIONS-ET-QUESTIONS.md`.

---

### Phase 1 — Noyau minimal exécutable (V0.1, Bootstrap en Rust)
- **Objectif** : un premier langage réel qu'on peut écrire, vérifier et exécuter instantanément.
- **Composants à créer** :
  1. Workspace Cargo minimal (`kora_lexer`, `kora_parser`, `kora_sema`, `kora_ir`, `kora_vm`, `kora_cli`).
  2. Support des types de base (`i64`, `f32`, `f64`, `bool`, `str`), fonctions, `let`/`mut`, `if`/`else`, `for`, `return`, `table` (stocké en SoA dès la VM).
  3. Vérificateur d'effets de base (`!io`) et de régions lexicales simples.
  4. Mode `kora check --json` fonctionnel dès cette phase.
  5. Formatter canonique `kora fmt`.
  6. Suite de tests automatisés + exemples `.kora`.
- **Critère de sortie** : compiler et exécuter 5 programmes de référence (Hello, Fibonacci, moyenne de slice, simulation de `table[Particle]`, parseur simple) avec zéro erreur et sortie `--json` valide.

---

### Phase 2 — Compilation native AOT, mémoire légère et premiers benchmarks (V0.2)
- **Objectif** : produire de vrais binaires natifs ultra-légers et démarrer la chasse aux performances face à Rust et Python.
- **Composants** :
  1. Optimisations sur notre SSA IR : pliage de constantes, élimination de code mort, escape analysis, promotion sur la pile, élimination des bornes prouvées.
  2. Backend natif Windows x86-64 (émission directe PE/COFF *from scratch*, ou prototype Cranelift si validé pour aller plus vite vers les mesures).
  3. Allocateur d'arène intégré ultra-minimal (~100 lignes, zéro dépendance lourde).
  4. Suite de benchmarks reproductible (`bench/`) : comparaison systématique temps CPU + pic RAM + taille du binaire contre `rustc -O` et `python 3.11` (et C `-O3` dès que `clang`/`gcc` est installé).
- **Critère de sortie** : premier binaire natif < 100 Ko, 100 % des tests verts, tableau de benchmark chiffré et reproductible.

---

### Phase 3 — Performance > C/Rust sur les charges cibles + puissance Python + outils IA (V0.3)
- **Objectif** : activer les avantages structurels du langage.
- **Composants** :
  1. Auto-vectorisation SIMD (AVX2 / SSE4.2) sur les boucles pures et les `table[T]` SoA.
  2. Fusion de boucles et réutilisation mémoire en place (FBIP / Reuse Analysis).
  3. Type `tensor[f32, ...]` avec vérification statique des dimensions et noyaux optimisés.
  4. Bibliothèque standard compacte : I/O fichiers, chaînes/UTF-8, JSON, structures de données, temps, maths/SIMD, FFI C.
  5. Mode REPL interactif, `kora cost --json` (rapport d'allocations et de vectorisation), `kora doc --compact` pour les IA, et base de serveur LSP.
- **Critère de sortie** : battre `rustc -O` idiomatique en vitesse **et** en empreinte mémoire sur les benchmarks SoA/particules/calcul vectoriel, tout en restant 50x+ plus rapide que Python.

---

### Phase 4 — Auto-hébergement et maturité (V1.0)
- **Objectif** : prouver que le langage est assez expressif, rapide et complet pour s'auto-compiler.
- **Composants** :
  1. Réécriture du compilateur Kora en Kora.
  2. Vérification de *bootstrap* déterministe (`kora0 -> kora1 -> kora2`, où `kora1` et `kora2` sont identiques octet pour octet).
  3. Optimisation finale du temps de compilation et de la taille des binaires.
  4. Documentation utilisateur + guide spécial « Agents IA » + benchmarks publics.
- **Critère de sortie** : bootstrap reproductible validé, KPIs V1.0 atteints sur la suite de benchmarks.

---

## Stratégie de benchmark (sur cette machine)

Benchmarks de départ (tous implémentés dans `Kora`, `Rust`, `Python` ; puis `C` si compilateur installé) :
1. **Récursion / scalaire** : Fibonacci / Ackermann (teste coût d'appel & optimisation scalaire).
2. **Data-oriented (avantage SoA)** : simulation de 1 000 000 de particules (1000 pas) — teste cache L1/L2 et auto-vectorisation SIMD.
3. **Numérique / IA** : produit matriciel et opérations vectorielles sur tenseurs `f32`.
4. **Mémoire & parsing** : tokenisation/parsing d'un gros fichier texte/JSON (teste arènes, FBIP et pic RSS).
5. **Taille & démarrage** : binaire minimal `Hello World` (octets sur disque + temps de lancement à froid + RAM utilisée).

---

## Risques majeurs et parades

| Risque | Impact | Parade |
| :--- | :--- | :--- |
| Scope trop vaste (tout faire en même temps) | Projet bloqué | Livrer une V0.1 minuscule et testable rapidement, sans fonctionnalités prématurées |
| Réécrire un optimiseur x86-64 complet trop tôt | Retard énorme | Séparer strictement l'IR maison (nos vraies optimisations) du backend machine |
| Promesses de vitesse non vérifiées | Perte de crédibilité | Benchmark automatisé dès la Phase 2 contre `rustc -O` et Python 3.11 |
| Régions / ownership trop stricts pour un débutant | Frustration | Inférence automatique maximale + messages d'erreur avec patch exact |
| Dégradation de la simplicité pour les IA | Erreurs de génération | Garder <= 25 mots-clés, syntaxe canonique unique et `--json` testé à chaque phase |
