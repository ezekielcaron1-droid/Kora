# Sécurité de Kora

Ce document décrit **ce que Kora garantit** (et ce qu'il ne garantit pas) pour un programme
`.kora` compilé en natif (`kora build`) ou exécuté par la VM (`kora run`), version **0.3.x**,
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
| Lecture/écriture hors bornes d'un `vec` **reçu en paramètre** (`i < 0` ou `i >= len`) | `Kora panic: index hors bornes` | S10, S11, P6, P7 (longueur portée par un en-tête de 8 octets avant les données) |
| `str_char(s, i)` / `str_code(s, i)` hors `[0, len)` | `Kora panic: index hors bornes` | `tests/test_batteries.py` |
| Division par zéro (`x / 0`) | `Kora panic: division par zero` | S5 |
| Modulo par zéro (`x % 0`) | `Kora panic: division par zero` | S6 |
| `vec[T](n, ...)` / `table[T](n)` avec `n <= 0` ou `n > 268 435 456` | `Kora panic: allocation invalide` | S7, S8 |
| Précondition `requires` fausse à l'entrée d'une fonction | `Kora panic: precondition non respectee (requires)` | S12 (les fast paths et l'inlining sont désactivés pour ces fonctions) |
| Récursion trop profonde (plus de 10 000 appels actifs) | `Kora panic: debordement de pile (recursion trop profonde)`, sortie **101** - **VM et natif** (compteur de profondeur dans le `.bss`, vérifié au prologue) | R1, `test_differential.py` (`rec(20000)`) ; la VM s'exécute sur un thread à pile de 64 Mo |
| `i64::MIN / -1` | résultat **enveloppant** `i64::MIN` (comme la VM, pas de panic) | P1 (`security_audit.py`) ; `i64::MIN % -1` vaut `0` |

Le **vérificateur de types** (`kora check`, aussi exécuté par `kora build` et `kora run`)
refuse à la compilation :

- une annotation, une affectation, un élément de `vec`, un argument ou un retour
  incompatible (`E0303`, `E0306`, `E0307`) ;
- une condition `requires` qui n'est pas de type `bool` (`E0308`) ;
- un opérateur invalide sur `str` (`5 + "a"`, `"a" - "b"`, `"a" & 1`…) (`E0304`) ;
- un indice ou une taille de `vec` non `i64` (`a["x"]`, `a[1.5]`) (`E0305`) ;
- l'écriture dans un tableau non mutable (`E0201`) ;
- un appel de fonction à effet (`!io`, `!alloc`, `!mut`, `!ffi`) sans l'effet déclaré
  (`E0312`–`E0315`) — `!ffi` est exigé par `win`, `mem_*`, `fn_addr` et `ptr_str` ;
- une construction que le backend natif ne sait pas compiler (itération ou accès de champ
  hors du motif vectorisé de table SoA, `for x in vec`) : erreur explicite à `kora build`,
  pas de binaire silencieusement faux (la VM exécute le programme).

La conversion implicite n'existe que dans le sens **élargissant** `i64 → f64` (même règle
et même résultat sur les deux backends). `f64 → i64` exige un cast explicite `... as i64`.

Le compilateur ne doit **pas paniquer** sur une entrée malformée : octets NUL, chaîne non
fermée, entier de 400 chiffres, 200 parenthèses imbriquées, indentation incohérente, UTF-8
invalide… (`kora check --json` renvoie un diagnostic ; fuzzing F1–F7 dans
`tests/security_audit.py`).

## Ce qui n'est **pas** garanti

- **Débordement arithmétique signé** : l'addition, la soustraction, la multiplication et
  les affectations `+= -= *= /=` `i64` sont *enveloppantes* (comme en Rust `--release` et
  comme la VM), sans panic ni piège. `i64::MIN / -1` enveloppe en `i64::MIN` et
  `i64::MIN % -1` vaut `0` sur les deux backends (vérifié par P1–P3).
  N'attendez donc pas d'erreur sur un dépassement : le résultat est le modulo `2^64`.
- **Bornes à travers un `vec` en paramètre** : la longueur est portée par un en-tête de
  8 octets placé avant les données (allocation `8 + n*elem`, pointeur utilisateur = base + 8),
  et le natif la relit dans le prologue de la fonction. Un `vec` régulier (variable ou
  paramètre) est donc borné (S10, S11). En revanche, les tables SoA (`table[T]`, sans
  en-tête, pour l'alignement SIMD) et les buffers obtenus par FFI (`mem_alloc`, `ptr_*`) ne
  le sont pas : leur longueur n'est pas vérifiable à l'exécution. Une fonction qui fabrique
  un pointeur à la main n'entre pas dans ce contrat.
- **FFI Win32 et accès mémoire brut** (`win(...)`, `mem_alloc`, `mem_load*`, `mem_store*`,
  `fn_addr`, `ptr_str`, effet `!ffi`) : interface **non sûre par conception**, sans
  vérification d'adresse ni d'alignement, comme un `unsafe` / appel direct à l'API Windows.
  Un programme qui les utilise a les droits de l'utilisateur qui l'exécute. L'effet `!ffi`
  (E0315) rend ces appels visibles dans la signature des fonctions, mais ne les rend pas sûrs.
- **`requires`** : chaque condition est évaluée à l'entrée de la fonction, en natif comme en
  VM ; si elle est fausse → `Kora panic: precondition non respectee (requires)` (rc 101). Les
  fonctions avec `requires` ne passent ni par les fast paths ni par l'inlining. Il n'y a pas
  de clause de sortie (`ensures`), et une condition `requires` doit être `bool` (E0308).
- **`region`** : les `vec` alloués dans le bloc sont libérés à la sortie du bloc (les
  `owned_allocs` de la région sont tronqués, pas de double libération). Un `return`, `break`
  ou `continue` qui sort de la région saute cette libération immédiate ; l'épilogue de la
  fonction libère alors les buffers → au pire une fuite jusqu'à la fin de la fonction, jamais
  un double free. Ce n'est pas une arène : chaque `vec` reste un `VirtualAlloc`/`VirtualFree`.
- **Mémoire des chaînes** : les chaînes construites à l'exécution (concaténation, `str_*`,
  `read_file`…) ne sont jamais libérées. Les `vec`/`table` locaux sont libérés en fin de
  fonction (ou de bloc `region`) (`VirtualFree`).
- **Pas de bac à sable** : `kora.exe` et les exécutables produits ne restreignent ni les
  fichiers, ni le réseau, ni les appels système. N'exécutez que du code `.kora` auquel vous
  faites confiance.
- **Plateforme** : deux cibles natives x86-64 — Windows (PE32+, API Win32 `*A` ANSI) et Linux
  (`kora build --target linux`, ELF64 `ET_EXEC` sans libc : appels système directs, ni CRT ni
  `ld.so`). Sur la cible Linux, la FFI Win32 `win(...)` (user32/gdi32/comdlg32) est refusée à
  la compilation et il n'y a pas de GUI ; `mem_alloc`/`mem_load*`/`mem_store*`/`fn_addr`/
  `ptr_str` passent par `mmap`/`munmap`. Les garanties d'exécution ci-dessus (bornes, division,
  allocation, `requires`, vidage de `stdout`, code `101`) s'appliquent aux deux cibles ; elles
  sont vérifiées par `tests/test_differential.py` (PE32+, Windows) et `tests/test_linux.py`
  (ELF64 exécuté sur un noyau Linux, job CI `linux-test`).
- **Audit** : le projet n'a pas fait l'objet d'un audit de sécurité externe. Les garanties
  ci-dessus sont celles couvertes par la suite de tests du dépôt (voir ci-dessous).

## Vérifier soi-même

```powershell
python tests\test_typecheck.py    # 36 cas : 25 rejets attendus + 11 cas positifs natif + VM
python tests\security_audit.py    # parité natif/VM S1–S13, P1–P8, récursion R1–R2, fuzzing F1–F7
python tests\test_differential.py # différentiel natif vs VM : sorties + codes de retour identiques
python tests\test_batteries.py    # 11 batteries natif + VM
```

Chaque script renvoie `0` si tout passe, `1` sinon, et la CI les exécute à chaque `push`.
Le différentiel signale en `SKIP` les cas non comparables (exemple d'erreur volontaire,
FFI Win32, VM trop lente) et échoue si un binaire natif diverge de la VM.
