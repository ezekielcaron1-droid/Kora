# Kora — Batteries incluses v1

> Objectif : rapprocher Kora de la polyvalence de Python **sans bibliothèque externe** —
> chaque capacité ci-dessous est intégrée au compilateur et au runtime natif x86-64
> (zéro CRT, zéro dépendance), avec parité VM (`kora run`).

## 1. Opérateurs bit à bit et décalages

| Opérateur | Sens | Exemple |
| :--- | :--- | :--- |
| `&` | ET bit à bit | `6 & 3` → `2` |
| `\|` | OU bit à bit | `6 \| 3` → `7` |
| `^` | OU exclusif | `6 ^ 3` → `5` |
| `<<` | décalage gauche | `1 << 10` → `1024` |
| `>>` | décalage droit **arithmétique** (signe conservé) | `-16 >> 2` → `-4` |

Priorités (de la plus faible à la plus forte, comme Python) :
`or` → `and` → comparaisons → `|` → `^` → `&` → `<< >>` → `+ -` → `* / %` → `as` → unaire.
Ainsi `3 & 1 == 1` se lit `(3 & 1) == 1` et `1 << 2 + 1` se lit `1 << (2 + 1)`.

Ces opérateurs sont entiers 64 bits signés. Les opérateurs composés `%=`, `&=`, `|=`, `^=`,
`<<=`, `>>=` ne sont **pas** encore disponibles.

## 2. Littéraux

- Entiers : décimaux, hexadécimaux `0xFF`, binaires `0b1010`, octaux `0o17`.
- Flottants : `1.5`, `1.5e-3`, `2.5e3`, `1e5`, `2E2`. `print` d'un `f64` affiche 6 décimales.

## 3. `elif`

Chaînes de conditions illimitées, avec `else` final optionnel :

```kora
if x < 3
    label = "small"
elif x < 10
    label = "medium"
else
    label = "large"
```

## 4. Opérateurs de chaînes

| Expression | Résultat |
| :--- | :--- |
| `"Hello" + ", World"` | concaténation |
| `"ha" * 3`, `3 * "ab"` | répétition (`n <= 0` → `""`) |
| `==`, `!=`, `<`, `<=`, `>`, `>=` | comparaison lexicographique **octet par octet**, utilisable dans `if`/`while` |

Les chaînes restent des buffers NUL-terminés alloués sur le tas (jamais libérés, comme
les chaînes existantes `str_concat`/`int_to_str`).

## 5. Builtins chaîne (natif + VM)

| Builtin | Signature | Sémantique |
| :--- | :--- | :--- |
| `str_find(s, needle)` | `→ i64` | index de la 1ʳᵉ occurrence, `-1` si absente ; aiguille vide → `0` |
| `str_starts_with(s, prefix)` | `→ bool` | préfixe ? |
| `str_ends_with(s, suffix)` | `→ bool` | suffixe ? |
| `str_cmp(a, b)` | `→ i64` | `-1`, `0`, `1` (ordre octet) |
| `str_upper(s)` | `→ str` | ASCII `a-z` → `A-Z` |
| `str_lower(s)` | `→ str` | ASCII `A-Z` → `a-z` |
| `str_trim(s)` | `→ str` | retire espace, `\t`, `\r`, `\n` aux deux extrémités |
| `str_repeat(s, n)` | `→ str` | `s` répété `n` fois ; `n <= 0` → `""` |
| `str_char(s, i)` | `→ str` | caractère (octet) d'index `i` ; **panic** si hors `[0, len)` |
| `str_code(s, i)` | `→ i64` | valeur de l'octet `i` ; **panic** si hors `[0, len)` |
| `str_from_code(c)` | `→ str` | chaîne de 1 octet `c & 0xFF` |

Bornes : `str_char`/`str_code` paniquent proprement (`Kora panic: index hors bornes`,
code de sortie 101 en natif ; erreur d'exécution en VM).

## 6. `min` / `max`

`min(a, b)` et `max(a, b)` fonctionnent sur `i64`, `f64` (si un argument est flottant, le
résultat l'est aussi) et `str` (ordre octet). Exemples : `min(3, 7)` → `3`,
`max(2.5, 1.5)` → `2.5`, `min("pear", "apple")` → `"apple"`.

## 7. Ce qui manque encore pour égaler Python

- **Allocations dynamiques par appel** (listes `vec` redimensionnables, `map`/`dict`, `str_split`) : absentes.
- **Grands entiers** (big ints) : absents (i64 uniquement).
- **Conversions flottant ↔ chaîne** : pas de `str_to_float` ni de formatage `f64` → `str`.
- **Opérateurs composés** `%=`, `&=`, `|=`, `^=`, `<<=`, `>>=` : absents.
- **Génériques / closures / méthodes de chaîne** (`s.upper()`) : absents.
- **Paramètres `vec`** : passés par pointeur nu sans métadonnées de longueur → pas de
  vérification de bornes sur un `vec` reçu en paramètre (limite d'ABI connue).
- **Libération** des chaînes allouées dynamiquement : non faite (même modèle que l'existant).

## 8. Vérification

`python tests/test_batteries.py` compile et exécute chaque programme en natif **et** en VM,
compare à des attentes calculées en Python, et vérifie les panics hors bornes.
