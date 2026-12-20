# Kora — Référence du langage (V0.5, état implémenté)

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
- `region nom` ouvre un bloc où les `vec` alloués dans le bloc sont libérés dès la fin du
  bloc (`VirtualFree`), sans double libération. Un `return`, `break` ou `continue` qui sort de
  la région saute la libération immédiate : l'épilogue de la fonction libère alors les
  buffers (au pire une fuite jusqu'à la fin de la fonction). Ce n'est pas une arène.
- Backend natif : seul le motif `for p in t` avec exactement
  `p.x += p.vx * 0.016` et `p.y += p.vy * 0.016` est compilé (SIMD SSE2) ; toute autre
  itération sur une table ou un accès/écriture de champ hors de ce motif est **refusé à la
  compilation** par une erreur explicite (`backend natif`), pas de binaire faux. Ces
  programmes fonctionnent en VM (`kora run`). En revanche, `for x in vec` est compilé
  nativement (index + chargement de l'élément ; `vec[u8]` rétréci, `vec[f64]` et `vec[i64]`).

## 5 quater. Structures : littéraux, champs, imbrication

```kora
type Point
    x: i64
    y: i64

type Line
    a: Point
    b: Point

fn main() !io
    let mut p = Point { y: 4, x: 3 }      # l'ordre des champs est libre
    p.x = 10                               # mutation d'un champ
    p.y += 5
    print(p.x + p.y)
    let mut l = Line { a: Point { x: 1, y: 2 }, b: p }
    l.a.x = 7                              # champ chaîné
    print(l.b.y)
    print(p)                               # Point { x: 10, y: 9 }
```

- Un **littéral de structure** s'écrit `Nom { champ: valeur, ... }` (séparateurs `,`, retour
  à la ligne autorisé entre `{` et `}`). Tous les champs déclarés doivent être fournis une
  fois ; l'ordre est libre.
- Un champ peut être de type scalaire, `str`, `vec`, `table` ou une autre structure
  (structures imbriquées). Les valeurs de structure sont **partagées par référence** en VM
  (`Rc<RefCell>`) : passer `p` à une fonction qui modifie `p.x` modifie le même objet.
- Lecture `p.x`, affectations `p.x = v`, `p.x += v`, et chaînes `a.b.c = v`, `a.b.c += v`.
- Affichage : `print(p)` donne `Point { x: 10, y: 9 }`.
- Erreurs : `E0216` type inconnu dans un littéral, `E0217` champ manquant ou en double,
  `E0210` champ inexistant (lecture ou écriture), `E0303` type de valeur incompatible,
  `E0203` mutation d'un champ sur un objet non `mut`.
- **Backend natif** : les structures autonomes (littéraux, accès/mutation de champs) ne sont
  pas encore compilées ; le backend refuse par une erreur `backend natif` explicite
  (`littéral de structure ... utilisez kora run`, `accès au champ ...`) au lieu de produire
  un binaire faux. Les `table[Nom]` restent couvertes par la section 5 (motif particules).
- Limites : pas de méthodes sur les structures, pas de `match` sur une structure, pas de
  comparaison structurelle `==` entre structures.

## 5 quinquies. Tuples

```kora
fn divmod(a: i64, b: i64) -> (i64, i64)
    return (a / b, a % b)

fn main() !io
    let t = (10, 20, "x")          # tuple hétérogène
    print(t.0)                      # accès par indice .0, .1, ...
    let d = divmod(17, 5)
    print(d.0)                      # 3
    let mut p: (i64, i64) = (1, 2)
    p.0 = 5                         # mutation d'un élément
    p.1 += 3
    let nested = ((1, 2), 3)
    print(nested.0.1)               # 2
    let single = (7,)               # tuple à un élément (virgule obligatoire)
```

- Littéral `(a, b, ...)` ; un tuple à un élément s'écrit `(a,)` (la virgule évite la
  confusion avec les parenthèses de groupement).
- Type tuple `(T0, T1, ...)` utilisable dans les annotations `let x: (i64, str)`,
  les paramètres et les types de retour.
- Accès par indice `t.0`, `t.1`, ... ; imbrication `nested.0.1` ; mutation
  `p.0 = 5`, `p.1 += 3` sur une variable `mut`. Les tuples sont **partagés par référence**
  en VM (`Rc<RefCell>`) comme les structures.
- Affichage : `print(p)` donne `(5, 5)`.
- Le lexer ne prend plus le point d'un accès `t.0.1` pour un flottant (les flottants
  `1.5`, `2.0e2` restent inchangés).
- Erreur : `E0218` accès `.N` invalide sur un tuple (indice hors bornes ou champ nommé) ;
  `E0303` / `E0306` pour un type d'élément ou de retour incompatible.
- **Backend natif** : les tuples sont refusés explicitement (`tuple (a, b) : non supporté
  par le backend natif (utilisez kora run)`). Limites : pas de destructuration
  `let (a, b) = ...`, pas de comparaison `==` entre tuples.

## 5 sexies. Slices (vues sur un `vec`)

```kora
fn sum(s: slice[i64]) -> i64
    let mut acc = 0
    for x in s
        acc += x
    return acc

fn main() !io
    let mut v = vec[i64](6, 0)
    for i in 0..6
        v[i] = i * 10
    let mut s = v[1..4]        # vue sur v[1], v[2], v[3] (borne haute exclue)
    print(s.len)               # 3
    print(s[0])                # 10
    s[1] = 99                  # écrit dans v[2] (vue partagée, pas de copie)
    print(v[2])                # 99
    print(sum(s))              # 10 + 99 + 30 = 139
    let t = s[1..2]            # slice de slice
    let mut f = vec[f64](5, 0.0)
    let fs = f[2..5]           # slice[f64]
```

- `v[a..b]` crée une **vue** (début `a` inclus, fin `b` exclue) sur un `vec[i64]` ou
  `vec[f64]` sans copier ni allouer ; `a..a` donne une slice vide.
- Type : `slice[i64]` / `slice[f64]`, utilisable en annotation, paramètre et retour.
- `.len` donne la longueur de la vue ; `s[i]` lit ou écrit l'élément sous-jacent
  (l'écriture exige une variable ou un paramètre `mut`, comme pour les `vec`) ;
  les mutations via la vue sont visibles dans le `vec` d'origine et réciproquement.
- `for x in s` itère sur les éléments de la vue ; une slice se passe en paramètre
  (`mut s: slice[i64]` pour écrire via la vue).
- Affichage : `print(fs)` donne `slice[f64](len=3)`.
- Bornes vérifiées à l'exécution : `Kora panic: index hors bornes` (rc 101) si
  `a < 0`, `b < a`, `b > len` ou `i >= s.len`.
- Erreurs : `E0219` slice sur un type qui n'est ni `vec[T]` ni `slice[T]`, `E0305` borne
  non entière, `E0303` élément incompatible, `E0201` écriture via une slice non `mut`.
- **Backend natif** : les slices ne sont pas compilées ; le backend refuse explicitement
  (`for x in s : ... backend natif`, `slice v[a..b] : non supporté par le backend natif`)
  au lieu de produire un binaire faux. Limites : pas de `slice` de `str`, pas de bornes
  ouvertes (`v[1..]`).

## 5 septies. Modules `mod` et visibilité `pub`

```kora
mod math
    pub fn square(x: i64) -> i64
        return x * x

    pub fn cube(x: i64) -> i64
        return math.square(x) * x

    fn secret() -> i64          # privé : inaccessible hors de `math`
        return 42

    pub fn safe_secret() -> i64
        return math.secret()

    pub type Vec2
        x: i64
        y: i64

    pub fn dot(a: math.Vec2, b: math.Vec2) -> i64
        return a.x * b.x + a.y * b.y

mod outer
    pub fn one() -> i64
        return 1

    mod inner
        pub fn two() -> i64
            return 2

fn main() !io
    print(math.square(5))           # 25
    print(math.cube(3))             # 27
    let v = math.Vec2 { x: 1, y: 2 }
    print(math.dot(v, v))           # 5
    print(outer.inner.two())        # 2
```

- `mod nom` ouvre un bloc indenté d'éléments `fn`, `type` et `mod` imbriqués. Les noms sont
  qualifiés par le chemin du module : `math.square`, `math.Vec2`, `outer.inner.two`.
- `pub` rend un élément visible hors de son module ; sans `pub`, l'élément n'est utilisable
  que depuis l'intérieur du module (`E0220` sinon : fonction ou type privé). Le `pub` d'un
  `mod` imbriqué ne rend pas ses contenus publics : chaque élément porte son propre `pub`.
- Appels qualifiés `nom.fonction(args)` (chemins imbriqués acceptés) ; littéraux qualifiés
  `nom.Type { champ: valeur }` ; types qualifiés `nom.Type` dans les annotations, paramètres
  et retours.
- Les modules sont **mis à plat** à la compilation (les noms sont préfixés) : ils n'isolent
  ni les variables globales (il n'y en a pas) ni les effets. `import "chemin.kora"` et `mod`
  peuvent être combinés ; les doublons de nom qualifié sont refusés.
- Vérificateur : `E0220` élément privé ou type privé utilisé hors de son module ; `E0302`
  fonction inconnue pour un `math.nope()` inexistant.
- `kora fmt` reconstruit les blocs `mod` (imbrication et `pub` conservés).
- Backend natif : les fonctions de module (sans type/struct de module) sont compilées et
  produisent le même résultat que la VM ; les types de module s'exécutent en VM et sont
  refusés explicitement en natif (accès aux champs).
- Limite : pas de résolution relative implicite entre éléments d'un même module (écrire
  `math.secret()` et non `secret()`) ; `enum` dans un `mod` refusé explicitement ; les
  imports entre fichiers restent à plat (`import "chemin.kora"`).

## 5 octies. Closures

```kora
fn apply(f: fn(i64) -> i64, x: i64) -> i64
    return f(x)

fn main() !io
    let double = |x| x * 2
    print(double(21))              # 42
    let mut k = 10
    let addk = |x| x + k
    k = 100
    print(addk(5))                 # 15 : k est capturé par valeur à la création
    print(apply(double, 5))        # 10
    print(apply(|x| x * x, 7))     # 49
    let add2 = |a, b| a + b
    print(add2(2, 3))              # 5
    let five = || 5                # closure sans paramètre
    print(five())                  # 5
    let compose = |x| double(x) + 1
    print(compose(4))              # 9
```

- Syntaxe `|x, y| expr` (corps = **une expression**) ; `|| expr` pour zéro paramètre ;
  les paramètres ne portent pas d'annotation de type.
- Une closure est une **valeur** : `let f = |x| x * 2`, passage en argument, appel
  `f(1)`, retour depuis une fonction. Elle capture l'environnement **par valeur** au moment
  de sa création (modifier `k` ensuite ne change pas `addk`).
- Type `fn(T1, T2) -> R` (ou `fn(T)` si le retour est `unit`) utilisable dans les
  annotations, paramètres et retours. Le vérificateur accepte toute closure pour ce type
  (les types des paramètres ne sont pas contrôlés statiquement) et signale `E0302` si on
  appelle une variable qui n'est pas une fonction ; une variable inconnue dans le corps est
  signalée `E0202`.
- Affichage : `print(double)` donne `<closure>`.
- Erreurs d'exécution : nombre d'arguments différent → `Kora panic: closure ... attend N
  argument(s), recu M` (rc 101).
- `kora fmt` restitue `|x| expr` et `fn(i64) -> i64`.
- **Backend natif** : refus explicite (`closure |x| ... : non supporté par le backend natif
  (utilisez kora run)`). Limites : corps limité à une expression (pas de bloc `|x| ...`
  multi-lignes), pas de récursion de closure, pas de mutation des variables capturées,
  pas de contrôle statique des types d'arguments.

## 5 nonies. `defer`

```kora
fn greet() -> i64 !io
    defer print("fin 1")
    defer print("fin 2")
    print("corps")
    return 7

fn early(n: i64) -> i64 !io
    defer print("quitte")            # defer de fonction : tourne toujours en quittant early
    if n == 1
        defer print("bloc if")       # defer du bloc if : tourne en quittant le if
        print("dans if")
        return 1
    print("apres")
    return 0

fn main() !io
    print(greet())     # corps, fin 2, fin 1, 7
    print(early(1))    # dans if, bloc if, quitte, 1
    print(early(0))    # apres, quitte, 0
```

- `defer instruction` (une ligne) ou `defer` suivi d'un bloc indenté : l'instruction ou le
  bloc est **enregistré** à l'endroit où le `defer` est rencontré, puis **exécuté à la sortie
  du bloc** (fonction, `if`, `while`, `for`, `match`, `region`) qui le contient.
- Les `defer` d'un même bloc s'exécutent en ordre **inverse** de leur enregistrement (LIFO) :
  le dernier `defer` posé est le premier exécuté.
- Ils s'exécutent aussi quand le bloc est quitté par `return`, `break`, `continue` ou par une
  erreur d'exécution (panic) ; un `defer` placé après un `return` n'est jamais enregistré et
  ne s'exécute donc pas. Un `return`/`break`/`continue` dans le corps d'un `defer` n'a pas
  d'effet sur le contrôle du bloc appelant.
- Le corps d'un `defer` est vérifié là où il est écrit (une variable inconnue est signalée
  `E0202`) ; un `print` dans un `defer` compte comme effet `!io` de la fonction (`E0312`
  sinon). Les variables sont lues au moment de l'exécution du `defer`, pas à son
  enregistrement.
- `kora fmt` conserve `defer instruction` sur une ligne et reformate les corps multi-lignes
  en bloc indenté ; la sortie reste exécutable.
- **Backend natif** : refus explicite (`defer : non supporte par le backend natif (utilisez
  kora run)`). Limites : pas de `defer` dans une closure (corps expression uniquement), pas
  d'arguments ni de récupération d'erreur (« recover »).

## 5 decies. Constantes `const`

```kora
const N = 5                       # constante de premier niveau (visible partout)
const DOUBLE = N * 2              # peut utiliser les constantes precedentes
const PI: f64 = 3.5               # annotation de type optionnelle (verifiee : E0303)
const GREET = "bonjour"

fn sq(x: i64) -> i64
    return x * x

const SIXTEEN = sq(4)             # appel de fonction pure autorise (evalue avant `main`)

fn area(r: f64) -> f64
    return PI * r * r

fn f(N: i64) -> i64               # un parametre (ou un `let`) de meme nom masque la constante
    return N * 100

fn localdef() -> i64
    const LOCAL = 10              # `const` local : comme `let` sans `mut`
    return LOCAL + N

fn main() !io
    print(N)                      # 5
    print(DOUBLE)                 # 10
    print(GREET)                  # bonjour
    print(SIXTEEN)                # 16
    print(area(2.0))              # 14.000000
    print(f(2))                   # 200 : le parametre N vaut 2
    print(localdef())             # 15
```

- `const nom = expression` ou `const nom: Type = expression` au **premier niveau** (entre les
  declarations de fonctions/types) : la constante est evaluee **une fois**, dans l'ordre de
  declaration, avant l'appel a `main`, puis elle est visible dans toutes les fonctions. Une
  constante peut en utiliser une autre declaree avant elle et appeler une fonction pure.
- Une constante de premier niveau doit etre **pure** : un appel `!io` (ex. `print`) est refuse
  (`E0312`). Un parametre ou une variable locale (`let`/`const`) de meme nom masque la
  constante dans la fonction ; deux constantes de meme nom (ou une constante et une fonction)
  sont refusees (`E0101`).
- `const` **local** (dans une fonction) : identique a `let` sans `mut` (liaison immuable) ;
  toute tentative de reassignation est refusee (`E0201`).
- `kora fmt` recrit `const nom [: Type] = ...` en tete de programme et les `const` locales ;
  la sortie reste executable (`2.0` reste `2.0`).
- **Backend natif** : les constantes de premier niveau **entieres** (litteraux ou expressions
  entieres pliables a la compilation : `+ - * / %`, `& | ^`, `<< >>`, negation unaire, `as
  i64`, references a des constantes precedentes) sur 32 bits signes sont supportees et
  remplacees par leur valeur (cas differentiel `const_int`). Toute autre constante de premier
  niveau (flottante, chaine, booleenne, appel de fonction, hors 32 bits) est refusee
  explicitement (`backend natif`, cas `native_rejects_const_float`). Les `const` locales sont
  supportees en natif comme des `let`.
- Limite : pas de `const` dans un bloc `mod` ni d'export de constante entre fichiers via
  `import` (les constantes importees sont connues, mais un doublon de nom est refuse).

## 5 undecies. Destructuration de tuples

```kora
fn divmod(a: i64, b: i64) -> (i64, i64)
    return (a / b, a % b)

fn main() !io
    let (q, r) = divmod(17, 5)      # q = 3, r = 2
    let (x, mut y) = (1, 2)         # seul `y` est reassignable
    y = y + 10                      # x = 1, y = 12 (x = ... serait refuse : E0201)
    let (mut a, mut b) = (3, 4)     # plusieurs variables mutables
    a = a * b                       # a = 12
    b = b + 1                       # b = 5
    print(q + r + x + y + a + b)    # 35
```

- `let (a, b) = valeur` decompose un **tuple** en variables locales, dans l'ordre des
  elements. Chaque nom peut etre precede de `mut` pour etre reassignable (`let (a, mut b) =
  (1, 2)`) ; sans `mut`, la variable est immuable (`E0201` en cas d'affectation).
- La valeur peut etre un litteral `(1, 2)`, un appel de fonction retournant un tuple, une
  variable ou un parametre de type tuple `(T0, T1)`. Les elements sont **copies** (les
  valeurs partagees comme les structures et les slices restent partagees par reference).
- Verificateur : `E0221` si la valeur n'est pas un tuple ou si le nombre de variables
  differe de la taille du tuple (le message indique les deux nombres) ; `E0202` pour une
  variable inconnue dans la valeur ; les variables sont ensuite connues avec le type de leur
  element (accès `q + 1`, passage en argument, etc.).
- `kora fmt` restitue `let (a, mut b) = ...` ; la sortie reste executable.
- **Backend natif** : refus explicite (`destructuration let (a, b) = ... : non supporte par
  le backend natif (utilisez kora run)`), comme les tuples. Limites : pas de motif imbrique
  (`let (a, (b, c)) = ...` est refuse au parsing), pas de `let (a, b) = ...` comme cible
  d'affectation (`(a, b) = ...`), pas de `for (a, b) in ...`.

## 5 duodecies. Interpolation de chaînes

```kora
fn add(a: i64, b: i64) -> i64
    return a + b

fn main() !io
    let nom = "Kora"
    let n = 3
    let t = (7, 8)
    let p = Point { x: 1, y: 2 }
    print("bonjour {nom} x{n}")                  # bonjour Kora x3
    print("somme = {2 + 3 * 4} appel {add(n, 4)}") # somme = 14 appel 7
    print("tuple {t.0} {t.1} point {p.x} {p.y}") # tuple 7 8 point 1 2
    print("accolades {{x}} et {nom}")            # accolades {x} et Kora
    print("{str_upper(nom)}!")                   # KORA!
```

- Dans une chaîne, `{expression}` est remplacé par la valeur de l'expression, affichée comme
  avec `print` (entiers, flottants `1.500000`, booléens `1`/`0`, chaînes telles quelles,
  tuples `(a, b)`, structures `Point { x: 10, y: 9 }`, closures `<closure>`). L'expression
  peut être une variable, un calcul, un appel de fonction, un accès `t.0`, `p.x`, une
  méthode de chaîne (`str_upper`, `str_slice`, ...), un `as`, un index `v[i]`, etc. ; elle
  peut référencer les variables locales (et les constantes) en portée.
- `{{` et `}}` produisent une accolade littérale `{` et `}` dans le texte. Pour cette
  raison, dans une chaîne interpolée, une accolade isolée doit être doublée : `"a } b"` est
  refusé (« Accolade `}` sans `{` »), il faut écrire `"a }} b"`.
- Une chaîne sans `{` ni `}` reste une chaîne ordinaire (aucun changement).
- Erreurs de syntaxe (au parsing, sur la chaîne) : `{` non fermée, `}` isolée, `{}` vide,
  expression interne invalide (`{1 +}`) ou mal terminée (`{x y}`). Les erreurs de
  vérification à l'intérieur d'une interpolation (variable inconnue `E0202`, type,
  fonction inconnue `E0302`, ...) pointent sur la bonne colonne de la ligne.
- Une interpolation est **pure** (comme la concaténation) ; seule une expression interne
  `!io` (ex. `{clock_ms()}`) impose l'effet `!io` à la fonction englobante (`E0312`).
- `kora fmt` restitue exactement `"texte {expr} texte"` avec les accolades littérales
  doublées ; la sortie reste exécutable.
- **Backend natif** : refus explicite (`chaine interpolee ... : non supporte par le backend
  natif (utilisez kora run)`), cas différentiel `native_rejects_interp`.
- Limites : pas de spécificateur de format (`{x:.2}`) ; interpolation imbriquée
  (`"{"a {b}"}"`) non prise en charge de façon garantie ; `fmt` n'échappe pas les caractères
  de contrôle dans les littéraux (comme pour les chaînes ordinaires).

## 5 terdecies. FFI C portable (`extern "C"`)

Déclarer des fonctions C d'une bibliothèque système et les appeler comme des fonctions Kora
ordinaires (sans `win(...)`) :

```kora
extern "C" "ucrtbase.dll"
    fn strlen(s: str) -> i64
    fn malloc(n: i64) -> i64
    fn free(p: i64)

extern "C"
    fn atoi(s: str) -> i64

fn main() !io !ffi
    let p = malloc(16)
    mem_store8(p, 0, 72)
    mem_store8(p, 1, 0)
    print(ptr_str(p))
    print(atoi("42"))
    free(p)
```

- **Syntaxe** : un ou plusieurs blocs de premier niveau `extern "C" ["dll"]` indentés, une
  déclaration `fn nom(p: Type, ...) [-> Type]` par ligne. La DLL est optionnelle : par défaut
  `ucrtbase.dll` sous Windows ; sous Linux (`--target linux`), les noms sont résolus dans
  `libc.so.6` puis `libm.so.6`. Ni `mut`, ni effets (`!io`…), ni `pub`/`mod`. `kora fmt`
  regroupe les déclarations par bibliothèque, en tête de fichier (sortie idempotente).
- **Types acceptés** : `i64`, `bool`, `str` (pointeur `char*` NUL-terminé) et `unit` (retour
  seulement) ; **6 paramètres maximum** (ABI Win64 : `rcx`, `rdx`, `r8`, `r9`, puis pile).
  Tout autre type (`f64`, structure, tuple, `vec`, slice) ou plus de 6 paramètres → **`E0222`**
  (`kora explain E0222`). Un `str` passé à C doit être NUL-terminé : les littéraux Kora le
  sont ; une chaîne construite à l'exécution doit l'être aussi (sinon comportement indéfini).
- **Noms** : un extern ne peut pas porter le nom d'un builtin, d'un autre extern (`E0101`)
  ni d'une fonction Kora (`E0102`) ; paramètres dupliqués → `E0101`.
- **Appels** : fonction ordinaire ; arité (`E0301`) et types (`E0307`) vérifiés ; l'appel
  exige l'effet **`!ffi`** (`E0315`), comme les builtins Win32. Un retour `bool` est
  normalisé (`0`/`1`) à partir de la valeur C non nulle ; un retour `unit` est ignoré.
- **Backend PE32+ (Windows)** : chaque DLL externe devient un descripteur d'import réel (en
  plus de kernel32/user32/gdi32/comdlg32) ; le binaire importe la vraie bibliothèque
  (`ucrtbase.dll` par défaut). Les callbacks C (`qsort`, `qsort_s`, `bsearch_s`…) se passent
  avec `fn_addr("nom")` — ABI Win64 uniquement, donc valables sur PE seulement. Attention :
  pour `qsort_s` / `bsearch_s`, le premier argument du callback est le **contexte** (pas
  l'élément).
- **Backend ELF (`--target linux`)** : si le programme contient au moins un extern, l'ELF
  passe en mode **dynamique** : `PT_INTERP` (`/lib64/ld-linux-x86-64.so.2`), `DT_NEEDED`
  `libc.so.6` et `libm.so.6`, symboles `SHN_UNDEF` dans `.dynsym` avec un `DT_HASH` SysV
  réel, une GOT par symbole (`R_X86_64_GLOB_DAT`) et des **trampolines** qui traduisent
  l'ABI Win64 interne (`rcx`/`rdx`/`r8`/`r9` + pile) vers l'ABI SysV (`rdi`/`rsi`/`rdx`/
  `rcx`/`r8`/`r9`) avant de sauter par la GOT ; le slot d'import 0 passe par `exit` de libc
  pour vider les tampons stdio à la sortie. Sans aucun extern, l'ELF reste **statique zéro
  libc** (un seul `PT_LOAD`, ni `PT_INTERP` ni `PT_DYNAMIC`).
- **VM (`kora run`)** : un appel extern échoue explicitement avec `` `nom` (extern "C") n'est
  pas disponible dans la VM : compilez en natif avec `kora build` `` ; `kora check` et
  `kora fmt` fonctionnent.
- **Limites connues** : pas de flottants (`f64`), structures, tuples, `vec` ni slices dans
  les signatures ; callbacks `fn_addr` réservés au PE (ABI SysV non gérée) ; `snprintf` /
  `sprintf` ne sont **pas** exportés par `ucrtbase.dll` (ils le sont par glibc : le test
  Linux `extern_c_six_args` utilise `snprintf` à 6 arguments) ; l'ordre entre `print` Kora
  (tampon vidé par `exit`) et `puts` C (stdio) n'est pas garanti ; toute fonction déclarée
  doit exister réellement dans la bibliothèque, sinon le chargement du binaire échoue ;
  sous ELF dynamique, les appels système directs des shims ne sont plus utilisés pour les
  imports kernel32 (ils passent par la libc).

## 5 bis. Enums, `match`, `Option` et `Result`

```kora
enum Shape
    Circle(i64)
    Rect(i64, i64)
    Empty

fn area(s: Shape) -> i64
    match s
        Shape.Circle(r)
            return 3 * r * r
        Shape.Rect(w, h)
            return w * h
        _
            return 0
    return -1
```

- `enum Nom` déclare des variantes avec ou sans champs. Construction : `Nom.Variante(args)`
  (le nom d'enum commence par une majuscule ; `p.x` en minuscule reste un accès de champ).
- `match expr` est une **instruction** : chaque bras est un motif indenté suivi d'un bloc
  indenté. Les motifs sont `Nom.Variante`, `Variante`, `Nom.Variante(x, y)` ou `_`.
  Le premier bras qui correspond s'exécute (`break`/`continue`/`return` s'y propagent).
- `Option` (`Option.Some(v)` / `Option.None`) et `Result` (`Result.Ok(v)` / `Result.Err(e)`)
  sont des enums prédéfinis, utilisables comme types de retour (`-> Option`, `-> Result`).
- Erreurs : `E0212` variante/enum inconnu, `E0213` arité de constructeur, `E0214` liaisons
  du motif, `E0215` motif incompatible avec le type testé.
- Le backend natif refuse `match` et les constructions d'enum par une erreur `backend natif`
  explicite : ces programmes s'exécutent en VM (`kora run`).

## 5 ter. Génériques (premier jet)

```kora
fn id[T](x: T) -> T
    return x

fn max_gen[T](a: T, b: T) -> T
    if a > b
        return a
    return b
```

- Les paramètres de type se déclarent entre crochets après le nom : `fn nom[T, U](...)`.
- Ils s'utilisent comme n'importe quel type dans les paramètres et le type de retour.
- Le vérificateur **infère** `T` à partir des types réels des arguments au moment de l'appel
  (`id(42)` donne `i64`, `id("x")` donne `str`, `id(1.5)` donne `f64`). Un argument
  incompatible avec l'inférence déclenche `E0307`.
- Limites actuelles : pas de génériques sur les `type`/`enum`, pas de paramètres de type
  imbriqués (`vec[T]`), pas de contraintes explicites ; le backend natif refuse les fonctions
  génériques par une erreur `backend natif` explicite (exécution en VM uniquement).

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
  utilise, sinon erreur de compilation (`E0312`–`E0315`) :
  - `!io` (`E0312`) : `print`, `input`, `read_file`, `write_file`, `file_exists`,
    `delete_file`, `env_get`, `arg_*`, `now_ms`, `clock_ms`, `sleep_ms`, `unix_ms`,
    `random_int`, `random_f64`, `net_*`, `mem_*`… L'effet
    doit aussi être déclaré par toute fonction qui appelle une fonction `!io`.
  - `!alloc` (`E0313`), `!mut` (`E0314`) : reconnus par l'analyse d'effets.
  - `!ffi` (`E0315`) : requis pour `win(...)`, `mem_alloc`, `mem_load*`, `mem_store*`,
    `fn_addr`, `ptr_str` — vérifié au site d'appel. `!io` seul ne suffit plus pour la FFI.
- Les paramètres `mut` sont autorisés (`mut ps: table[Particle]`).
- `requires condition` : la condition doit être de type `bool` (`E0308`), et elle est
  **vérifiée à l'exécution** à l'entrée de la fonction, en natif comme en VM : si elle est
  fausse → `Kora panic: precondition non respectee (requires)` (code 101). Les fonctions avec
  `requires` ne passent ni par les fast paths ni par l'inlining du backend natif.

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
| `win("Nom", args...)` | variadique `→ i64` | `!io` + `!ffi` | appelle une fonction Win32 importée (kernel32, user32, gdi32, comdlg32) — **cible Windows uniquement** |
| `mem_alloc(n)` | `i64 → i64` | `!ffi` | `VirtualAlloc` zéro-rempli ; panic si échec |
| `mem_load64/32/8(ptr, off)` | `(i64, i64) → i64` | `!ffi` | lecture mémoire |
| `mem_store64/32/8(ptr, off, val)` | `(i64, i64, i64) → unit` | `!ffi` | écriture mémoire |
| `fn_addr("nom")` | `str → i64` | `!ffi` | adresse d'une fonction Kora (callbacks) |
| `ptr_str(ptr)` | `i64 → str` | `!ffi` | retype un pointeur en `str` |

L'effet `!ffi` est contrôlé au site d'appel (`E0315`) : une fonction qui appelle l'un de ces
builtins doit déclarer `!ffi` dans sa signature, et toute fonction qui appelle une telle
fonction doit aussi déclarer `!ffi` (comme pour `!io`).

Sur la **cible Linux** (`--target linux`), `win(...)` est refusé à la compilation (message
`Erreur backend natif x86-64: win(...) n'est pas supporté pour la cible Linux (ELF) …`) : la
FFI Win32 (user32/gdi32/comdlg32) est réservée à Windows. `mem_alloc`, `mem_load*`,
`mem_store*`, `fn_addr` et `ptr_str` restent disponibles (allocation via `mmap`/`munmap`).
La FFI C portable (`extern "C"`) fonctionne sur les deux cibles (PE32+ et ELF dynamique) :
voir le § 5 terdecies.

### 11.5 Stdlib étendue — lot 1 : chemins, hasard, temps, JSON/formatage (VM uniquement)

Ces builtins sont disponibles avec `kora run` ; le backend natif les **refuse explicitement** à
la compilation (`Erreur backend natif x86-64: \`nom\` : non supporte par le backend natif
(utilisez \`kora run\`)`), pour PE32+ comme pour ELF. Il en va de même pour tous les builtins
des lots 1 et 2.

| Builtin | Signature | Effet | Description |
| :--- | :--- | :--- | :--- |
| `path_join(a, b)` | `(str, str) → str` | — | joint `a` et `b` avec `/` ; `b` absolu (commence par `/`) → `b` ; séparateurs finaux de `a` retirés ; `b` vide → `a` sans séparateur final |
| `path_basename(p)` | `str → str` | — | dernier composant (`"/a/b/"` → `"b"`, `"/"` → `""`) |
| `path_dirname(p)` | `str → str` | — | dossier parent (`"a.txt"` → `"."`, `"/a"` → `"/"`, `"/a/b/"` → `"/a"`) |
| `path_ext(p)` | `str → str` | — | extension sans le point (`"a.tar.gz"` → `"gz"` ; `".bashrc"` et `"noext"` → `""`) |
| `random_seed(seed)` | `i64 → unit` | — | (ré)initialise le générateur : état = `seed ^ 0x9E3779B97F4A7C15`, jamais nul |
| `random_int(lo, hi)` | `(i64, i64) → i64` | `!io` | entier dans `[lo, hi[` ; `hi <= lo` → `lo` |
| `random_f64()` | `→ f64` | `!io` | flottant dans `[0, 1[` |
| `unix_ms()` | `→ i64` | `!io` | millisecondes depuis l'époque Unix (horloge murale) |
| `json_escape(s)` | `str → str` | — | échappe `"`, `\`, `\n`, `\r`, `\t` et les caractères `< 0x20` (`\uXXXX`), **sans** guillemets englobants |
| `format_f64(x, decimals)` | `(f64, i64) → str` | — | `x` formaté avec `decimals` décimales (borné à `0..=17`), arrondi le plus proche |

- **Générateur** : xorshift64\* (état 64 bits, multiplicateur `0x2545F4914F6CDD1D`), graine
  initiale fixe `0x9E3779B97F4A7C15` (= état de `random_seed(0)`). Une exécution sans
  `random_seed` est donc **déterministe** d'un lancement à l'autre ; `random_int` tire sans
  biais par multiplication (`((r × plage) >> 64) + lo`).
- **Effets** : `random_int`, `random_f64` et `unix_ms` exigent `!io` (`E0312`) ; chemins,
  `json_escape`, `format_f64` et `random_seed` sont purs (utilisables dans une fonction sans
  effet et dans une `const`).
### 11.6 Stdlib étendue — lot 2 : collections, JSON plat, réseau TCP (VM uniquement)

**Collections** (valeurs passées par référence, mutées en place ; ordre **trié** pour `map`/`set`
donc déterministe ; clés `str`) :

| Builtin | Signature | Effet | Description |
| :--- | :--- | :--- | :--- |
| `map_new()` | `→ map` | — | map vide (clés `str`, ordre trié) |
| `map_set(m, key, value)` | `(map, str, T) → unit` | — | insère ou remplace `key` |
| `map_get(m, key)` | `(map, str) → T` | — | valeur associée, ou `0` si absente |
| `map_has(m, key)` | `(map, str) → bool` | — | `key` présente ? |
| `map_delete(m, key)` | `(map, str) → bool` | — | supprime `key` ; `true` si elle existait |
| `map_len(m)` | `map → i64` | — | nombre de clés |
| `map_key_at(m, i)` | `(map, i64) → str` | — | `i`-ème clé (ordre trié) ; `""` hors bornes |
| `set_new()` | `→ set` | — | ensemble vide de `str` (ordre trié) |
| `set_add(s, key)` | `(set, str) → bool` | — | ajoute `key` ; `true` si nouvel élément |
| `set_has(s, key)` | `(set, str) → bool` | — | appartenance |
| `set_remove(s, key)` | `(set, str) → bool` | — | retire `key` ; `true` si présent |
| `set_len(s)` | `set → i64` | — | cardinal |
| `set_at(s, i)` | `(set, i64) → str` | — | `i`-ème élément (ordre trié) ; `""` hors bornes |
| `queue_new()` | `→ queue` | — | file FIFO vide |
| `queue_push(q, value)` | `(queue, T) → unit` | — | ajoute en queue |
| `queue_pop(q)` | `queue → T` | — | retire la tête ; `unit` si vide |
| `queue_peek(q)` | `queue → T` | — | tête sans retirer ; `unit` si vide |
| `queue_len(q)` | `queue → i64` | — | taille |

- Les collections n'ont pas de type dédié dans le vérificateur (paramètres `Unknown`) : elles
  se passent librement aux fonctions (une fonction peut déclarer `m: str` pour recevoir une
  map, le partage par référence est conservé). `for i in 0..map_len(m)` + `map_key_at(m, i)`
  permet d'itérer dans un ordre déterministe.
- `print(map)` affiche `map(len=N)`, `print(set)` `set(len=N)`, `print(queue)` `queue(len=N)`.

**JSON plat** (objet de premier niveau, valeurs scalaires ou brutes) :

| Builtin | Signature | Effet | Description |
| :--- | :--- | :--- | :--- |
| `json_valid(s)` | `str → bool` | — | syntaxe JSON valide (objet, tableau, chaîne, nombre, `true`/`false`/`null`) ? |
| `json_has(s, key)` | `(str, str) → bool` | — | membre `key` présent dans l'objet de premier niveau ? |
| `json_get_str(s, key, raw)` | `(str, str, bool) → str` | — | valeur du membre : chaîne **décodée** (échappements `\n`, `\uXXXX`, paires de substitution) si `raw == false`, texte JSON brut sinon ; nombres/booléens/`null` → texte brut ; objet/tableau → texte JSON brut ; absent ou JSON invalide → `""` |
| `json_get_int(s, key)` | `(str, str) → i64` | — | membre entier (flottant tronqué, chaîne numérique acceptée) ; absent → `0` |

- Les accolades d'un JSON littéral dans une chaîne Kora doivent être doublées (`"{{"a": 1}}"`),
  règle de l'interpolation (§ 5 duodecies) ; `json_escape` produit le texte à insérer entre
  guillemets (il n'ajoute pas les guillemets).
- Limite : seul le premier niveau d'un objet est lu (`json_get_str` renvoie le texte brut d'un
  objet/tableau imbriqué, que l'on peut repasser à `json_has`/`json_get_*`).

**Réseau TCP client** (`!io`) :

| Builtin | Signature | Effet | Description |
| :--- | :--- | :--- | :--- |
| `net_connect(host, port)` | `(str, i64) → i64` | `!io` | ouvre une connexion TCP vers `host:port` ; retourne une poignée `> 0`, ou `0` en cas d'échec (port hors `1..=65535`, hôte invalide, connexion refusée) ; délais de lecture/écriture 5 s |
| `net_send(h, data)` | `(i64, str) → i64` | `!io` | envoie tous les octets ; nombre d'octets envoyés, `-1` si poignée invalide ou erreur |
| `net_recv(h, max)` | `(i64, i64) → str` | `!io` | lit jusqu'à `max` octets (borné à `1..=1048576`) ; renvoie `""` en fin de flux (EOF), sur erreur ou poignée invalide |
| `net_close(h)` | `i64 → unit` | `!io` | ferme la connexion (sans effet si la poignée est inconnue) |

- Boucle de lecture jusqu'à EOF : `let mut r = net_recv(h, 1024)` puis `while r != ""`.
- Pas de serveur TCP ni DNS asynchrone ; une poignée n'est valide que dans le processus courant.

**Tests** : `tests/test_stdlib.py` (stdlib seule, 97 cas dont serveur TCP loopback local en
Python) vérifie les sorties de `kora run` (séquence du PRNG recalculée indépendamment en
Python), le typage (`E0301`/`E0307`), les effets (`E0312`, y compris dans `const` et pour
`net_*`) et le refus natif des 36 builtins (PE32+ et ELF).

## 12. Sécurité à l'exécution (natif **et** VM, parité garantie)

Chaque situation produit le **même message** et le **même code de sortie** sur `kora build`
et sur `kora run` (vérifié par `tests/security_audit.py`) :

| Situation | Comportement |
| :--- | :--- |
| Index hors bornes sur `vec` (lecture **et** écriture, y compris via un paramètre) ou `str_char`/`str_code` | `Kora panic: index hors bornes`, sortie **101** |
| Division ou modulo par zéro | `Kora panic: division par zero`, sortie **101** |
| Allocation invalide (`vec`/`table` de taille ≤ 0 ou > 268 435 456) | `Kora panic: allocation invalide`, sortie **101** |
| Précondition `requires` fausse à l'entrée d'une fonction | `Kora panic: precondition non respectee (requires)`, sortie **101** |
| Récursion au-delà de 10 000 appels actifs | `Kora panic: debordement de pile (recursion trop profonde)`, sortie **101** - en VM **et** en natif (compteur de profondeur dans le `.bss`) |
| `i64::MIN / -1` | résultat enveloppant `i64::MIN` (pas de panic) ; `i64::MIN % -1` = `0` |

Un `vec` porte sa longueur dans un en-tête de 8 octets placé avant les données
(`[ptr-8] = len`) : le backend natif la relit pour un `vec` reçu en paramètre et pour
`.len` / `len(v)`. Les tables SoA et les buffers FFI n'ont pas d'en-tête et ne sont pas
bornés à l'exécution.

Le tampon `stdout` est vidé avant toute panic. Le contrat complet (ce qui est garanti et ce
qui ne l'est pas : débordement `i64` enveloppant, FFI, tables SoA, `region`, chaînes) est
dans [SECURITY.md](../SECURITY.md).

## 12 bis. Codes d'erreur du vérificateur (`kora check`)

| Code | Signification |
| :--- | :--- |
| `E0101` / `E0102` | type déjà défini / fonction ou nom déjà défini (doublon ; aussi : nom d'extern en conflit avec un builtin ou un autre extern) |
| `E0201` / `E0203` | affectation à une variable, un élément de tableau ou un objet non mutable (ajoutez `mut`) |
| `E0202` | tableau inconnu |
| `E0210` / `E0211` | champ inexistant sur le type / type inconnu dans `table[T]` |
| `E0222` | déclaration `extern "C"` invalide : type non supporté (`f64`, structure, tuple, `vec`, slice…) ou plus de 6 paramètres (voir § 5 terdecies) |
| `E03xx` | voir ci-dessous (typage, appels, effets) |
| `E0301` / `E0302` | nombre d'arguments incorrect / fonction inconnue |
| `E0303` | type incompatible : annotation `let`, affectation, élément de `vec`, initialisation `vec[T](n, val)` |
| `E0304` | opérateur invalide avec `str` (`5 + "a"`, `"a" - "b"`, `"a" * "b"`, `"a" & 1`…) ; autorisés : `str + str`, `str * i64`, comparaisons |
| `E0305` | indice de tableau ou taille de `vec` non `i64` (`a["x"]`, `a[1.5]`) |
| `E0306` | type de retour incompatible, ou `return` sans valeur dans une fonction `-> T` |
| `E0307` | argument de type incompatible avec le paramètre déclaré |
| `E0308` | condition `requires` non booléenne (`requires 1`, `requires "x"`) |
| `E0312` / `E0313` / `E0314` / `E0315` | effet `!io` / `!alloc` / `!mut` / `!ffi` manquant dans la signature |

Erreurs du **backend natif** (pas des codes `E0xxx` : message `Erreur backend natif x86-64: …`
à `kora build`, code de sortie 1 ; la VM exécute le programme) : itération sur une table hors
du motif vectorisé particules, assignation de champ hors motif, accès de champ
non résolu, `match`/enums (`Enum. Variante(...)`). Le message contient « backend natif ».

Les types `?` (inconnus, ex. retour de `win(...)`) sont acceptés partout ; `print` et `win`
sont variadiques. Les codes sont testés dans `tests/test_typecheck.py`.

## 13. Ligne de commande

```
kora check <fichier.kora> [--json]    Vérifie types, effets et coût mémoire
kora cost  <fichier.kora> [--json]    Analyse boucles vectorisables et allocations
kora ast   <fichier.kora> [--json]    Exporte l'AST en JSON (pour IA)
kora fmt   <fichier.kora>             Formate en syntaxe canonique (sur stdout)
kora lsp                              Lance le serveur LSP (JSON-RPC 2.0 sur stdin/stdout)
kora test  <fichier.kora>             Exécute les fonctions `test_*` en VM (PASS/FAIL,
                                      code 0 si tout passe, 1 sinon)
kora doc   <fichier.kora> [--html] [-o sortie]
                                      Documentation Markdown (défaut) ou HTML autonome
kora run   <fichier.kora>             Exécute via la VM Kora (bytecode pour le sous-ensemble
                                      noyau, sinon interpréteur d'AST)
kora build <fichier.kora> [--target windows|linux] [-o sortie] [-g|--debug]
                                      Compile en natif x86-64 : PE32+ Windows (0 CRT)
                                      ou ELF64 Linux (0 libc) ; -g ajoute les symboles de debug
```

- `kora build` produit un exécutable autonome de 2 à 10 Ko (`hello` : 2 048 octets,
  application multi-fonctions : 10 240 octets), sans dépendance CRT ni runtime.
- **Cible** : `--target windows` (alias `win`, `pe`) produit un PE32+ ; `--target linux`
  (alias `elf`) produit un ELF64. Par défaut : `windows` sur un hôte Windows, `linux` sinon.
  Une cible inconnue est refusée (code de sortie 1). Sans `-o`, la sortie s'appelle `a.exe`
  (Windows) ou `a.out` (Linux).
- Le sous-système PE est **CUI (console)** par défaut et passe en **WINDOWS (GUI)**
  automatiquement si le programme utilise une fonction Win32 hors kernel32 (cible Windows).
- **Symboles de debug** : `-g` ou `--debug` (avant ou après le fichier) ajoute les tables de
  debug (voir § 13 quater). Sans ce drapeau, les binaires sont **inchangés** (mêmes octets).
- Codes de sortie : `0` succès, `1` erreur (compilation/VM) ou test en échec (`kora test`),
  `101` panic à l'exécution.

### 13 bis. Cible Linux (`--target linux`, ELF64, zéro libc par défaut)

- **Format** : ELF64 `ET_EXEC` x86-64, point d'entrée `0x401000`. Par défaut (aucun `extern "C"`),
  un seul segment `PT_LOAD` (RWX), ni `PT_INTERP` ni `PT_DYNAMIC` : le binaire ne dépend ni de
  `libc` ni de `ld.so`. Dès qu'un `extern "C"` est déclaré, l'ELF passe en mode **dynamique**
  (voir la puce « FFI C » ci-dessous et le § 5 terdecies).
- **Runtime** : le même code machine que la cible Windows (ABI Win64 interne) ; seuls les
  appels aux 16 imports kernel32 sont redirigés, via une table d'adresses en `.rdata`, vers
  des shims en appels système Linux directs (`kora/src/elf_linux.rs`) : `exit_group`,
  `write`, `read`, `openat`, `close`, `fstat`, `newfstatat`, `unlink`, `mmap`, `munmap`,
  `clock_gettime`, `nanosleep`. Les slots GUI (user32/gdi32/comdlg32) pointent sur un stub
  de repli, et `win(...)` est refusé à la compilation pour cette cible.
- **Builtins** : `print`, `input`, `read_file`, `write_file`, `file_exists`, `delete_file`,
  `env_get`, `arg_count`, `arg_str`, `arg_int`, `now_ms`, `clock_ms`, `sleep_ms`, `mem_*`,
  `fn_addr`, `ptr_str`, chaînes et mathématiques — mêmes sorties qu'en PE32+ de référence.
  `now_ms()`/`clock_ms()` reposent sur `CLOCK_MONOTONIC` ; `clock_ms()` = millisecondes
  écoulées depuis le démarrage.
- **Arguments CLI** : `GetCommandLineA` est reconstruit depuis `argv` ; un argument contenant
  un espace ou une tabulation est mis entre guillemets pour que `arg_*` le retrouve tel quel.
- **Compilation croisée** : `kora build prog.kora --target linux` fonctionne aussi depuis un
  hôte Windows (le compilateur produit l'ELF ; l'exécution, elle, demande un noyau Linux).
- **FFI C (`extern "C"`)** : ELF dynamique (segment unique RWX, `PT_PHDR`, `PT_INTERP`
  `/lib64/ld-linux-x86-64.so.2`, `PT_DYNAMIC`, `PT_GNU_STACK`) ; `.dynsym` `SHN_UNDEF` avec un
  `DT_HASH` SysV réel et `DT_NEEDED` `libc.so.6`/`libm.so.6` ; une GOT par symbole importé
  (`R_X86_64_GLOB_DAT`) et un trampoline par extern qui traduit l'ABI Win64 interne vers l'ABI
  SysV (`rdi`/`rsi`/`rdx`/`rcx`/`r8`/`r9`) avant de sauter par la GOT ; le slot d'import 0
  passe par `exit` (libc) pour vider les tampons stdio à la sortie. Sans `extern`, rien ne
  change (ELF statique zéro libc). Validé par `tests/test_linux.py` : exécutions réelles
  (`strlen`/`strcmp`/`atoi`/`toupper`, `malloc`/`free`, `snprintf` à 6 arguments) et contrôle
  structurel de l'ELF dynamique (segments, `.dynsym`, `DT_HASH`, `RELA`, trampolines 1/2/3/6
  arguments, IAT/GOT).
- **Validation** : sur hôte Linux, `python3 tests/test_linux.py` (job CI `linux-test`,
  `ubuntu-latest`) compare l'ELF exécuté nativement à la VM, vérifie les E/S, les panics
  (code 101), le rejet de `win(...)` et l'en-tête ELF. Sur hôte non Linux, ce script
  s'arrête avec `SKIP` (code 0).

### 13 ter. Serveur LSP (`kora lsp`)

`kora lsp` démarre un serveur **Language Server Protocol** (JSON-RPC 2.0 sur stdin/stdout,
trames `Content-Length`), sans dépendance externe : il s'utilise dans tout éditeur capable
de lancer une commande comme serveur LSP (`kora lsp`).

- **Cycle de vie** : `initialize` (capacités : `textDocumentSync` complet `change: 1`,
  `hoverProvider`, `completionProvider`, `documentFormattingProvider`), `initialized`,
  `shutdown` puis `exit` (code 0 ; code 1 si `exit` arrive sans `shutdown`) ; fermer stdin
  arrête proprement le serveur.
- **Documents** : `textDocument/didOpen`, `didChange` (contenu complet), `didSave`,
  `didClose` ; le tampon de l'éditeur fait foi (pas de relecture disque). Les
  `import "chemin.kora"` sont chargés s'ils existent à côté du fichier.
- **Diagnostics** (`textDocument/publishDiagnostics`) : erreurs du lexer (`E0001`), du
  parseur (`E0002`) et du vérificateur (`E0101`, `E0102`, `E02xx`, `E03xx`, dont `E0222`
  pour `extern "C"`), avec `range` (UTF-16, 0-based), `severity` (1 = erreur), `code`,
  `source: "kora"`, message et indice (`aide: …`). Un document valide publie `[]` ;
  `didClose` efface les diagnostics.
- **Survol** (`textDocument/hover`) : mot-clé Kora, builtin (signature + description) ou
  déclaration `fn nom(` / `type Nom` du document courant.
- **Complétion** (`textDocument/completion`) : mots-clés, builtins et fonctions déclarées
  dans le document.
- **Formatage** (`textDocument/formatting`) : sortie de `kora fmt` en un `TextEdit` unique
  remplaçant tout le document (`[]` si déjà formaté, `null` si le document ne parse pas).
- **Erreurs** : méthode inconnue → erreur JSON-RPC `-32601` ; notification inconnue
  (`$/setTrace`, `$/cancelRequest`…) ignorée ; JSON invalide → `-32700`.
- **Validation** : `python tests/test_lsp.py` (stdlib seule, Windows ou Linux ; 22 cas),
  exécuté par la CI (job `build-test`).

### 13 quater. Symboles de debug (`kora build -g` / `--debug`)

`kora build fichier.kora -g -o sortie` (ou `--debug`, placé avant ou après le fichier) ajoute des
symboles de debug au binaire natif. Sans le drapeau, la sortie est **strictement identique**
(aucune table ajoutée). Le format dépend de la cible :

- **PE32+ (Windows)** : table de symboles **COFF** placée après les données des sections
  (`PointerToSymbolTable` / `NumberOfSymbols` de l'en-tête COFF), une entrée de 18 octets par
  fonction Kora (`Value` = offset dans `.text`, `SectionNumber` = 1, `Type` = 0x20 fonction,
  `StorageClass` = 2 externe), noms de 8 caractères ou moins en ligne, noms plus longs dans la
  table de chaînes (`u32` taille en tête + chaînes NUL). Ignorée par le chargeur Windows : le
  binaire s'exécute à l'identique. Ce n'est **pas** un fichier PDB.
- **ELF64 (Linux)** : sections **DWARF v4** non-ALLOC ajoutées après l'image existante
  (segment `PT_LOAD` et `p_filesz` inchangés) + table d'en-têtes de sections (`e_shoff`,
  `e_shnum = 10`, `e_shstrndx = 9`) : `.text`, `.rdata`, `.bss` (NOBITS), `.debug_abbrev`,
  `.debug_info` (une unité de compilation : `DW_AT_name`, `DW_AT_comp_dir`, `DW_AT_low_pc`,
  `DW_AT_high_pc`, `DW_AT_stmt_list`), `.debug_line` (programme d'état : `DW_LNE_set_address`,
  `DW_LNS_advance_pc` / `advance_line` / `copy` par statement, `end_sequence`), `.symtab`
  (symbole nul + une entrée `STT_FUNC` / `STB_GLOBAL` par fonction, `st_value` = adresse
  virtuelle, `st_size` = taille), `.strtab`, `.shstrtab`. Lisible par `readelf`, `gdb`,
  `objdump` ou tout débogueur DWARF. Fonctionne pour l'ELF statique et pour l'ELF dynamique
  (`extern "C"`).
- **Portée** : noms et plages des fonctions, ligne source de chaque statement (offsets dans
  `.text`, lignes 1-based) ; pas encore de variables locales ni de types, et pas de
  correspondance instruction par instruction ; le code inline est rattaché à la fonction
  appelante.
- **Validation** : `python tests/test_debug.py` (stdlib seule : parseur COFF, en-têtes ELF,
  `.debug_abbrev` / `.debug_info` / `.debug_line` / `.symtab`, exécution du PE `-g` ; en CI
  Linux : `readelf --debug-dump=info|decodedline`, `readelf -s|-l|-S` et exécution de l'ELF
  `-g`).

### 13 quinquies. VM à bytecode (`kora run`, premier jet)

`kora run` tente d'abord de **compiler tout le programme en bytecode** (`kora/src/bytecode.rs`)
et de l'exécuter sur une machine à pile écrite en Rust (pas de JIT, aucun code machine généré).
C'est un **tout ou rien** : si le moindre élément sort du sous-ensemble noyau, le programme
entier est exécuté par l'interpréteur d'AST habituel (`vm::Vm`), avec exactement les mêmes
résultats.

- **Sous-ensemble noyau compilé** : fonctions utilisateur (récursives, mutuellement
  récursives), `let` et `const` locales, assignations `=`, `+=`, `-=`, `*=`, `/=`,
  `if`/`else`, `while`, `for i in a..b`, `break`/`continue`/`return`, littéraux (`i64`,
  `f64`, `bool`, `str`), opérateurs arithmétiques, comparaisons et logiques (`and`/`or` à
  court-circuit, `not`), `+`/`*` et comparaisons sur `str`, concaténation `+=`, casts
  `as i64` / `as f64` / `as f32` / `as bool`, appels de fonctions utilisateur, builtins purs
  (`abs`, `sqrt`, `abs_f64`, `floor`, `ceil`, `round`, `sin`, `cos`, `exp`, `ln`, `pow`,
  `min`, `max`, `len`, `str_len`, `str_concat`, `str_eq`, `str_contains`, `str_slice`,
  `str_to_int`, `int_to_str`, `str_find`, `str_starts_with`, `str_ends_with`, `str_cmp`,
  `str_upper`, `str_lower`, `str_trim`, `str_repeat`, `str_char`, `str_code`,
  `str_from_code`) et `print`. Types de paramètres et de retour : `i64`, `f64`, `f32`,
  `bool`, `str`, `unit` ou `?`.
- **Repli sur l'interpréteur d'AST** (programme entier) : `const` de premier niveau,
  `enum`/`match`, structures, tuples, slices, `vec`/`table`, `for x in …`, closures, `defer`,
  `region`, destructuration, interpolation, génériques (`fn id[T]`), `requires`, `extern "C"`,
  builtins hors liste (stdlib étendue, `arg_*`, `random_*`, `unix_ms`, E/S…), accès de champ
  ou index, `cast` vers un autre type, variable utilisée hors de sa déclaration connue, et
  les **formes rapides** de la VM d'AST (récursion pure de forme `fib`, Collatz, somme
  `for i in a..b { s += i }` en O(1)), qui restent évaluées directement en Rust.
- **Sémantique identique à la VM d'AST** : mêmes fonctions Rust partagées pour l'arithmétique
  (`vm::eval_binary` : enveloppante, `i64::MIN / -1`, division ou modulo par zéro →
  `Kora panic: division par zero`, rc 101), les coercitions (`i64 → f64` sur `let` annoté,
  paramètre, retour, ou assignation à une variable flottante), les builtins chaînes et les
  messages de panic (`index hors bornes`, `debordement de pile (recursion trop profonde)`
  au-delà de 10 000 appels). Portée des variables **plate** par fonction (comme la table de
  la VM d'AST : un `let` dans un bloc réutilise la même variable). La pile d'appels du
  bytecode est explicite (les appels Kora ne consomment pas de pile Rust).
- **Diagnostic** : `KORA_VM_TRACE=1 kora run prog.kora` affiche sur stderr le moteur choisi
  (`[kora] vm: bytecode (N fonction(s), M instruction(s))` ou `[kora] vm: ast (repli)`) ;
  `KORA_NO_BYTECODE=1` force l'interpréteur d'AST (comparaison des deux moteurs). Sans ces
  variables, le comportement et les sorties sont inchangés.
- **Tests** : `tests/test_bytecode.py` (stdlib seule, 111 cas) vérifie le moteur choisi, les
  sorties attendues, la parité stricte bytecode ↔ AST (même code de retour, même stdout), les
  panics rc 101 et les replis ; exécuté par la CI Windows et Linux.
- **Limites** : premier jet sans JIT ; le bytecode couvre le noyau du langage (les
  fonctionnalités avancées et les formes rapides restent sur l'AST) ; les boucles lourdes ne
  bénéficient pas encore d'un gain mesurable.

### 13 sexies. Tests intégrés (`kora test`)

`kora test <fichier.kora>` exécute les fonctions de test du fichier : toute fonction dont le nom
commence par `test_` et **sans paramètre**, dans l'ordre de déclaration. Chaque test tourne dans
une **VM isolée** (nouvelle instance, sortie `print` capturée, `main` n'est pas appelé) ; le
fichier n'a pas besoin de `main`.

- **Réussite / échec** : un test passe s'il se termine normalement. Les assertions s'écrivent avec
  `requires` (vérifié à l'entrée de la fonction) ou via toute panique d'exécution (division par
  zéro, index hors bornes, débordement de pile, `requires` d'une fonction appelée…) : le test est
  alors `FAIL` avec `Kora panic: ...`. Les tests suivants s'exécutent quand même. Une fonction
  `test_*` avec paramètres est signalée `FAIL` (`un test `test_*` ne prend pas de parametre`).
- **Sortie** : `PASS test_nom` ou `FAIL test_nom  (raison)` par test, puis une ligne vide et
  `Kora test <fichier>: N PASS, M FAIL`. La sortie `print` d'un test est capturée : masquée s'il
  passe, réaffichée sous le `FAIL` (4 espaces d'indentation) sinon.
- **Codes de retour** : `0` si tous les tests passent, `1` sinon. Aucun `test_*` : message
  `Kora test <fichier>: aucun test (fonctions `test_*` sans parametre)` sur stderr, code 1,
  rien n'est exécuté. Erreur de vérification (types, effets…) : diagnostics sur stderr, aucun
  test exécuté, code 1.
- **Contexte** : les constantes `const` de premier niveau sont évaluées et visibles dans les
  `requires` ; les fonctions et types importés (`import`) sont disponibles ; les builtins de la
  VM s'appliquent (pas de FFI Win32 ni d'accès mémoire brut). Un test peut capturer dans sa
  sortie ce que `print` a produit avant le panic.
- **Exemple** :

  ```kora
  fn double(x: i64) -> i64
      return x * 2

  fn test_double() -> i64
      requires double(21) == 42
      return 0

  fn test_echec() -> i64
      requires double(1) == 3
      return 0
  ```

  ```
  PASS test_double
  FAIL test_echec  (Kora panic: precondition non respectee (requires))

  Kora test exemple.kora: 1 PASS, 1 FAIL
  ```

- **Tests** : `tests/test_kora_test.py` (stdlib seule, 34 cas) ; exécuté par la CI Windows et
  Linux.

### 13 septies. Documentation générée (`kora doc`)

`kora doc <fichier.kora>` lit l'AST du fichier (sans l'exécuter, sans vérification sémantique
ni fusion des imports) et imprime sa documentation sur stdout : **Markdown** par défaut,
**HTML autonome** avec `--html` (une seule page, CSS embarquée, aucune ressource externe),
ou dans un fichier avec `-o <sortie>`.

- **Docstrings** : les commentaires `#` consécutifs situés juste au-dessus d'une déclaration
  (`fn`, `type`, `enum`, `const`, `extern "C"`) ; le `#` et un espace sont retirés, les lignes
  du bloc sont conservées telles quelles. Un commentaire séparé par une ligne vide n'est pas
  rattaché.
- **Contenu** : sections `Fonctions`, `Types`, `Enums`, `Constantes`, `Fonctions externes
  (extern "C")` (les sections vides sont omises). Pour chaque fonction : signature (nom qualifié
  `math.square` pour une fonction de module, `pub` conservé, paramètres `mut`, type de retour,
  effets `!io`/`!alloc`/`!mut`/`!ffi`), paramètres (`nom` : `type`), préconditions `requires`
  réécrites en syntaxe Kora, docstring. Pour un `type` : champs (`nom: type`) ; pour un `enum` :
  variantes (`Nom(T1, T2)`) ; pour une constante : type et valeur ; pour un `extern "C"` :
  signature, effets `!ffi` et bibliothèque éventuelle.
- **HTML** : page unique `<!DOCTYPE html>`, `<meta charset="utf-8">`, `<title>`, sommaire
  `<nav>` (ancres `#fonctions`, `#types`, `#enums`, `#constantes`, `#externs`), une carte
  `<article class="item" id="...">` par déclaration (ancre `fn-`, `type-`, `enum-`, `const-`,
  `extern-` + nom, `.` et `_` remplacés par `-`), CSS embarquée, thème clair/sombre
  (`prefers-color-scheme`), mise en page adaptée aux petits écrans. Tout texte est échappé
  (`&amp;`, `&lt;`, `&gt;`, `&quot;`). Aucun JavaScript.
- **Sortie fichier** : `-o <sortie>` écrit la documentation dans ce fichier et affiche
  `Documentation Markdown ecrite : <sortie> (N lignes)` (ou `HTML`).
- **Diagnostics** : erreur de lexer/parseur → sortie 1, aucun fichier écrit ; fichier d'entrée
  illisible → `Erreur lecture ...` sur stderr, sortie 1 ; écriture impossible → `Erreur
  ecriture ...`, sortie 1. Le programme n'est jamais exécuté et n'a pas besoin de `main`.
- **Tests** : `tests/test_kora_doc.py` (stdlib seule, 46 cas) ; CI Windows et Linux.

## 14. Limites actuelles (V0.5)

- Pas de ramasse-miettes ni de libération des chaînes allouées dynamiquement ; les
  `vec`/`table` locaux sont libérés en fin de fonction (RAII), pas les chaînes.
- Pas de `vec` redimensionnables, pas de `map`/`dict`, pas de `str_split`.
- Pas de grands entiers, pas de conversion `f64` ↔ `str`.
- Pas d'opérateurs composés `%= &= |= ^= <<= >>=`.
- Pas de génériques de structures/enums ni de closures, méthodes (`s.upper()`), `async`.
- Génériques de fonctions : premier jet en VM (`fn id[T](x: T) -> T`), refusés en natif.
- Enums, `match`, `Option`/`Result` et `import` existent (section 5 bis) ; le backend natif
  refuse encore `match` et les enums (`backend natif`), ils s'exécutent en VM.
- `i64` enveloppant sans piège ; `i64::MIN / -1` enveloppe comme la VM (voir `SECURITY.md`).
- Backend natif limité pour les tables/structures : seul le motif vectorisé particules est
  compilé, et `for x in vec` est compilé nativement ; le reste (`for p in table` autre,
  champs lus/écrits hors motif) est refusé explicitement à la compilation et s'exécute en VM. Les tables SoA et buffers FFI
  ne sont pas bornés à l'exécution (un `vec` l'est, y compris en paramètre).
- `requires` vérifié à l'exécution (pas de clause `ensures`) ; `region` libère les `vec` du
  bloc à sa sortie (pas une arène ; un saut hors du bloc laisse au pire une fuite).
- Cible Linux : pas de FFI Win32 (`win(...)` refusé), pas de GUI, pas de sous-système PE ;
- FFI C portable (`extern "C"`) : types `i64`, `bool`, `str` et `unit`, 6 paramètres maximum
  (`E0222`), pas de `f64`/structures/tuples/`vec`/slices ; callbacks `fn_addr` réservés au PE
  (ABI Win64) ; `snprintf`/`sprintf` absents d'`ucrtbase.dll` ; sous Linux, un extern rend
  l'ELF dynamique (voir § 5 terdecies).
  le reste du langage et des builtins est identique (voir § 13 bis).
- **Stdlib étendue (lots 1 et 2)** : `path_join`, `path_basename`, `path_dirname`, `path_ext`,
  `random_seed`, `random_int`, `random_f64`, `unix_ms`, `json_escape`, `format_f64`,
  collections `map_*`/`set_*`/`queue_*`, JSON plat `json_valid`/`json_has`/`json_get_str`/
  `json_get_int` et réseau TCP client `net_connect`/`net_send`/`net_recv`/`net_close` ne sont
  disponibles qu'en VM (`kora run`) ; le backend natif les refuse par une erreur explicite
  (PE32+ et ELF). Pas encore fournis : JSON typé imbriqué, serveur TCP, équivalents natifs
  (voir § 11.5, § 11.6 et ROADMAP.md).
- **VM à bytecode** : premier jet couvrant le sous-ensemble noyau de `kora run` (voir
  § 13 quinquies) ; pas de JIT, et repli sur l'interpréteur d'AST hors sous-ensemble.
- **`kora test`** : pas de filtre par nom, pas de `--watch`, pas de sortie JSON ni de
  fichier de configuration `kora.toml` ; les tests s'exécutent uniquement en VM (pas de
  compilation native des tests).
- **`kora doc`** : documente le seul fichier demandé (imports non fusionnés) ; docstrings
  limitées aux commentaires `#` juste au-dessus des déclarations (pas de balises, de liens
  croisés ni de doc des builtins) ; pas de `kora doc --serve` ni de site multi-pages.
- La feuille de route (modules, Unicode `*W`, SIMD `f64`, `match`…) est dans
  [ROADMAP.md](../ROADMAP.md).
- Sortie standard uniquement (pas de `stderr` dédié), entrée texte par `input()`.
- Win32 : jeu de fonctions limité à la liste de `docs/07` (extensible en une ligne dans
  `x64_pe.rs`), versions ANSI uniquement.
- La VM n'exécute pas le FFI Win32 ni l'accès mémoire brut. En revanche elle accepte les
  arguments CLI : `kora run prog.kora a b` → `arg_count()` = 3, `arg_str(0)` = `prog.kora`,
  `arg_str(1)` = `a`, `arg_int(2)` = 0 si non numérique.
- La VM ne connaît pas `env_get`, `input`, `read_file`, `write_file`, `file_exists`,
  `delete_file`, `mem_*`, `now_ms`, `sleep_ms` : `kora run` renvoie une erreur explicite
  (`Fonction inconnue` / `n'est pas disponible dans la VM`) ; ces programmes s'exécutent en
  natif (PE32+ ou ELF). `tests/test_linux.py` les compare à des sorties attendues fixes.
- `kora run` est nettement plus lente que le natif sur les boucles lourdes (ex. `fib.kora`,
  `sum_loop.kora`, `particles.kora` dépassent 10 s en VM et sont `SKIP` dans
  `tests/test_differential.py`).
