# 05 — Décisions d'architecture (ADR) et questions à valider

## Décisions initiales recommandées

### ADR-001 — Langage d'amorçage du compilateur : **Rust**
- **Pourquoi** : déjà installé sur cette machine (`rustc` / `cargo`), exécution rapide, sécurité mémoire, parfait pour écrire un compilateur modulaire sans dépendance C/LLVM externe.
- **Alternative écartée** : Python (trop lent pour compiler et analyser de gros benchmarks) ou C (aucun compilateur C installé actuellement).
- **Évolution** : réécriture en Kora lui-même en Phase 4 (*self-hosting*).

### ADR-002 — Modèle mémoire : **Pile + Régions/Arènes + Ownership affine/FBIP**
- **Pourquoi** : zéro GC, zéro annotation de lifetime `'a`, allocation en O(1), empreinte mémoire plus faible que le code Rust/Python courant.
- **Compromis** : certains graphes circulaires devront passer par des identifiants/indices dans une `table` (ce qui est de toute façon plus rapide pour le cache CPU).

### ADR-003 — Disposition de données : **SoA (`table[T]`) natif**
- **Pourquoi** : levier le plus concret et mesurable pour surpasser C et Rust idiomatiques sur les charges data, simulation et IA.

### ADR-004 — Fonctions pures par défaut + effets explicites (`!io`, `!alloc`, `!mut`)
- **Pourquoi** : autorise le compilateur à vectoriser, réordonner et fusionner des boucles sans risque, tout en rendant le code immédiatement lisible par un humain comme par une IA.

### ADR-005 — Interface compilateur `--json` dès la V0.1
- **Pourquoi** : fait partie du cœur du projet, pas un gadget ajouté à la fin.

---

## Questions ouvertes à trancher avant de lancer la Phase 1

Avant d'écrire la première ligne du compilateur, merci de valider (ou d'ajuster) ces 4 points :

1. **Nom du langage** : garder **Kora** (`.kora`) ou choisir un autre nom ?
2. **Style de blocs** : indentation à la Python (recommandé pour la compacité et la simplicité) **ou** accolades `{ ... }` ?
3. **Backend natif de la Phase 2** :
   - **Option A (100 % from scratch)** : émetteur x86-64 Windows PE minimal écrit à la main (contrôle total, binaires minuscules, plus de travail sur l'allocateur de registres).
   - **Option B (Hybride rapide)** : valider d'abord les optimisations et benchmarks via un backend léger (ex. Cranelift ou émission C si `clang`/`gcc` est installé), puis remplacer par l'émetteur natif maison.
4. **Priorité des benchmarks V0.2** : privilégier en premier les **calculs / tableaux / IA (SoA + SIMD)**, les **outils CLI / serveurs légers (mémoire + démarrage)**, ou les deux à égalité ?
