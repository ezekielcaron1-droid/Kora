# Changelog

Toutes les évolutions notables de Kora. Format inspiré de [Keep a Changelog](https://keepachangelog.com/fr/1.1.0/).

## [Non publié]

_(Rien pour l'instant.)_

## [0.5.0] — 2026-12-20

Priorité **langage, outillage et VM à bytecode** : fonctionnalités de langage (enums/`match`/`Option`/`Result`,
génériques, structures, tuples, slices, modules `mod`/`pub`, closures, `defer`, `const`,
destructuration, interpolation), **FFI C portable** (`extern "C"`), serveur **LSP**,
**symboles de debug** (`-g`), **stdlib étendue** (deux lots), une première **VM à bytecode** et un
exécuteur de tests intégré **`kora test`** et un générateur de documentation
**`kora doc`**.
Le reste de la liste (JIT, équivalents natifs, JSON imbriqué, équivalents natifs de la
stdlib, SIMD, packaging…) est reporté et détaillé dans ROADMAP.md.

### Modules, enums, `match`, `Option` / `Result` (VM pour les enums/match)
- **Modules / imports** : `import "chemin.kora"` (alias `use`), chemins relatifs au fichier
  importateur, imports imbriqués, déduplication par chemin canonique, cycles ignorés,
  déclarations fusionnées, doublons de fonction/type refusés. Fonctionne en VM, PE et ELF.
- **Enums** : `enum Nom` avec variantes `Variante` ou `Variante(T1, T2)` ; construction
  `Nom.Variante(args)`.
- **`match`** (instruction) : bras indentés `Nom.Variante(x, y)`, `Variante`, `_` ; premier bras
  correspondant exécuté ; `break`/`continue`/`return` propagés.
- **`Option` / `Result`** prédéfinis : `Option.Some(v)`, `Option.None`, `Result.Ok(v)`,
  `Result.Err(e)`.
- **Vérificateur** : nouveaux codes `E0212` (enum/variante inconnu), `E0213` (arité de
  constructeur), `E0214` (liaisons de motif), `E0215` (motif incompatible avec le type testé),
  ajoutés à `kora explain`.
- **Backend natif** : refuse explicitement `match` et les enums (`backend natif`, VM seulement
  pour l'instant). Nouveau cas différentiel `native_rejects_enum_match`.

### Génériques de fonctions (premier jet, VM)
- Syntaxe `fn nom[T, U](x: T) -> T` ; paramètres de type utilisables comme types.
- Inférence aux appels : `T` est résolu depuis les types réels des arguments ; le type de
  retour est substitué (`id(42)` -> `i64`, `id("x")` -> `str`, `id(1.5)` -> `f64`).
- `E0307` si un argument contredit l'inférence (`first(7, "x")`).
- `kora fmt` restitue `[T, U]`. Backend natif : refus explicite (`backend natif`), VM
  uniquement pour l'instant. Cas différentiel `native_rejects_generic`.
- Limites : pas de génériques de `type`/`enum`, pas de types composés (`vec[T]`), pas de
  contraintes ; les opérateurs ne sont pas polymorphes au-delà de ce que la VM accepte.

### Structures complètes (VM ; rejet natif explicite)
- Littéraux de structure `Point { y: 4, x: 3 }` (champs dans n'importe quel ordre, multi-lignes
  avec `{ ... }`), valeurs `Value::Struct` partagées par référence (`Rc<RefCell>`), affichage
  `Point { x: 10, y: 9 }`.
- Accès et mutation de champs : `p.x`, `p.x = v`, `p.x += v`, chaînes `l.a.x = 7`,
  `l.b.y += 10`, structures imbriquées, passage de structure en paramètre.
- Vérificateur : nouveaux codes `E0216` (type inconnu dans un littéral), `E0217` (champ
  manquant ou fourni deux fois), `E0210` réutilisé pour les champs inexistants en lecture,
  écriture et littéral, `E0303` pour un champ de type incompatible ; ajoutés à `kora explain`.
- `kora fmt` restitue `Nom { champ: valeur }` et `a.b.c = v`.
- Backend natif : refus explicite (`backend natif`) pour les littéraux et accès/mutation de
  champs de structures ; cas différentiel `native_rejects_struct_lit`.

### Tuples (VM ; rejet natif explicite)
- Littéraux `(a, b, ...)` et tuple à un élément `(a,)` ; type tuple `(T0, T1, ...)` dans les
  annotations, paramètres et retours de fonction (`fn divmod(...) -> (i64, i64)`).
- Accès `t.0`, `t.1`, ... et chaînage `nested.0.1` ; mutation `p.0 = 5`, `p.1 += 3` sur une
  variable `mut` ; tuples partagés par référence en VM (`Value::Tuple(Rc<RefCell<Vec>>)`) ;
  affichage `(5, 5)`.
- Lexer : après un `.`, le point suivant ne fait plus partie d'un flottant (`t.0.1` donne
  `Dot Int Dot Int`), les flottants `1.5` / `2.0e2` restent inchangés.
- Vérificateur : `E0218` accès `.N` invalide sur un tuple, `E0303`/`E0306` pour un type
  d'élément ou de retour incompatible ; `E0218` ajouté à `kora explain`.
- `kora fmt` restitue `(a, b)`, `(a,)` et les types tuples.
- Backend natif : refus explicite (`backend natif`) ; cas différentiel `native_rejects_tuple`.

### Slices / vues (VM ; rejet natif explicite)
- `v[a..b]` sur `vec[i64]` / `vec[f64]` : **vue** partagée sans copie
  (`Value::SliceInt` / `Value::SliceFloat { vec, start, len }`), bornes `a` inclus / `b`
  exclu, slice vide `a..a`, slice de slice.
- Type `slice[i64]` / `slice[f64]` en annotation, paramètre (`mut s: slice[i64]`) et retour.
- `.len`, `s[i]` en lecture et en écriture (écriture via une variable/paramètre `mut`,
  visible dans le `vec` d'origine et réciproquement), `for x in s`, affichage
  `slice[f64](len=3)`.
- Bornes vérifiées à l'exécution : `Kora panic: index hors bornes` (rc 101).
- Vérificateur : `E0219` slice sur un type non `vec`/`slice`, `E0305` borne non entière,
  `E0303` élément incompatible, `E0201` écriture via slice non `mut` ; `E0219` ajouté à
  `kora explain`.
- `kora fmt` restitue `v[a..b]` et `slice[T]`.
- Backend natif : refus explicite (`backend natif`) ; cas différentiel `native_rejects_slice`.

### Modules `mod` / `pub`
- Blocs `mod nom` indentés (imbricables) : `pub fn`, `fn`, `pub type`, `type`, `mod` ; noms
  qualifiés `math.square`, `math.Vec2`, `outer.inner.two`.
- Visibilité : sans `pub`, un élément n'est utilisable que depuis son module ; nouveau code
  `E0220` (fonction ou type privé hors de son module), ajouté à `kora explain`.
- Appels qualifiés `nom.fonction(args)` (chemins imbriqués), littéraux `nom.Type { ... }`,
  types qualifiés `nom.Type` en annotation/paramètre/retour.
- `kora fmt` reconstruit les blocs `mod` (imbrication et `pub` conservés) ; la sortie
  reformatée reste exécutable.
- Backend natif : les fonctions de module simples sont compilées (même sortie que la VM,
  cas différentiel `modules_pub`) ; les types de module restent VM uniquement (rejet
  explicite, cas `native_rejects_mod_struct`).
- Limites : pas de résolution relative entre éléments d'un même module (`math.secret()`),
  `enum` dans un `mod` refusé explicitement, imports entre fichiers toujours à plat.

### Closures (VM ; rejet natif explicite)
- Syntaxe `|x, y| expr` (corps = une expression), `|| expr` sans paramètre, valeurs de
  première classe : `let f = |x| x * 2`, passage en argument, appel `f(1)`, retour.
- Capture de l'environnement **par valeur** à la création (`Value::Closure { params, body,
  captured }`), affichage `<closure>`.
- Type `fn(T1, T2) -> R` dans les annotations, paramètres et retours.
- Vérificateur : `E0302` si l'on appelle une variable qui n'est pas une fonction ; `E0202`
  pour une variable inconnue dans le corps ; les types d'arguments des closures ne sont pas
  contrôlés statiquement.
- Erreur d'exécution (panic rc 101) si le nombre d'arguments diffère.
- `kora fmt` restitue `|x| expr` et `fn(i64) -> i64`.
- Backend natif : refus explicite (`backend natif`) ; cas différentiel
  `native_rejects_closure`.

### `defer` (VM ; rejet natif explicite)
- `defer instruction` ou `defer` + bloc indenté : enregistré quand il est rencontré, exécuté
  à la sortie du bloc (fonction, `if`, `while`, `for`, `match`, `region`) en ordre inverse
  (LIFO), y compris sur `return`/`break`/`continue` et sur erreur d'exécution (panic) ; un
  `defer` placé après un `return` ne s'exécute pas.
- Corps vérifié par le sémantique (variable inconnue `E0202`) ; un `print` dans un `defer`
  compte comme effet `!io` (`E0312` sinon).
- `kora fmt` conserve `defer instruction` sur une ligne et reformate les blocs ; sortie
  ré-exécutable.
- Backend natif : refus explicite (`backend natif`) ; cas différentiel `native_rejects_defer`.

### Constantes `const`
- `const NOM = expr` / `const NOM: Type = expr` au premier niveau : évaluées une fois, dans
  l'ordre de déclaration, avant `main`, visibles dans toutes les fonctions (peuvent en
  utiliser d'autres déclarées avant et appeler une fonction pure) ; masquage par un paramètre
  ou une variable locale ; doublon `E0101` ; appel `!io` interdit `E0312` ; type annoté
  vérifié `E0303`.
- `const` local dans une fonction : liaison immuable (`E0201` en cas de réassignation).
- `kora fmt` : constantes en tête de programme, `const` locales conservées ; correction du
  formatage des flottants à partie entière (`area(2.0)` n'est plus réécrit `area(2)`).
- Backend natif : constantes de premier niveau entières (littéral ou expression pliable sur
  32 bits) remplacées par leur valeur, y compris dans les fonctions inlinées ; toute autre
  constante refusée explicitement (`backend natif`). Cas différentiels `const_int` et
  `native_rejects_const_float`.

### Destructuration de tuples (VM ; rejet natif explicite)
- `let (a, b) = valeur` (littéral, appel de fonction, variable ou paramètre de type tuple),
  `mut` par variable (`let (a, mut b) = (1, 2)`), immuabilité par défaut (`E0201`).
- Nouveau code `E0221` (valeur non tuple ou nombre de variables différent de la taille du
  tuple), ajouté à `kora explain`.
- `kora fmt` restitue `let (a, mut b) = ...`.
- Backend natif : refus explicite (`backend natif`) ; cas différentiel
  `native_rejects_destructure`. Limites : pas de motif imbriqué ni d'affectation `(a, b) =`.

### Interpolation de chaînes (VM ; rejet natif explicite)
- `"bonjour {nom} x{2 + 3}"` : toute expression (variable, calcul, appel, `t.0`, `p.x`,
  `v[i]`, `as`, méthode de chaîne...) est affichée comme avec `print` ; accolades littérales
  `{{` et `}}` ; une chaîne sans accolades reste inchangée.
- Erreurs de syntaxe dédiées (`{` non fermée, `}` isolée, `{}` vide, expression interne
  invalide) ; les diagnostics à l'intérieur d'une interpolation pointent sur la bonne colonne.
- Pureté : une interpolation n'exige `!io` que si une expression interne le fait (`E0312`).
- `kora fmt` restitue l'interpolation à l'identique (accolades littérales doublées) ; sortie
  ré-exécutable.
- Backend natif : refus explicite (`backend natif`) ; cas différentiel `native_rejects_interp`.

### FFI C portable (`extern "C"`) — PE32+ et ELF dynamique
- Bloc(s) de premier niveau `extern "C" ["dll"]` avec une déclaration `fn nom(p: Type, ...) [-> Type]`
  par ligne ; DLL optionnelle (`ucrtbase.dll` par défaut sous Windows, `libc.so.6`/`libm.so.6`
  sous Linux). Types acceptés : `i64`, `bool`, `str` (pointeur NUL-terminé), `unit` ; 6 paramètres
  maximum. Nouveau code d'erreur **`E0222`** (type ou nombre de paramètres non supporté,
  `kora explain E0222`) ; nom en conflit avec un builtin/extern (`E0101`) ou une fonction Kora
  (`E0102`) ; effet `!ffi` exigé (`E0315`), arité (`E0301`) et types (`E0307`) vérifiés.
- **PE32+** : chaque DLL externe devient un descripteur d'import réel (le binaire importe la
  vraie bibliothèque) ; ABI Win64 réutilisée (`rcx`/`rdx`/`r8`/`r9` + pile) ; retour `bool`
  normalisé (`0`/`1`), retour `unit` ignoré. Callbacks C via `fn_addr` (ABI Win64) validés avec
  `qsort` (4 arguments), `qsort_s` (5 arguments, callback `(ctx, a, b)`) et `bsearch_s` (6 arguments).
- **ELF (`--target linux`)** : mode **dynamique** dès qu'un extern est déclaré (`PT_PHDR`,
  `PT_INTERP` `/lib64/ld-linux-x86-64.so.2`, `PT_DYNAMIC`, `DT_NEEDED` `libc.so.6`/`libm.so.6`,
  `.dynsym` `SHN_UNDEF`, `DT_HASH` SysV réel, GOT + `R_X86_64_GLOB_DAT`, trampolines qui traduisent
  l'ABI Win64 interne vers l'ABI SysV, slot d'import 0 → `exit` de libc pour vider stdio) ; sans
  extern, l'ELF reste statique zéro libc (un seul `PT_LOAD`, ni `PT_INTERP` ni `PT_DYNAMIC`).
- **VM** : erreur d'exécution explicite `` `nom` (extern "C") n'est pas disponible dans la VM :
  compilez en natif avec `kora build` `` ; `kora check`, `kora fmt` (regroupement par bibliothèque,
  idempotent) et `kora explain E0222` fonctionnent.
- **Tests** : différentiel +5 cas (`extern_c_basic`, `extern_c_malloc`, `extern_c_qsort`,
  `extern_c_qsort_s`, `extern_c_bsearch_s`) → **48 PASS / 0 FAIL / 2 SKIP** ; `tests/test_linux.py`
  gagne `EXTERN_C_CASES` (exécutions réelles : `strlen`/`strcmp`/`atoi`/`toupper`, `malloc`/`free`,
  `snprintf` à 6 arguments, valables grâce à glibc) et `section_extern_c` (structure de l'ELF
  dynamique, `kora check` E0222, message de la VM, `kora explain`).
- **Limites documentées** : pas de `f64`, structures, tuples, `vec` ni slices dans les signatures ;
  callbacks `fn_addr` réservés au PE ; `snprintf`/`sprintf` absents d'`ucrtbase.dll` (présents dans
  glibc) ; ordre `print` Kora / `puts` C non garanti.

### Serveur LSP (`kora lsp`)
- Nouveau serveur **Language Server Protocol** natif (`kora/src/lsp.rs`, sans dépendance) :
  JSON-RPC 2.0 sur stdin/stdout (trames `Content-Length`) ; `initialize` (capacités
  `textDocumentSync` complet, `hoverProvider`, `completionProvider`,
  `documentFormattingProvider`) / `initialized` / `shutdown` / `exit` (code 0, ou 1 si `exit`
  sans `shutdown` ; fermeture de stdin = arrêt propre).
- Documents : `textDocument/didOpen`, `didChange` (synchro complète), `didSave`, `didClose` ;
  le tampon de l'éditeur fait foi ; les `import` existants sur disque sont chargés.
- `textDocument/publishDiagnostics` : erreurs du lexer (`E0001`), du parseur (`E0002`) et du
  vérificateur (`E0101`, `E0102`, `E02xx`, `E03xx`, dont `E0222` pour `extern "C"`), avec plage
  UTF-16 0-based, sévérité, code, `source: "kora"`, message et indice (`aide:`).
- `textDocument/hover` (mot-clé, builtin avec signature, déclaration `fn`/`type` du document),
  `textDocument/completion` (mots-clés, builtins, fonctions du document),
  `textDocument/formatting` (`kora fmt` en `TextEdit` unique, `[]` si déjà formaté).
- Méthode inconnue → `-32601`, JSON invalide → `-32700`, notifications inconnues ignorées.
- Tests : nouveau `tests/test_lsp.py` (stdlib seule, 22 cas : cycle de vie, diagnostics E0001 /
  E0002 / E0302 / E0303 / E0312 / E0222, survol, complétion, formatage, erreurs, arrêt) ;
  branché dans la CI Windows (job `build-test`).

### Symboles de debug (`kora build -g` / `--debug`)
- Nouvelle option `-g` / `--debug` (avant ou après le fichier, `--target`/`-o` acceptés avant) :
  ajoute les symboles de debug sans changer le comportement du binaire ; sans l'option, la sortie
  reste **octet pour octet identique** (aucune table, aucun en-tête de section).
- **PE32+** : table de symboles **COFF** en fin de fichier (`PointerToSymbolTable` /
  `NumberOfSymbols` de l'en-tête COFF, entrées de 18 octets : `Value` = offset dans `.text`,
  `SectionNumber` = 1, `Type` = 0x20, `StorageClass` = 2 ; noms ≤ 8 caractères en ligne, sinon
  table de chaînes `u32` taille + chaînes NUL). Le PE `-g` s'exécute à l'identique.
- **ELF64** : sections DWARF v4 `.debug_abbrev` / `.debug_info` / `.debug_line` +
  `.symtab` / `.strtab` / `.shstrtab` et table d'en-têtes de sections (`e_shnum = 10`,
  `e_shstrndx = 9`), ajoutées hors `PT_LOAD` (`p_filesz` inchangé) pour l'ELF statique comme pour
  l'ELF dynamique (`extern "C"`) ; lignes des statements dans `.debug_line`, fonctions
  (`STT_FUNC`, `STB_GLOBAL`, adresse + taille) dans `.symtab`.
- Instrumentation du codegen : `Stmt::span()` (`ast.rs`), enregistrement `(offset, ligne)` par
  statement hors inlining, plages des fonctions autour de `compile_fn` ;
  `compile_to_pe_debug` / `compile_to_elf_debug` (`compile_native_opts`).
- Tests : nouveau `tests/test_debug.py` (stdlib seule : parseur COFF, en-têtes ELF, parseurs
  `.debug_abbrev` / `.debug_info` / `.debug_line` (machine à états DWARF v4) / `.symtab`,
  cohérence lignes ↔ fonctions, ELF dynamique, préfixe d'image inchangé, exécution du PE `-g` ;
  `readelf` et exécution de l'ELF `-g` en CI Linux) ; branché dans les CI Windows et Linux.

### Stdlib étendue — lot 1 (builtins VM uniquement, rejet natif explicite)
- **Chemins** (purs, séparateur `/`) : `path_join(a, b)`, `path_basename(p)`,
  `path_dirname(p)`, `path_ext(p)`.
- **Hasard** : `random_seed(seed)` (pur ; état = `seed ^ 0x9E3779B97F4A7C15`, jamais nul),
  `random_int(lo, hi)` (`!io`, dans `[lo, hi[`, `hi <= lo` → `lo`, tirage sans biais
  `((r × plage) >> 64) + lo`), `random_f64()` (`!io`, dans `[0, 1[`) — générateur xorshift64\*
  (multiplicateur `0x2545F4914F6CDD1D`), graine initiale fixe `0x9E3779B97F4A7C15`
  (= `random_seed(0)`), donc déterministe au lancement.
- **Temps** : `unix_ms()` (`!io`, millisecondes depuis l'époque Unix).
- **JSON / formatage** (purs) : `json_escape(s)` (échappe `"`, `\`, `\n`, `\r`, `\t` et
  `< 0x20` en `\uXXXX`, sans guillemets englobants), `format_f64(x, decimals)` (`decimals`
  borné à `0..=17`).
- Vérificateur (`sema.rs`) : signatures des 10 builtins (effets `!io` pour `random_int`,
  `random_f64`, `unix_ms`, listés dans `expr_has_io` pour les `const`) ; erreurs
  `E0301`/`E0307`/`E0312`.
- VM (`vm.rs`) : état `rng` (xorshift64\*), `next_random`, bras dans `call_fn`.
- Backend natif (`x64_pe.rs`) : refus explicite des 10 builtins (`\`nom\` : non supporte par le
  backend natif (utilisez \`kora run\`)`), PE32+ comme ELF.
- Tests : nouveau `tests/test_stdlib.py` (stdlib seule : sorties de `kora run`, séquence
  xorshift64\* recalculée en Python, bornes, reproductibilité, typage, effets, refus natif
  PE et ELF) ; branché dans la CI Windows.

### Stdlib étendue — lot 2 (collections, JSON plat, réseau TCP ; VM uniquement, rejet natif)
- **Collections** (`vm.rs` : variantes `Value::Map`/`Set`/`Queue`, `Rc<RefCell<…>>`) :
  `map_new`/`map_set`/`map_get`/`map_has`/`map_delete`/`map_len`/`map_key_at`
  (`BTreeMap`, ordre trié déterministe, `map_get` absent → `0`), `set_new`/`set_add`/
  `set_has`/`set_remove`/`set_len`/`set_at` (`BTreeSet`), `queue_new`/`queue_push`/
  `queue_pop`/`queue_peek`/`queue_len` (`VecDeque` ; `queue_pop`/`queue_peek` vide → `unit`).
  Partagées par référence entre fonctions (Rc) ; `print` affiche `map(len=N)` /
  `set(len=N)` / `queue(len=N)`.
- **JSON plat** (parseur JSON récursif en Rust dans `vm.rs`, validation complète, chaînes
  `\uXXXX` + paires de substitution) : `json_valid(s)`, `json_has(s, key)`,
  `json_get_str(s, key, raw)` (chaîne décodée ou texte brut ; scalaire/objet/tableau → texte
  brut ; absent → `""`), `json_get_int(s, key)` (tronqué, chaîne numérique acceptée,
  absent → `0`). Seul le premier niveau d'un objet est lu.
- **Réseau TCP client** (`std::net::TcpStream`, poignées `i64` dans `Vm`, `!io`) :
  `net_connect(host, port)` (poignée `> 0` ou `0` en échec, délais 5 s),
  `net_send(h, data)` (octets envoyés ou `-1`), `net_recv(h, max)` (`max` borné à
  `1..=1048576`, `""` à l'EOF/erreur), `net_close(h)`.
- `sema.rs` : 26 signatures (paramètres de collection en `Unknown`, `!io` pour `net_*`,
  listés dans `expr_has_io`) ; `x64_pe.rs` : refus natif explicite des 26 noms (PE32+ et ELF).
- Tests : `tests/test_stdlib.py` étendu à **97 cas** (collections, clés triées, partage par
  référence, JSON valide/invalide/membres/Unicode aller-retour `json_escape`, réseau TCP
  avec serveur loopback local : ping/pong, lecture jusqu'à EOF, poignées invalides, typage
  `E0301`/`E0307`, effets `E0312` pour `net_*`, refus natif des 36 builtins).

### VM à bytecode (premier jet : sous-ensemble noyau, repli à parité sur l'AST)
- Nouveau `kora/src/bytecode.rs` : `try_run(&Program) -> Option<Result<(), String>>` compile
  **tout le programme** en instructions pour un sous-ensemble noyau, sinon renvoie `None` et
  `kora run` exécute l'interpréteur d'AST (`vm::Vm`) comme avant. Pas de JIT.
- Sous-ensemble compilé : fonctions utilisateur (récursives, mutuelles), `let`/`const` locales,
  `=`/`+=`/`-=`/`*=`/`/=`, `if`/`else`, `while`, `for i in a..b`, `break`/`continue`/`return`,
  littéraux, arithmétique/comparaisons/logique (`and`/`or` à court-circuit), `str` (`+`, `*`,
  comparaisons, `+=`), casts `as i64`/`as f64`/`as f32`/`as bool`, appels de fonctions,
  builtins purs (maths, chaînes, `min`/`max`/`len`) et `print`.
- Machine à pile en Rust (pile d'opérandes + frames explicites : les appels Kora ne consomment
  pas de pile Rust), variables en slots par fonction (portée plate, `let` réutilise le slot),
  `for i in a..b` avec compteur caché (la variable de boucle reste modifiable par le corps).
- Sémantique partagée avec la VM d'AST : `vm::eval_binary`, `vm::coerce_to`, helpers chaînes
  et `vm::panic_err` rendus `pub` (mêmes résultats, mêmes coercitions `i64 -> f64`, mêmes
  panics `division par zero`, `index hors bornes`, `debordement de pile`, rc 101).
- Repli sur l'AST (programme entier) : `const` globales, enums/`match`, structures, tuples,
  slices, `vec`/`table`, `for x in …`, closures, `defer`, `region`, destructuration,
  interpolation, génériques, `requires`, `extern "C"`, builtins hors liste, accès de
  champ/index, et les fast-paths de la VM d'AST (`fib` récursif pur, Collatz, somme
  `for i in a..b { s += i }` O(1)) via `vm::program_has_fast_path`.
- Diagnostic : `KORA_VM_TRACE=1` trace sur stderr le moteur choisi
  (`[kora] vm: bytecode (N fonction(s), M instruction(s))` / `[kora] vm: ast (repli)`) ;
  `KORA_NO_BYTECODE=1` force l'AST.
- Tests : nouveau `tests/test_bytecode.py` (stdlib seule, **111 cas** : moteur choisi, sorties,
  parité stricte bytecode / AST, panics rc 101, replis, arguments CLI, somme O(1) toujours
  instantanée) ; branché dans les CI Windows et Linux.

### Exécuteur de tests intégré (`kora test`)
- `kora test <fichier.kora>` exécute chaque fonction `test_*` **sans paramètre** (dans l'ordre de
  déclaration) dans une **VM isolée** (fraîche pour chaque test, `main` n'est pas appelé). Un
  test réussit s'il se termine normalement ; `requires` faux, division par zéro, index hors
  bornes, débordement de pile… le font échouer (`FAIL test_x  (Kora panic: ...)`), et les tests
  suivants s'exécutent quand même. Un `test_*` avec paramètres est signalé `FAIL`.
- Sortie : une ligne `PASS test_x` ou `FAIL test_x  (raison)` par test, puis une ligne vide et
  `Kora test <fichier>: N PASS, M FAIL`. La sortie `print` d'un test est **capturée** : masquée
  s'il passe, réaffichée sous le `FAIL` (indentée de 4 espaces) sinon.
- Code de retour : `0` si tous les tests passent, `1` sinon ; aucun `test_*` → message
  `Kora test <fichier>: aucun test (fonctions `test_*` sans parametre)` sur stderr et code 1 ;
  erreur de vérification (sema) → diagnostics sur stderr, aucun test exécuté.
- Un fichier de tests n'a pas besoin de `main` (pas d'avertissement W0001) ; les constantes de
  premier niveau sont visibles dans les `requires` ; les fonctions importées sont disponibles.
- `tests/test_kora_test.py` (stdlib seule, 34 cas) ; CI Windows et Linux.

### Documentation générée (`kora doc`)
- `kora doc <fichier.kora>` lit l'AST (sans exécuter le programme, sans vérification sémantique
  ni fusion des imports) et imprime la documentation sur stdout : **Markdown** par défaut,
  **HTML autonome** avec `--html` (page unique, CSS embarquée, thème clair/sombre, sommaire
  `<nav>`, ancres `fn-…`/`type-…`/`enum-…`/`const-…`/`extern-…`, tout texte échappé, aucun
  JavaScript), ou dans un fichier avec `-o <sortie>` (message `Documentation Markdown ecrite :
  …` / `HTML`).
- **Docstrings** : commentaires `#` consécutifs juste au-dessus de la déclaration (`fn`, `type`,
  `enum`, `const`, `extern "C"`), `#` et un espace retirés ; un commentaire séparé par une ligne
  vide n'est pas rattaché.
- **Contenu** : sections `Fonctions`, `Types`, `Enums`, `Constantes`, `Fonctions externes
  (extern "C")` (sections vides omises) ; signature complète (nom qualifié `math.square`, `pub`,
  `mut`, type de retour, effets `!io`/`!alloc`/`!mut`/`!ffi`), paramètres, préconditions
  `requires` réécrites (`fmt::fmt_expr`, rendu `pub`), membres de `type`, variantes d'`enum`,
  type et valeur de constante, bibliothèque d'un `extern "C"`.
- `fmt::fmt_expr` rendu public (réutilisé par `kora doc`) ; `load_imports` n'est pas appelé en
  mode `doc` ; erreur de syntaxe ou fichier illisible → code 1 sans rien écrire ; pas besoin de
  `main`.
- `tests/test_kora_doc.py` (stdlib seule, 46 cas) ; CI Windows et Linux.

### Reporté (ROADMAP.md, prochaines versions)
- JIT et extension de la VM à bytecode au reste du langage (collections, closures, `match`,
  constantes globales…) ; équivalents natifs des fonctionnalités VM-only (enums/`match`,
  génériques, structures, tuples, slices, closures, `defer`, destructuration, interpolation,
  stdlib étendue).
- JSON typé imbriqué, serveur TCP ; accès de champs hors motif en natif.
- Taille ELF, vectorisation SIMD, allocation de registres, packaging Linux/scoop/winget,
  auto-hébergement, macOS/ARM64.

## [0.4.0] — 2026-12-20

Priorité **VM (`kora run`)** et **expérience développeur** ; le reste de la liste v0.4.0
(fonctionnalités de langage, FFI C portable, LSP, DWARF, stdlib…) est reporté et détaillé
dans ROADMAP.md.

### VM plus rapide (fast-paths alignés sur le backend natif)
- **Récursion pure de forme `fib`** (`if n <= k { return n }; return f(n - d1) + f(n - d2)`) :
  la VM évalue la récurrence de façon itérative (anneau de `max(d1, d2)` valeurs, arithmétique
  enveloppante) au lieu d'empiler les appels. `kora run examples/fib.kora` : **de ~43 s à
  ~0,12 s** (`39088169`).
- **Boucle de Collatz branchless** (`collatz_len`) : évaluation directe en Rust, même résultat
  que le natif qui utilise la passe `bsf`. `kora run examples/collatz.kora` : **~0,09 s**
  (`22938602`).
- **Sommes `for i in a..b { s += i }`** : formule arithmétique O(1) au lieu de la boucle
  interprétée (même résultat modulo 2^64). `kora run examples/sum_loop.kora` : **~0,008 s**
  (`1249999975000000`).
- **Écart VM ↔ natif réduit** : `for x in vec` est désormais compilé nativement (PE32+ et
  ELF64) pour `vec[i64]`, `vec[f64]` et les `vec` rétrécis u8, avec `break`/`continue` et
  `vec` passé en paramètre (longueur lue dans l'en-tête `[ptr - 8]`). Nouveaux cas
  différentiels `vec_forin_int`, `vec_forin_control`, `vec_forin_u8_float`.
- Le test différentiel exécute désormais `fib`, `collatz` et `sum_loop` aussi en VM :
  **28 PASS / 0 FAIL / 2 SKIP** (au lieu de 25 / 0 / 5).

### Diagnostics (DX)
- **Extrait de code source souligné** : chaque erreur du lexer, du parseur et du vérificateur
  affiche la ligne fautive et un `^^^` sous le span (numéro de ligne dans la marge).
- **Mode `kora explain <E0xxx>` / `kora --explain <E0xxx>`** : explication en français de
  chaque code (`E0000`, `E0001`, `E0002`, `E0201`, `E0202`, `E0301`-`E0308`, `E0312`-`E0315`)
  avec la correction attendue. Code inconnu → message listant les codes valides, sortie 1.
- `kora` sans argument ou `--help` : ligne `explain` ajoutée à l'usage.

### Reporté (ROADMAP.md, prochaines versions)
- Génériques, enums + `match`, `Option`/`Result`, modules/imports, closures, slices.
- FFI C portable (`extern "C"` / `ccall`) sur Linux et Windows.
- Réduction de l'écart VM ↔ natif pour les accès de champs hors motif (`for x in vec` est fait).
- LSP, symboles de debug (DWARF/PDB), hash map/set/random/formatage de chaînes.
- Taille ELF, vectorisation SIMD, packaging Linux/scoop/winget, auto-hébergement, macOS/ARM64.

## [0.3.0] — 2026-12-20

Version de durcissement (liste de corrections v0.2.0), traitée point par point.

### Parité VM / natif
- **Profondeur d'appel plafonnée en natif** : compteur 64 bits dans le `.bss`
  (`BSS_CALL_DEPTH_OFF`), incrémenté au prologue et décrémenté à l'épilogue (y compris le
  fast-path de récursion pure). Au-delà de 10 000 appels actifs, le natif panique comme la
  VM : `Kora panic: debordement de pile (recursion trop profonde)`, code de sortie **101**
  (auparavant : segfault rc 139). README, SECURITY.md, ROADMAP.md et docs/08 alignés.
- **Littéral `i64::MIN`** : `-9223372036854775808` est accepté (le signe unaire est replié
  dans le littéral quand la magnitude vaut `9223372036854775808`) ; `1 - 9223372036854775808`
  reste rejeté (`Entier invalide`).
- **`fn_addr(main)`** : erreur ciblée `E0307` avec suggestion `fn_addr("main")` au lieu de
  `Variable inconnue`.

### Backend PE32+ (Windows)
- **`.rdata` en lecture seule** (`INIT_DATA | READ`, 0x4000_0040) au lieu de READ|WRITE.
- **`DllCharacteristics = NX_COMPAT`** (0x0100) ; `DYNAMICBASE` reste absent par choix
  assumé (ImageBase fixe, aucune relocation).
- **Console UTF-8** : `SetConsoleOutputCP(65001)` appelé au point d'entrée (17e import
  kernel32 ; shim no-op côté ELF) pour éviter le mojibake des chaînes non-ASCII.
- **Release** : publication de `kora.exe.sha256` en plus de l'archive et de son `.sha256`.

### Documentation et CI
- `docs/07-WIN32-FFI.md` : les exemples `wnd_proc` déclarent `!io !ffi` et un encadré
  rappelle que `win`/`mem_*`/`fn_addr`/`ptr_str` exigent `!ffi` (`E0315`).
- `README.md` : le tableau Grand Slam marque d'un astérisque `fib(38)`, `sum_50M` et
  `collatz_200k` (passes dédiées, renvoi vers BENCHMARKS.md).
- `ci.yml` : vérifié, `branches: [main]` (aucune modification nécessaire).
- Reste reporté (documenté dans ROADMAP.md) : horloge `QueryPerformanceCounter`, découpage
  ELF en segments RX/RW, tests unitaires Rust, harnais multi-plateforme, passes dédiées
  signalées par `kora cost`, fonctionnalités de langage (génériques, enums, match, modules,
  closures), LSP, DWARF, JIT/VM rapide, FFI C portable.

## [0.2.0] — 2026-12-20

Version de consolidation : nombreux correctifs de sécurité et de parité VM / natif, vérificateur
de types réellement appliqué, backend natif honnête (rejets explicites), et nouvelle cible
**Linux ELF64 zéro libc** (`kora build --target linux`).

### Sécurité et parité VM / natif
- **`i64::MIN / -1`** : le natif n'émet plus `idiv` sur ce cas (exception `0xC0000095`) ; il
  enveloppe comme la VM (`i64::MIN / -1` = `i64::MIN`, `i64::MIN % -1` = `0`), pour `/`, `%`,
  `/=` et `%=` (helper `emit_div_mod_checked`).
- **`vec` en paramètre** : en-tête de longueur de 8 octets avant les données ; bornes
  vérifiées à travers un paramètre en natif ; `.len` et `len(v)` sur un `vec` natif corrigés.
- **`requires`** vérifié à l'exécution (VM + natif, panic `precondition non respectee
  (requires)`, rc 101) ; fast paths et inlining désactivés pour ces fonctions ; condition non
  `bool` → `E0308`.
- **`region`** libère effectivement les `vec` alloués dans le bloc (sans double libération).
- **Effet `!ffi`** dédié (`E0315`) pour `win`, `mem_*`, `fn_addr`, `ptr_str` ; `!io` ne suffit
  plus pour appeler la FFI.
- **Backend natif — échecs explicites** : `for p in table` avec un corps autre que le motif
  vectorisé particules, `for x in vec`, assignation de champ hors motif, accès de champ non
  résolu → erreur de compilation claire (avant : no-op silencieux ou valeur 0). La VM reste
  fonctionnelle pour ces programmes.
- **Arguments CLI en VM** : `arg_count`, `arg_str`, `arg_int` (parité avec le natif).
- **VM** : parité stricte avec le natif sur les erreurs d'exécution — index hors bornes
  (lecture et écriture `vec`, y compris via un paramètre), division/modulo par zéro,
  allocation invalide (`n <= 0` ou `> 268 435 456`), `requires` faux → mêmes messages
  `Kora panic: ...` et code de sortie **101**.
- **Pile de la VM** : exécution sur un thread à pile de 64 Mo et profondeur d'appel limitée
  à 10 000 → `Kora panic: debordement de pile (recursion trop profonde)` au lieu d'un crash.
- **Backend natif** : garde `n <= 1 → 0` dans la passe Collatz (`bsf` sur 0 indéfini) ;
  conversions implicites `i64 → f64` des arguments et retours (y compris fonctions inlinées).

### Vérificateur de types
- Typage réellement appliqué : annotations et affectations (`E0303`), éléments de `vec` et
  initialisation `vec[T](n, val)` (`E0303`), opérateurs invalides sur `str` (`E0304`), indice
  ou taille de `vec` non `i64` (`E0305`), type de retour (`E0306`), argument d'appel
  (`E0307`), tableau non mutable à l'indexation (`E0201`), `requires` non booléen (`E0308`),
  appel FFI sans `!ffi` (`E0315`).
- Seule conversion implicite : `i64 → f32/f64` ; `f64 → i64` exige `as i64`.

### Backend Linux (ELF64, zéro libc)
- **`kora build --target linux`** (alias `elf`) : nouveau backend **ELF x86-64** (`kora/src/elf_linux.rs`)
  sans libc ni `ld.so` — ELF64 `ET_EXEC`, point d'entrée `0x401000`, un seul segment `PT_LOAD`,
  code au même format que le PE32+ (ABI Win64 interne). Cible par défaut : `windows` sur hôte
  Windows, `linux` sinon ; `--target windows|win|pe` force le PE32+ ; cible inconnue refusée
  (code 1) ; sortie par défaut `a.out` (Linux) / `a.exe` (Windows) ; bit exécutable `0755` posé
  sur hôte Unix.
- **Runtime Linux** : les 16 imports kernel32 sont redirigés par une table d'adresses en
  `.rdata` vers des shims en appels système directs (`exit_group`, `write`, `read`, `openat`,
  `close`, `fstat`, `newfstatat`, `unlink`, `mmap`, `munmap`, `clock_gettime`, `nanosleep`) ;
  les 30 slots GUI pointent sur un stub de repli.
- **FFI** : `win(...)` est refusé à la compilation pour la cible Linux (message explicite : FFI
  Win32 réservée à Windows) ; `mem_alloc`/`mem_load*`/`mem_store*`/`fn_addr`/`ptr_str`
  restent disponibles (`mmap`/`munmap`, taille nulle ou négative refusée → panic
  `allocation invalide`).
- **Builtins** : `print`, `input`, `read_file`, `write_file`, `file_exists`, `delete_file`,
  `env_get`, `arg_count`/`arg_str`/`arg_int` (arguments avec espaces/tabulations mis entre
  guillemets), `now_ms`, `sleep_ms` et les builtins chaînes/maths fonctionnent en ELF.
- **`clock_ms()` en natif** (PE32+ et ELF) : temps écoulé depuis le démarrage en `f64`, base
  `GetTickCount64` relevée dans le `.bss` par le point d'entrée (aligné sur la VM) ; auparavant
  seul le PE/VM le connaissaient partiellement (`Symbole natif introuvable` sur `kora build`).
- **`Codegen::apply_relocs`** partagé PE/ELF ; `compile_to_pe` / `compile_to_elf` via
  `compile_native(program, linux)`.
- **Tests** : nouveau `tests/test_linux.py` (hôte Linux, stdlib seule ; `SKIP` code 0 sur hôte
  non Linux) : différentiel ELF exécuté vs VM sur 18 extraits, builtins E/S/FFI absents de la
  VM comparés à des sorties attendues fixes, 6 exemples, 10 panics (rc 101 + message),
  rejet de `win()`, cible inconnue, sortie par défaut `a.out`, en-tête ELF64/ET_EXEC/entry
  `0x401000`, absence de `PT_INTERP`/`PT_DYNAMIC` et de référence `libc`.
- **CI** : nouveau job `linux-test` sur `ubuntu-latest` (build Rust, `python3 tests/test_linux.py`,
  artefact `Kora-linux-x64`) ; le job Windows est inchangé.

### Tests et documentation
- `tests/security_audit.py` réécrit : parité natif/VM (S1–S13), parité de comportement
  P1–P8 (`i64::MIN / -1`, enveloppement, `requires`, `vec` en paramètre, `region`),
  récursion VM (R1–R2), fuzzing du compilateur (F1–F7) ; code de sortie 1 en cas d'échec.
- Nouveau `tests/test_differential.py` : comparaison natif (PE32+) vs VM (sortie + code de
  retour) sur 18 extraits embarqués, 3 constructions non supportées par le natif (rejet
  explicite + VM correcte) et les exemples/applis du dépôt ; 26 PASS, 4 SKIP documentés.
- `tests/test_typecheck.py` : 36 cas (25 négatifs avec code d'erreur exact, 11 positifs
  exécutés en natif et en VM).
- `scripts/test.ps1`, CI et release exécutent aussi `test_typecheck.py` et
  `test_differential.py`.
- `tests/test_batteries.py` : critère de panic VM aligné sur le natif (rc=101 + message).
- Nouveaux documents `SECURITY.md` (contrat de sûreté) et `ROADMAP.md` ; limites et codes
  d'erreur mis à jour dans `docs/08-REFERENCE-LANGAGE.md` ; `BENCHMARKS.md` précise les
  optimisations dédiées à `fib(38)`, `collatz_200k` et `sum_50M`.
- README : plus de téléchargement-exécution direct (`irm ... | iex`) ; vérification SHA256
  de l'archive de release recommandée.
- **`bin/kora.exe` n'est plus versionné dans Git** : il est reconstruit par
  `scripts/build.ps1`, publié dans les releases GitHub (`releases/latest/download/kora.exe`,
  archive `.zip` + `.sha256`) et téléchargé par `scripts/download.ps1` (archive de release
  avec vérification SHA256).
- Release GitHub : notes rédigées (`.github/release-notes/v0.1.0.md` et `.github/release-notes/v0.2.0.md`), noms « Kora v0.1.0 » et « Kora v0.2.0 ».
- Version portée à **0.2.0** (`kora/Cargo.toml`, archive `Kora-v0.2.0-win64.zip`, artefacts CI
  `Kora-win64` / `Kora-linux-x64`).

## [0.1.0] — 2026-12-20

Première version publique. Le langage, le compilateur, la VM, le backend natif et les
bibliothèques intégrées sont fonctionnels.

### Langage
- Syntaxe indentée (4 espaces), commentaires `#`, fonctions `fn`, `let` / `let mut`, `if` / `elif` / `else`, `while`, `for i in a..b`, `for p in table`, `break`, `continue`, `return`, `region`, `requires` (parsé).
- Types `i64`, `f64`, `f32`, `bool`, `str`, `unit`, `vec[T]`, `table[T]` (Struct-of-Arrays), `type Nom` (structures), conversion `as`.
- Système d'effets : fonctions pures par défaut, `!io`, `!alloc`, `!mut` déclarés et vérifiés (`E0312`).
- Opérateurs bit à bit `& | ^ << >>`, décalage droit arithmétique, priorités façon Python, `elif`, `and` / `or` / `not`.
- Littéraux entiers décimaux, hexadécimaux `0xFF`, binaires `0b1010`, octaux `0o17`, flottants scientifiques `1.5e-3`.
- Chaînes : `+` (concaténation), `*` (répétition), six comparaisons, échappements `\n \r \t \0 \" \\`.
- 11 builtins chaîne : `str_find`, `str_starts_with`, `str_ends_with`, `str_cmp`, `str_upper`, `str_lower`, `str_trim`, `str_repeat`, `str_char`, `str_code`, `str_from_code`.
- `min` / `max` sur `i64`, `f64` et `str`.

### Compilateur et runtime natif
- Compilateur écrit en Rust : lexer, parseur (garde anti-débordement de pile à 100 niveaux), analyse sémantique à effets, formateur canonique (`kora fmt`), export AST JSON (`kora ast`), rapport de coût (`kora cost`), mode `--json` pour les IA.
- Backend x86-64 PE32+ écrit de zéro, **sans CRT ni bibliothèque externe** : exécutables de 2 à 10 Ko.
- Allocation de registres Win64 callee-saved (`rbx`, `rsi`, `rdi`, `r12`–`r15`, `XMM6`–`XMM15`), inlining des fonctions pures, optimisation d'appels terminaux, passage d'arguments zéro-spill, propagation de constantes.
- Vérifications à l'exécution : index hors bornes, division/modulo par zéro, allocation invalide → panic propre (`rc=101`) avec vidage du tampon `stdout`.
- `vec` et `table` libérés automatiquement en fin de portée (RAII `VirtualFree`), tampon `stdout` de 16 Ko en `.bss`.
- VM complète (`kora run`) alignée sur le natif (mêmes opérateurs, mêmes builtins et mêmes messages).
- 6 suites de benchmarks comparant Kora à Rust `-O3` et Python 3.11 (voir `BENCHMARKS.md`).

### Win32 (FFI natif)
- Table d'imports multi-DLL : `kernel32`, `user32`, `gdi32`, `comdlg32` (46 fonctions), filtrée sur les fonctions réellement utilisées ; binaires console inchangés.
- Sous-système PE automatique : CUI (3) par défaut, WINDOWS (2) dès qu'un import hors kernel32 est utilisé.
- Builtins FFI : `win("Nom", args...)`, `mem_alloc`, `mem_load64/32/8`, `mem_store64/32/8`, `fn_addr("nom")`, `ptr_str(ptr)`.
- Les fonctions Kora suivent l'ABI Windows x64 complète et peuvent être passées comme callbacks (`WNDPROC`).

### Tests
- `tests/test_batteries.py` : 11 programmes natif + VM comparés à Python, tests de panics.
- `tests/security_audit.py` : 16 cas (8 attaques mémoire/arithmétiques, contournement d'effet, 7 entrées malformées).
- Suites de benchmarks : `bench/run_bench.py`, `run_academic_bench.py`, `run_more_bench.py`, `run_stress.py`, `run_big_app.py`, `run_real_coding.py`.
