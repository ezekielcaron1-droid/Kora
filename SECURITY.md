# Sécurité de Kora

Ce document décrit **ce que Kora garantit** (et ce qu'il ne garantit pas) pour un programme
`.kora` compilé en natif (`kora build`) ou exécuté par la VM (`kora run`), version **0.1.x**,
Windows x86-64.

## Signaler une vulnérabilité

- Ouvrez un [GitHub Security Advisory](https://github.com/ezekielcaron1-droid/Kora/security/advisories/new)
  (onglet **Security** → *Report a vulnerability*) pour un problème non public.
- Pour un bug ordinaire (panic inattendue, divergence natif/VM), une issue avec le programme
  `.kora` minimal et la commande utilisée suffit.
- Merci de ne pas joindre de secrets ni de données personnelles dans un rapport.

## Ce qui est garanti (natif **et** VM, mêmes messages, code de sortie `101`)

Chaque situation ci-dessous produit exactement le même `Kora panic: ...`, sur les deux
backends, avec vidage du tampon de sortie et code de sortie **101** :

| Situation | Message | Vérifié par |
| :--- | :--- | :--- |
| Lecture `vec[i]` avec `i < 0` ou `i >= len` | `Kora panic: index hors bornes` | `tests/security_audit.py` (S1, S2) |
| Écriture `vec[i] = v` hors bornes | `Kora panic: index hors bornes` | S3, S4 |
| `str_char(s, i)` / `str_code(s, i)` hors `[0, len)` | `Kora panic: index hors bornes` | `tests/test_batteries.py` |
| Division par zéro (`x / 0`) | `Kora panic: division par zero` | S5 |
| Modulo par zéro (`x % 0`) | `Kora panic: division par zero` | S6 |
| `vec[T](n, ...)` / `table[T](n)` avec `n <= 0` ou `n > 268 435 456` | `Kora panic: allocation invalide` | S7, S8 |
| Récursion VM trop profonde (plus de 10 000 appels) | `Kora panic: debordement de pile (recursion trop profonde)` | R1 (la VM s'exécute sur un thread à pile de 64 Mo) |

Le **vérificateur de types** (`kora check`, aussi exécuté par `kora build` et `kora run`)
refuse à la compilation :

- une annotation, une affectation, un élément de `vec`, un argument ou un retour
  incompatible (`E0303`, `E0306`, `E0307`) ;
- un opérateur invalide sur `str` (`5 + "a"`, `"a" - "b"`, `"a" & 1`…) (`E0304`) ;
- un indice ou une taille de `vec` non `i64` (`a["x"]`, `a[1.5]`) (`E0305`) ;
- l'écriture dans un tableau non mutable (`E0201`) ;
- un appel de fonction à effet (`!io`, `!alloc`, `!mut`) sans l'effet déclaré (`E0312`–`E0314`).

La conversion implicite n'existe que dans le sens **élargissant** `i64 → f64` (même règle
et même résultat sur les deux backends). `f64 → i64` exige un cast explicite `... as i64`.

Le compilateur ne doit **pas paniquer** sur une entrée malformée : octets NUL, chaîne non
fermée, entier de 400 chiffres, 200 parenthèses imbriquées, indentation incohérente, UTF-8
invalide… (`kora check --json` renvoie un diagnostic ; fuzzing F1–F7 dans
`tests/security_audit.py`).

## Ce qui n'est **pas** garanti

- **Débordement arithmétique signé** : l'addition, la soustraction et la multiplication
  `i64` sont *enveloppantes* (comme en Rust `--release`), sans panic.
  Cas particulier : `i64::MIN / -1` **plante le binaire natif** (exception matérielle
  `0xC0000095`, sans message) alors que la VM enveloppe le résultat. À éviter dans le code
  portable ; correction prévue (voir `ROADMAP.md`).
- **`vec` / `table` reçus en paramètre de fonction** : le backend natif passe un pointeur
  nu sans longueur ; la vérification de bornes n'est **pas** appliquée à travers un
  paramètre. La VM, elle, conserve la longueur et vérifie. Ne passez pas de tableaux à du
  code non fiable.
- **FFI Win32 et accès mémoire brut** (`win(...)`, `mem_alloc`, `mem_load*`, `mem_store*`,
  `fn_addr`, `ptr_str`) : interface **non sûre par conception**, sans vérification d'adresse
  ni d'alignement, comme un `unsafe` / appel direct à l'API Windows. Un programme qui les
  utilise a les droits de l'utilisateur qui l'exécute.
- **`requires`** est analysé (syntaxe + types) mais **aucune** condition n'est vérifiée à
  l'exécution ; `region` est un bloc sans effet sur l'allocation.
- **Mémoire des chaînes** : les chaînes construites à l'exécution (concaténation, `str_*`,
  `read_file`…) ne sont jamais libérées. Les `vec`/`table` locaux sont libérés en fin de
  fonction (`VirtualFree`).
- **Pas de bac à sable** : `kora.exe` et les exécutables produits ne restreignent ni les
  fichiers, ni le réseau, ni les appels système. N'exécutez que du code `.kora` auquel vous
  faites confiance.
- **Plateforme** : Windows x86-64 uniquement, API Win32 `*A` (ANSI) ; pas de cible Linux/ELF.
- **Audit** : le projet n'a pas fait l'objet d'un audit de sécurité externe. Les garanties
  ci-dessus sont celles couvertes par la suite de tests du dépôt (voir ci-dessous).

## Vérifier soi-même

```powershell
python tests\test_typecheck.py    # 31 cas : 21 rejets attendus + 10 cas positifs natif + VM
python tests\security_audit.py    # parité natif/VM S1–S9, récursion R1–R2, fuzzing F1–F7
python tests\test_batteries.py    # 11 batteries natif + VM
```

Chaque script renvoie `0` si tout passe, `1` sinon, et la CI les exécute à chaque `push`.
