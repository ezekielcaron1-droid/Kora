# Kora — Référence du langage (V0.1, état implémenté)

> Ce document décrit ce que le compilateur **accepte et exécute réellement** aujourd'hui
> (backend natif x86-64 et VM). Les propositions de `docs/03-DESIGN-SYNTAXE-ET-IA.md`
> (tenseurs, `match`, `use`, `async`, erreurs `T | Err`…) ne sont **pas** implémentées.

## 1. Structure d'un programme

Un programme est une suite de déclarations de fonctions `fn` et de types `type`, dans
n'importe quel ordre. Le point d'entrée est `fn main() !io`. Les blocs sont délimités par
l'**indentation** (4 espaces par niveau, comme Python). Les commentaires commencent par `#`.

```kora
fn main() !io
    print("Bonjour, Kora !")
```

## 2. Commentaires

`#` jusqu'à la fin de la ligne. Il n'y a pas de commentaire de bloc.

## 3. Types

| Type | Écriture | Détails |
| :--- | :--- | :--- |
| Entier signé 64 bits | `i64` (alias `int`) | seule taille d'entier ; pas de grands entiers |
| Flottant 64 bits | `f64` (alias `float`) | IEEE 754 double |
| Flottant 32 bits | `f32` | utilisable dans les champs de `type` et les `table` |
| Booléen | `bool` | `true` / `false` ; `print` affiche `1` / `0` |
| Chaîne | `str` | octets UTF-8, pointeur NUL-terminé ; longueur `len(s)` |
| Unité | `unit` | retour des fonctions sans valeur (`print`, `write_file`…) |
| Tableau | `vec[T]` | `vec[i64](n, init)` ou `vec[f64](n, init)` ; `arr[i]`, `arr.len` (sans `()`) |
| Table SoA | `table[NomType]` | `table[Particle](n)` : colonnes contiguës par champ ; `t[i].champ`, `t.len`, `for p in t` |
| Structure | `type Nom` | champs typés, voir §5 |

Conversion : `expr as Type` (ex. `n as f64`, `step as f64`). Seule conversion **implicite** :
l'élargissement `i64 → f32/f64` (dans une variable annotée, une affectation, un argument, un
retour ou une initialisation de `vec[f64]`), avec le même résultat en natif et en VM.
`f64 → i64` exige toujours un cast explicite `... as i64` (sinon `E0303`/`E0307`).

## 4. Déclarations et variables

- `let nom = expr` : variable **immutable**.
- `let mut nom = expr` : variable modifiable (`nom = expr`, `nom += expr`, `-=`, `*=`, `/=`).
- `let nom: Type = expr` : annotation optionnelle.
- Les variables sont **locales à la fonction** (pas de variables globales). Une variable
  déclarée dans un bloc (`if`, `while`, `for`) est limitée à ce bloc.
- Affectation composée : `+=`, `-=`, `*=`, `/=` uniquement (`%=`, `&=`, `|=`, `^=`, `<<=`,
  `>>=` ne sont pas supportés).
- L'affectation d'un élément `arr[i] = v`, d'un champ `p.x = v` ou `p.x += v` est supportée.

## 5. Types personnalisés et tables SoA

```kora
type Particle
    x: f32
    y: f32
    vx: f32
    vy: f32

fn main() !io
    region sim
        let mut ps = table[Particle](1000000)
        for step in 0..100
            for p in ps
                p.x += p.vx * 0.016
                p.y += p.vy * 0.016
        print(ps.len)
```

- `table[Particle](n)` alloue `n` particules en **Struct-of-Arrays** (une colonne contiguë
  par champ) ; `ps.len` donne le nombre d'éléments ; `for p in ps` itère par référence
  modifiable sur chaque élément ; `p.x` accède au champ.
- `region nom` ouvre un bloc où les allocations temporaires sont libérées en fin de bloc
  (RAII `VirtualFree`).

## 6. Fonctions, paramètres et effets

```kora
fn nom(param: Type, mut autre: Type) -> TypeRetour !io
    ...
    return expr
```

- Paramètres Win64 illimités : les 4 premiers dans `rcx/rdx/r8/r9`, les suivants sur la
  pile (`[rbp+48+(i-4)*8]`).
- Le retour d'une fonction sans `->` est `unit` ; `return` sans valeur ou en fin de corps
  termine la fonction.
- **Effets** : une fonction est **pure par défaut**. Elle doit déclarer les effets qu'elle
  utilise, sinon erreur de compilation `E0312` :
  - `!io` : `print`, `input`, `read_file`, `write_file`, `file_exists`, `delete_file`,
    `env_get`, `arg_*`, `now_ms`, `clock_ms`, `sleep_ms`, et **tout appel `win(...)`**.
    L'effet doit aussi être déclaré par toute fonction qui appelle une fonction `!io`.
  - `!alloc`, `!mut` : reconnus par l'analyse d'effets.
- Les paramètres `mut` sont autorisés (`mut ps: table[Particle]`).
- `requires condition` est **analysé par le parseur** (stocké dans l'AST) mais **pas encore
  vérifié** à la compilation ni exécuté.

## 7. Contrôle de flux

```kora
if cond
    ...
elif cond
    ...
else
    ...

while cond
    ...
    break        # sort de la boucle
    continue     # passe à l'itération suivante

for i in 0..n        # i de 0 à n-1 (borne de fin exclue)
    ...

for p in ps          # itère sur les éléments d'une table
    ...
```

`if`/`elif`/`else` sont des expressions de bloc ; on peut écrire `let x = if c ...` n'est
**pas** supporté — utiliser une variable `mut` et des `if` classiques.

## 8. Opérateurs

Du plus faible au plus fort (comme Python) :

| Priorité | Opérateurs | Notes |
| :--- | :--- | :--- |
| 1 | `or` | court-circuit, logique (pas `\|\|`) |
| 2 | `and` | court-circuit (pas `&&`) |
| 3 | `not` (unaire) | (pas `!`) |
| 4 | `== != < <= > >=` | entiers, flottants, chaînes (comparaison octet par octet) |
| 5 | `\|` | OU bit à bit (i64) |
| 6 | `^` | OU exclusif (i64) |
| 7 | `&` | ET bit à bit (i64) |
| 8 | `<< >>` | décalages (i64) ; `>>` est **arithmétique** (signe conservé) |
| 9 | `+ -` | entiers, flottants ; `+` concatène aussi deux chaînes |
| 10 | `* / %` | `%` reste sur le signe du dividende (comme Rust/C) ; `*` répète aussi une chaîne (`"ab" * 3`, `3 * "ab"`) |
| 11 | `as` | conversion de type |
| 12 | unaire `-` | négation |

Exemples : `3 & 1 == 1` se lit `(3 & 1) == 1` ; `1 << 2 + 1` se lit `1 << (2 + 1)`.

Division ou modulo par zéro : **panic** propre (`Kora panic: division par zéro`, code 101).
Débordement d'entier : arithmétique 64 bits enveloppante (pas de panic).

## 9. Littéraux

- Entiers : `42`, `0xFF`, `0b1010`, `0o17` (négatifs par `-` unaire).
- Flottants : `1.5`, `1.5e-3`, `2.5e3`, `1e5`, `2E2`.
- Chaînes : `"texte"` avec échappements `\n`, `\r`, `\t`, `\0`, `\"`, `\\`.
- Booléens : `true`, `false`.

## 10. Chaînes : opérateurs et builtins

| Expression | Résultat |
| :--- | :--- |
| `a + b` | concaténation |
| `s * n`, `n * s` | répétition (`n <= 0` → `""`) |
| `== != < <= > >=` | comparaison lexicographique (octets), utilisable dans `if`/`while` |

Les chaînes allouées dynamiquement (concaténation, `str_*`…) ne sont **jamais libérées**.

## 11. Builtins

### 11.1 Sortie, entrées/sorties, système

| Builtin | Signature | Effet | Description |
| :--- | :--- | :--- | :--- |
| `print(x)` | `→ unit` | `!io` | affiche `x` + saut de ligne (`f64` : 6 décimales, `bool` : `1`/`0`) |
| `input()` | `→ str` | `!io` | lit une ligne sur l'entrée standard |
| `read_file(path)` | `str → str` | `!io` | contenu complet du fichier (octets bruts, NUL final) ; `""` si absent |
| `write_file(path, content)` | `(str, str) → i64` | `!io` | écrit `content` ; retourne le nombre d'octets écrits, `< 0` en cas d'échec |
| `file_exists(path)` | `str → bool` | `!io` | le fichier existe ? |
| `delete_file(path)` | `str → bool` | `!io` | supprime le fichier |
| `env_get(name)` | `str → str` | `!io` | variable d'environnement (`""` si absente) |
| `arg_count()` | `→ i64` | `!io` | nombre d'arguments de la ligne de commande |
| `arg_str(i)` | `i64 → str` | `!io` | argument `i` |
| `arg_int(i)` | `i64 → i64` | `!io` | argument `i` converti en entier |
| `now_ms()` | `→ i64` | `!io` | temps monotone en millisecondes (entier) |
| `clock_ms()` | `→ f64` | `!io` | temps écoulé depuis le démarrage (ms, flottant) |
| `sleep_ms(ms)` | `i64 → unit` | `!io` | pause de `ms` millisecondes |

### 11.2 Mathématiques (sans effet)

| Builtin | Signature | Description |
| :--- | :--- | :--- |
| `abs(x)` | `→ i64` (ou type de `x`) | valeur absolue entière |
| `abs_f64(x)` | `f64 → f64` | valeur absolue flottante |
| `min(a, b)`, `max(a, b)` | `→ i64 / f64 / str` | `f64` si un argument est flottant ; `str` si les deux sont des chaînes (ordre octet) |
| `sqrt(x)` | `→ f64` | racine carrée |
| `pow(x, y)` | `(f64, f64) → f64` | `x` puissance `y` |
| `exp(x)`, `ln(x)` | `f64 → f64` | exponentielle, logarithme népérien |
| `floor(x)`, `ceil(x)`, `round(x)` | `f64 → f64` | arrondis |
| `sin(x)`, `cos(x)` | `f64 → f64` | trigonométrie (radians) |
| `len(x)` | `→ i64` | longueur d'une `str`, d'un `vec` ou d'une `table` |

### 11.3 Chaînes (sans effet)

| Builtin | Signature | Sémantique |
| :--- | :--- | :--- |
| `str_len(s)` | `str → i64` | nombre d'octets |
| `str_concat(a, b)` | `(str, str) → str` | concaténation (équivalent à `a + b`) |
| `str_eq(a, b)` | `(str, str) → bool` | égalité (équivalent à `a == b`) |
| `str_contains(s, needle)` | `(str, str) → bool` | `needle` présent dans `s` ? |
| `str_slice(s, start, end)` | `(str, i64, i64) → str` | sous-chaîne `[start, end)` |
| `str_to_int(s)` | `str → i64` | entier au début de `s` (`0` si aucun) |
| `int_to_str(n)` | `i64 → str` | représentation décimale |
| `str_find(s, needle)` | `(str, str) → i64` | index de la 1ʳᵉ occurrence, `-1` si absente ; aiguille vide → `0` |
| `str_starts_with(s, prefix)` | `(str, str) → bool` | préfixe ? |
| `str_ends_with(s, suffix)` | `(str, str) → bool` | suffixe ? |
| `str_cmp(a, b)` | `(str, str) → i64` | `-1`, `0`, `1` (ordre octet) |
| `str_upper(s)` / `str_lower(s)` | `str → str` | majuscules / minuscules ASCII |
| `str_trim(s)` | `str → str` | retire espace, `\t`, `\r`, `\n` aux deux extrémités |
| `str_repeat(s, n)` | `(str, i64) → str` | `s` répété `n` fois ; `n <= 0` → `""` |
| `str_char(s, i)` | `(str, i64) → str` | octet d'index `i` ; **panic** si hors `[0, len)` |
| `str_code(s, i)` | `(str, i64) → i64` | valeur de l'octet `i` ; **panic** si hors `[0, len)` |
| `str_from_code(c)` | `i64 → str` | chaîne d'un octet `c & 0xFF` |

### 11.4 Win32 / mémoire brute (backend natif uniquement, voir `docs/07-WIN32-FFI.md`)

| Builtin | Signature | Effet | Description |
| :--- | :--- | :--- | :--- |
| `win("Nom", args...)` | variadique `→ i64` | `!io` | appelle une fonction Win32 importée (kernel32, user32, gdi32, comdlg32) |
| `mem_alloc(n)` | `i64 → i64` | — | `VirtualAlloc` zéro-rempli ; panic si échec |
| `mem_load64/32/8(ptr, off)` | `(i64, i64) → i64` | — | lecture mémoire |
| `mem_store64/32/8(ptr, off, val)` | `(i64, i64, i64) → unit` | — | écriture mémoire |
| `fn_addr("nom")` | `str → i64` | — | adresse d'une fonction Kora (callbacks) |
| `ptr_str(ptr)` | `i64 → str` | — | retype un pointeur en `str` |

## 12. Sécurité à l'exécution (natif **et** VM, parité garantie)

Chaque situation produit le **même message** et le **même code de sortie** sur `kora build`
et sur `kora run` (vérifié par `tests/security_audit.py`) :

| Situation | Comportement |
| :--- | :--- |
| Index hors bornes sur `vec` (lecture **et** écriture) ou `str_char`/`str_code` | `Kora panic: index hors bornes`, sortie **101** |
| Division ou modulo par zéro | `Kora panic: division par zero`, sortie **101** |
| Allocation invalide (`vec`/`table` de taille ≤ 0 ou > 268 435 456) | `Kora panic: allocation invalide`, sortie **101** |
| Récursion VM au-delà de 10 000 appels | `Kora panic: debordement de pile (recursion trop profonde)`, sortie **101** |

Le tampon `stdout` est vidé avant toute panic. Le contrat complet (ce qui est garanti et ce
qui ne l'est pas : débordement `i64` enveloppant, `i64::MIN / -1`, `vec` en paramètre, FFI)
est dans [SECURITY.md](../SECURITY.md).

## 12 bis. Codes d'erreur du vérificateur (`kora check`)

| Code | Signification |
| :--- | :--- |
| `E0101` / `E0102` | type déjà défini / fonction déjà définie (doublon) |
| `E0201` / `E0203` | affectation à une variable, un élément de tableau ou un objet non mutable (ajoutez `mut`) |
| `E0202` | tableau inconnu |
| `E0210` / `E0211` | champ inexistant sur le type / type inconnu dans `table[T]` |
| `E03xx` | voir ci-dessous (typage, appels, effets) |
| `E0301` / `E0302` | nombre d'arguments incorrect / fonction inconnue |
| `E0303` | type incompatible : annotation `let`, affectation, élément de `vec`, initialisation `vec[T](n, val)` |
| `E0304` | opérateur invalide avec `str` (`5 + "a"`, `"a" - "b"`, `"a" * "b"`, `"a" & 1`…) ; autorisés : `str + str`, `str * i64`, comparaisons |
| `E0305` | indice de tableau ou taille de `vec` non `i64` (`a["x"]`, `a[1.5]`) |
| `E0306` | type de retour incompatible, ou `return` sans valeur dans une fonction `-> T` |
| `E0307` | argument de type incompatible avec le paramètre déclaré |
| `E0312` / `E0313` / `E0314` | effet `!io` / `!alloc` / `!mut` manquant dans la signature |

Les types `?` (inconnus, ex. retour de `win(...)`) sont acceptés partout ; `print` et `win`
sont variadiques. Les codes sont testés dans `tests/test_typecheck.py`.

## 13. Ligne de commande

```
kora check <fichier.kora> [--json]    Vérifie types, effets et coût mémoire
kora cost  <fichier.kora> [--json]    Analyse boucles vectorisables et allocations
kora ast   <fichier.kora> [--json]    Exporte l'AST en JSON (pour IA)
kora fmt   <fichier.kora>             Formate en syntaxe canonique (sur stdout)
kora run   <fichier.kora>             Exécute via la VM Kora
kora build <fichier.kora> -o out.exe  Compile en PE32+ Windows x86-64 natif (0 CRT)
```

- `kora build` produit un exécutable autonome de 2 à 10 Ko (`hello` : 2 048 octets,
  application multi-fonctions : 10 240 octets), sans dépendance CRT ni runtime.
- Le sous-système PE est **CUI (console)** par défaut et passe en **WINDOWS (GUI)**
  automatiquement si le programme utilise une fonction Win32 hors kernel32.
- Codes de sortie : `0` succès, `1` erreur (compilation/VM), `101` panic à l'exécution.

## 14. Limites actuelles (V0.1)

- Pas de ramasse-miettes ni de libération des chaînes allouées dynamiquement ; les
  `vec`/`table` locaux sont libérés en fin de fonction (RAII), pas les chaînes.
- Pas de `vec` redimensionnables, pas de `map`/`dict`, pas de `str_split`.
- Pas de grands entiers, pas de conversion `f64` ↔ `str`.
- Pas d'opérateurs composés `%= &= |= ^= <<= >>=`.
- Pas de génériques, closures, méthodes (`s.upper()`), `match`, modules, `async`.
- Pas de vérification de bornes sur un `vec` passé en paramètre dans le backend natif
  (la VM vérifie) ; `i64` enveloppant ; `i64::MIN / -1` plante le natif (voir `SECURITY.md`).
- `requires` parsé mais non vérifié ; `region` sans effet sur l'allocation.
- La feuille de route (modules, ELF/Linux, Unicode `*W`, SIMD `f64`, `match`…) est dans
  [ROADMAP.md](../ROADMAP.md).
- Sortie standard uniquement (pas de `stderr` dédié), entrée texte par `input()`.
- Win32 : jeu de fonctions limité à la liste de `docs/07` (extensible en une ligne dans
  `x64_pe.rs`), versions ANSI uniquement.
- La VM n'exécute pas le FFI Win32 ni l'accès mémoire brut.
