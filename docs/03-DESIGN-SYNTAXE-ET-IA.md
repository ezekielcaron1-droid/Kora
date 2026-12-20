# 03 — Design de la syntaxe et ergonomie IA

## 1. Principes de syntaxe

1. **Lisible au premier coup d'œil** : proche de Python, sans ponctuation inutile (`;`, parenthèses superflues, lifetimes `'a`).
2. **Une seule façon canonique** : pas de synonymes ni de styles concurrents ; `kora fmt` produit toujours la même sortie.
3. **Économe en tokens** : chaque mot-clé porte un sens fort, réduisant le coût et le taux d'erreur des LLM.
4. **Explicitement sûr** : la mutabilité (`mut`), les effets (`!io`, `!alloc`) et les erreurs (`T | Err`) sont visibles localement.
5. **Règles grammaticales simples (LL(1))** : aucune ambiguïté de parsing, même pour un outil externe ou un modèle compact.

---

## 2. Aperçu des mots-clés prévus (~20 au total)

| Catégorie | Mots-clés |
| :--- | :--- |
| Déclarations | `fn`, `let`, `mut`, `type`, `table`, `region` |
| Contrôle | `if`, `else`, `for`, `in`, `match`, `return`, `break`, `continue` |
| Contrats / Tests | `requires`, `ensures`, `test` |
| Modules / Concurrence | `use`, `pub`, `async`, `await` |

*(Aucun `class`, `extends`, `virtual`, `unsafe` diffus, `typedef`, `template`, ni lifetime.)*

---

## 3. Exemples concrets (propositions initiales)

### A. Hello World (effet explicite `!io`)
```kora
fn main() !io
    print("Bonjour, Kora !")
```

### B. Fonction pure et contrat vérifié à la compilation
```kora
fn avg(xs: slice[f32]) -> f32
    requires xs.len > 0
    let mut sum: f32 = 0.0
    for x in xs
        sum += x
    return sum / xs.len as f32
```
*Intérêt* : pas d'effet `!io` ni `!alloc`, donc le compilateur peut vectoriser la somme (`SIMD`), supprimer les vérifications de division par zéro et fusionner la boucle si elle est chaînée avec une autre opération.

### C. Struct-of-Arrays (`table`) — Là où on dépasse le code C/Rust idiomatique
```kora
type Particle
    x: f32
    y: f32
    vx: f32
    vy: f32

fn step(mut ps: table[Particle], dt: f32)
    for p in ps
        p.x += p.vx * dt
        p.y += p.vy * dt
```
En mémoire, `ps` est stocké en 4 colonnes contiguës (`x[]`, `y[]`, `vx[]`, `vy[]`) alignées pour AVX2. Le développeur écrit une boucle limpide comme en Python ; le compilateur génère des instructions vectorielles 8 flottants par cycle.

### D. Calcul de tenseurs avec vérification de dimensions (IA & data)
```kora
fn linear[M, K, N](x: tensor[f32, M, K], w: tensor[f32, K, N], b: tensor[f32, N]) -> tensor[f32, M, N]
    return (x @ w) + b
```
Si `x` et `w` ont des dimensions incompatibles, l'erreur est détectée **à la compilation**, jamais après 20 minutes d'entraînement.

### E. Mémoire temporaire rapide (`region`) et gestion d'erreurs concise
```kora
fn parse_config(path: str) -> Config | IoErr !io
    let text = fs.read(path)?
    region scratch
        let tokens = lex(text, scratch)
        return build_config(tokens)
```
Toutes les allocations temporaires de `lex` vivent dans `scratch` et sont libérées en O(1) à la fin du bloc. Zéro fuite, zéro pause GC.

---

## 4. Protocole IA natif : `kora --json`

Pour qu'un agent IA utilise Kora mieux que Python ou Rust, la CLI intègre dès la Phase 1 un mode structuré :

### `kora check file.kora --json`
Retourne un JSON compact et déterministe :
```json
{
  "ok": false,
  "diagnostics": [
    {
      "code": "E0312",
      "severity": "error",
      "file": "main.kora",
      "span": { "line": 4, "col": 5, "end_col": 18 },
      "message": "Effet !io manquant dans la signature de `greet`",
      "hint": "Ajoutez `!io` à la signature de la fonction.",
      "patch": {
        "line": 1,
        "replace": "fn greet(name: str)",
        "with": "fn greet(name: str) !io"
      }
    }
  ],
  "stats": {
    "heap_allocs_in_loops": 0,
    "estimated_binary_bytes": 18432,
    "auto_vectorized_loops": 2
  }
}
```

### Autres capacités prévues pour les IA
- `kora ast file.kora --json` : arbre syntaxique et types inférés sans texte ambigu.
- `kora cost file.kora --json` : rapport des allocations, boucles vectorisées, copies et effets (permet à une IA d'optimiser à l'aveugle sans deviner).
- `kora doc --compact` : documentation complète de la stdlib en format ultra-dense optimisé pour une fenêtre de contexte LLM.
