# Kora — Accès Win32 (FFI natif)

> Permettre à un programme Kora d'appeler directement l'API Windows (fonctions `kernel32`,
> `user32`, `gdi32`, `comdlg32`, callbacks Kora appelés par Windows), sans CRT, sans
> bibliothèque externe, sans fichier `.lib` ni compilateur C.

---

## 1. Ce que le compilateur natif sait faire

Tous les builtins ci-dessous sont compilés en instructions x86-64 directes par
`kora/src/x64_pe.rs`. Ils n'existent que dans le backend natif (`kora build`) ; la VM
(`kora run`) fournit des substituts (voir §4).

### 1.1 `win("NomFonction", arg0, arg1, ...)` → `i64`

Appelle une fonction de l'API Windows et retourne sa valeur de retour (`rax`).

- Le **premier argument doit être un littéral de chaîne** : le nom de la fonction Win32.
  Il est résolu **à la compilation** vers son emplacement dans la table d'imports (IAT).
  Un nom inconnu ou non importé est une erreur de compilation :
  `Fonction Win32 inconnue ou non importée: Foo`.
- Les arguments suivants sont évalués de gauche à droite, puis placés selon l'ABI Windows x64 :
  4 premiers dans `rcx`, `rdx`, `r8`, `r9`, les suivants sur la pile à `[rsp+32+(i-4)*8]`
  (la taille de trame est ajustée automatiquement).
- Effets : `!io` **et** `!ffi` (la fonction appelante doit déclarer `!ffi`, sinon `E0315`,
  et `!io`, sinon `E0312`, ou propager ces effets).
- Un littéral de chaîne Kora étant un pointeur NUL-terminé, il peut être passé directement
  comme `LPCSTR` (ex. `win("MessageBoxA", 0, "Bonjour", "Kora", 0)`).
- Les nombres passés pour les pointeurs nuls ou les constantes Win32 s'écrivent en `i64`
  (ex. `-2147483648` pour `CW_USEDEFAULT`, `13565952` pour `WS_OVERLAPPEDWINDOW`).

```kora
fn main() !io !ffi
    win("MessageBoxA", 0, "Bonjour de Kora", "Kora", 0)
```

> Tous les builtins de cette section (`win`, `mem_*`, `fn_addr`, `ptr_str`) exigent l'effet
> `!ffi` (`E0315` dans `kora check`), contrôlé au site d'appel et propagé aux appelants.

### 1.2 `mem_alloc(n)` → `i64`

Alloue `n` octets **zéro-remplis** via `VirtualAlloc(NULL, n, MEM_COMMIT|MEM_RESERVE, PAGE_READWRITE)`.
Retourne le pointeur ; en cas d'échec, panic propre (`Kora panic: allocation impossible`, code 101).
Effet requis : `!ffi`. Sert à construire des structures Win32 ou des tampons bruts.

### 1.3 `mem_load64(ptr, offset)` / `mem_load32(ptr, offset)` / `mem_load8(ptr, offset)` → `i64`

Lit un entier (64, 32 ou 8 bits, étendu sur 64 bits) à l'adresse `ptr + offset`.
`mem_load32` et `mem_load8` étendent sans signe. Effet requis : `!ffi`.

### 1.4 `mem_store64(ptr, offset, valeur)` / `mem_store32(...)` / `mem_store8(...)` → `0`

Écrit `valeur` (64, 32 ou 8 bits) à l'adresse `ptr + offset`. Retourne `0`. Effet requis : `!ffi`.
Aucune vérification de borne : comme en C, c'est au programme de rester dans la zone allouée.

### 1.5 `fn_addr("nom_fonction_kora")` → `i64`

Retourne l'adresse native d'une fonction Kora du programme (erreur de compilation si elle
n'existe pas). C'est ce qui permet de passer une fonction Kora comme **callback Win32**
(`WNDPROC`, `lpfnHook`, etc.).

Toutes les fonctions Kora suivent déjà l'ABI Windows x64 complète (paramètres `rcx/rdx/r8/r9`
puis pile, retour `rax`, registres callee-saved `rbx/rsi/rdi/r12-r15` et `XMM6-XMM15`
sauvegardés, pile alignée sur 16 octets). Une fonction Kora est donc directement appelable
par Windows :

```kora
fn wnd_proc(hwnd: i64, msg: i64, wparam: i64, lparam: i64) -> i64 !io !ffi
    ...
    return win("DefWindowProcA", hwnd, msg, wparam, lparam)

# plus loin (dans une fonction déclarant elle aussi !ffi)
mem_store64(cls, 8, fn_addr("wnd_proc"))   # WNDCLASSEXA.lpfnWndProc
```

> Toute fonction qui appelle `win(...)`, `mem_store*`, `fn_addr(...)` ou `ptr_str(...)` doit
> déclarer `!ffi` (en plus de `!io` si elle fait des E/S) : `kora check`, `kora run` et
> `kora build` rejettent sinon l'appel avec `E0315`.

> Une fonction utilisée comme callback ne peut pas être inlinée par le compilateur : c'est
> sans risque, `fn_addr` force son émission et son adresse réelle est utilisée.

### 1.6 `ptr_str(ptr)` → `str`

Ne change rien au code généré : la valeur de `ptr` est simplement **retypée** en `str`.
Cela permet de passer un tampon alloué par `mem_alloc` aux builtins chaîne/fichier
(`read_file(ptr_str(pathbuf))`, `write_file(ptr_str(pathbuf), ptr_str(buf))`,
`file_exists(ptr_str(buf))`, `print(ptr_str(buf))`…).

### 1.7 Échappement `\0` dans les chaînes

Les littéraux de chaîne acceptent `\0` en plus de `\n \r \t \" \\`. Indispensable
pour les listes de chaînes séparées par des octets nuls et terminées par **deux** nuls
(par exemple le filtre `lpstrFilter` de `OPENFILENAMEA`) :

```kora
mem_store64(ofn, 24, "Fichiers texte (*.txt)\0*.txt\0Tous les fichiers (*.*)\0*.*\0\0")
```

---

## 2. Imports : DLL, sous-système et filtrage

Le backend PE32+ écrit sa propre table d'imports (IDT, ILT, IAT, table Hint/Name) et gère
plusieurs DLL. Les fonctions disponibles sont déclarées dans `kora/src/x64_pe.rs` :

| DLL | Slot de base | Fonctions |
| :--- | :--- | :--- |
| `kernel32.dll` | `0` | `ExitProcess`, `GetStdHandle`, `WriteFile`, `VirtualAlloc`, `VirtualFree`, `GetTickCount64`, `Sleep`, `GetCommandLineA`, `CreateFileA`, `ReadFile`, `GetFileSize`, `CloseHandle`, `GetFileAttributesA`, `GetEnvironmentVariableA`, `DeleteFileA`, `GetModuleHandleA`, `SetConsoleOutputCP` |
| `user32.dll` | `USER32_SLOT0` | `RegisterClassExA`, `CreateWindowExA`, `ShowWindow`, `UpdateWindow`, `GetMessageA`, `TranslateMessage`, `DispatchMessageA`, `DefWindowProcA`, `SendMessageA`, `GetWindowTextLengthA`, `GetWindowTextA`, `SetWindowTextA`, `CreateMenu`, `CreatePopupMenu`, `AppendMenuA`, `SetMenu`, `PostQuitMessage`, `LoadCursorA`, `MessageBoxA`, `SetFocus`, `MoveWindow`, `GetClientRect`, `GetWindowLongPtrA`, `SetWindowLongPtrA`, `DestroyWindow`, `GetSystemMetrics`, `EnableWindow` |
| `gdi32.dll` | `GDI32_SLOT0` | `GetStockObject` |
| `comdlg32.dll` | `COMDLG32_SLOT0` | `GetOpenFileNameA`, `GetSaveFileNameA` |

Règles d'émission :

1. **Filtrage** : seules les fonctions réellement appelées sont écrites dans la table
   d'imports ; un programme console n'importe que `kernel32.dll` (aucune taille de binaire
   console n'est modifiée par le FFI). `kernel32.dll` est toujours présente (le point
   d'entrée appelle `ExitProcess`).
2. **Sous-système** : dès qu'une fonction hors `kernel32` (`user32`, `gdi32`, `comdlg32`)
   est référencée, l'en-tête PE passe en sous-système **WINDOWS (2)** (application GUI, pas
   de console) au lieu de **CUI (3)**. Un programme qui n'utilise pas le FFI reste en CUI.
3. **Ajouter une fonction Win32** : ajouter son nom dans le tableau correspondant
   (`USER32_IMPORTS`, `GDI32_IMPORTS`, `COMDLG32_IMPORTS` ou `KERNEL32_IMPORTS`), mettre à
   jour la longueur du tableau `[&str; N]`. Les slots (`*_SLOT0`, `win32_slot`,
   `iat_slot_offset`) sont calculés à partir de ces longueurs : rien d'autre à modifier.

> Les imports sont résolus par le *loader* Windows à partir des noms : les DLL et fonctions
> utilisées doivent exister sur la machine cible (elles font partie de Windows depuis
> toujours pour celles listées ici). Le suffixe `A` indique les versions ANSI.

---

## 3. Structures Win32 utiles (vérifiées contre le SDK Windows 10.0.26100)

Les tailles et offsets ci-dessous sont ceux des en-têtes du SDK (`WinUser.h`, `CommDlg.h`).
Ils servent de référence quand on construit une structure à la main avec `mem_alloc` +
`mem_store*`.

### 3.1 `WNDCLASSEXA` (80 octets)

| Offset | Taille | Champ | Valeur typique |
| :--- | :--- | :--- | :--- |
| `0x00` | 4 | `cbSize` | `80` |
| `0x04` | 4 | `style` | `3` (`CS_HREDRAW \| CS_VREDRAW`) |
| `0x08` | 8 | `lpfnWndProc` | `fn_addr("wnd_proc")` |
| `0x10` | 4 | `cbClsExtra` | `0` |
| `0x14` | 4 | `cbWndExtra` | `0` |
| `0x18` | 8 | `hInstance` | `win("GetModuleHandleA", 0)` |
| `0x20` | 8 | `hIcon` | `0` |
| `0x28` | 8 | `hCursor` | `win("LoadCursorA", 0, 32512)` (`IDC_ARROW`) |
| `0x30` | 8 | `hbrBackground` | `6` (`COLOR_WINDOW + 1`) |
| `0x38` | 8 | `lpszMenuName` | `0` |
| `0x40` | 8 | `lpszClassName` | nom de classe choisi |
| `0x48` | 8 | `hIconSm` | `0` |

### 3.2 `OPENFILENAMEA` (160 octets, `lStructSize = 152`)

| Offset | Taille | Champ | Valeur typique |
| :--- | :--- | :--- | :--- |
| `0x00` | 4 | `lStructSize` | `152` |
| `0x08` | 8 | `hwndOwner` | fenêtre propriétaire (ou `0`) |
| `0x10` | 8 | `hInstance` | `0` |
| `0x18` | 8 | `lpstrFilter` | `"Fichiers texte (*.txt)\0*.txt\0Tous les fichiers (*.*)\0*.*\0\0"` |
| `0x20` | 8 | `lpstrCustomFilter` | `0` |
| `0x28` | 4 | `nMaxCustFilter` | `0` |
| `0x2C` | 4 | `nFilterIndex` | `1` |
| `0x30` | 8 | `lpstrFile` | tampon (ex. 1024 octets), pré-rempli avec le chemin courant |
| `0x38` | 4 | `nMaxFile` | `1024` |
| `0x40` | 8 | `lpstrFileTitle` | `0` |
| `0x48` | 4 | `nMaxFileTitle` | `0` |
| `0x50` | 8 | `lpstrInitialDir` | `0` |
| `0x58` | 8 | `lpstrTitle` | `"Ouvrir"` / `"Enregistrer sous"` |
| `0x60` | 4 | `Flags` | `530444` (`0x8180C`, ouvrir) / `530446` (`0x8180E`, enregistrer) |
| `0x64` | 2 | `nFileOffset` | `0` |
| `0x66` | 2 | `nFileExtension` | `0` |
| `0x68` | 8 | `lpstrDefExt` | `"txt"` |
| `0x70` | 8 | `lCustData` | `0` |
| `0x78` | 8 | `lpfnHook` | `0` |
| `0x80` | 8 | `lpTemplateName` | `0` |
| `0x88` | 8 | `pvReserved` | `0` |
| `0x90` | 4 | `dwReserved` | `0` |
| `0x94` | 4 | `FlagsEx` | `0` |

Flags utilisés : `OFN_EXPLORER` (`0x80000`) | `OFN_FILEMUSTEXIST` (`0x1000`) |
`OFN_PATHMUSTEXIST` (`0x800`) | `OFN_HIDEREADONLY` (`4`) | `OFN_NOCHANGEDIR` (`8`),
plus `OFN_OVERWRITEPROMPT` (`2`) pour l'enregistrement.

### 3.3 `MSG` (48 octets en x64)

`hwnd` `0x00`, `message` `0x08`, `wParam` `0x10`, `lParam` `0x18`, `time` `0x20`,
`pt.x` `0x24`, `pt.y` `0x28`. Un bloc de 64 octets suffit.

### 3.4 Boucle de messages type

```kora
let msg = mem_alloc(64)
let mut running = 1
while running != 0
    let r = win("GetMessageA", msg, 0, 0, 0)
    if r <= 0
        running = 0
    else
        win("TranslateMessage", msg)
        win("DispatchMessageA", msg)
```

`GetMessageA` retourne `0` sur `WM_QUIT` et `-1` en erreur : les deux terminent la boucle.

---

## 4. VM (`kora run`) et FFI

La VM n'a pas accès à Win32. Elle fournit des substituts pour que le code mixte reste
analysable : `win(...)` retourne `0`, `fn_addr(...)` retourne `0`, `ptr_str(...)` retourne
`""`. En revanche `mem_alloc` / `mem_load*` / `mem_store*` échouent explicitement
(`… n'est pas disponible dans la VM (accès Win32/mémoire brute : compilez en natif)`), car
un pointeur factice masquerait un bug.

**Un programme qui utilise `win(...)` ou l'accès mémoire brut ne se lance donc pas avec
`kora run` : il faut `kora build`.** L'analyse d'effets (`!ffi`, `E0315`) s'applique aux deux
backends : `kora check` et `kora run` rejettent un appel FFI sans `!ffi` dans la signature.

## 5. Cible Linux (`--target linux`)

- `win(...)` (kernel32, user32, gdi32, comdlg32) est **refusé à la compilation** pour la cible
  Linux : `Erreur backend natif x86-64: win(...) n'est pas supporté pour la cible Linux (ELF) :
  la FFI Win32 (user32/gdi32/comdlg32) est réservée à Windows ; mem_alloc/mem_load/mem_store/
  fn_addr/ptr_str restent disponibles`. Aucune fenêtre ni boîte de dialogue Win32 n'existe en
  ELF.
- `mem_alloc` (`VirtualAlloc` → `mmap` anonyme lecture/écriture, taille totale en tête de page,
  pointeur utilisateur à `base + 16`), `mem_load64/32/8`, `mem_store64/32/8`, `fn_addr` et
  `ptr_str` fonctionnent en ELF (`!ffi` requis, comme sur Windows). `mem_alloc(n)` avec `n <= 0`
  ou un `mmap` refusé (taille déraisonnable) → `Kora panic: allocation invalide` (rc 101).
- Les helpers E/S du runtime (`read_file`, `write_file`, `file_exists`, `delete_file`,
  `env_get`, `input`, `arg_*`) sont compilés par le même codegen et passent par les shims
  kernel32 → syscalls Linux (voir `docs/08-REFERENCE-LANGAGE.md`, § 13 bis).


---

## 6. FFI C portable (`extern "C"`)

En plus de `win(...)`, Kora déclare des fonctions C standard dans un bloc `extern "C"` :

```kora
extern "C" "ucrtbase.dll"
    fn strlen(s: str) -> i64
    fn qsort(base: i64, num: i64, width: i64, compar: i64)

fn cmp(a: i64, b: i64) -> i64 !ffi
    let x = mem_load32(a, 0)
    let y = mem_load32(b, 0)
    if x < y
        return -1
    if x > y
        return 1
    return 0

fn main() !io !ffi
    let arr = mem_alloc(16)
    mem_store32(arr, 0, 30)
    mem_store32(arr, 4, 10)
    print(strlen("bonjour"))
    qsort(arr, 2, 4, fn_addr("cmp"))
    print(mem_load32(arr, 0))
```

- **Bibliothèque** : `"ucrtbase.dll"` par défaut (UCRT de Windows 10/11) ; un autre nom
  (`extern "C" "kernel32.dll"`, `"user32.dll"`, une DLL à vous…) ajoute un descripteur
  d'import réel au PE, à la suite de kernel32/user32/gdi32/comdlg32. Le chargeur Windows
  résout chaque fonction déclarée au démarrage : une fonction absente fait échouer le
  chargement.
- **Types** : `i64`, `bool`, `str` (`char*` NUL-terminé), `unit` en retour ; 6 paramètres
  maximum (`E0222` sinon, `kora explain E0222`). Effet `!ffi` obligatoire (`E0315`) ; nom en
  conflit avec un builtin, un autre extern (`E0101`) ou une fonction Kora (`E0102`) refusé.
- **Callbacks** : `fn_addr("nom")` (ABI Win64) — testés avec `qsort` (4 arguments),
  `qsort_s` (5 arguments, callback `(ctx, a, b)`) et `bsearch_s` (6 arguments, idem).
- **Exports d'`ucrtbase.dll` vérifiés** : `strlen`, `strcmp`, `atoi`, `toupper`, `malloc`,
  `free`, `puts`, `qsort`, `qsort_s`, `bsearch_s`, `memcmp`, `memcpy`, `strtol`, `hypot`,
  `exit`… oui ; `snprintf`, `sprintf`, `_snprintf` **non** (ils existent dans glibc, d'où le
  test Linux `extern_c_six_args`). Pour formater côté Windows, utilisez l'interpolation Kora
  ou une DLL qui exporte `snprintf` (ex. `msvcrt`/`libcmt` selon votre installation).
- **VM** : l'appel échoue explicitement (`… (extern "C") n'est pas disponible dans la VM :
  compilez en natif avec `kora build``), comme pour `win(...)`.
- **Linux (`--target linux`)** : un extern fait passer l'ELF en mode dynamique
  (`libc.so.6`/`libm.so.6`, `ld-linux`, GOT + trampolines ABI Win64 → SysV) ; sans extern,
  l'ELF reste statique zéro libc. Les callbacks `fn_addr` restent réservés au PE.
- **Ordre d'affichage** : `print` Kora est tamponné (vidé par `exit` / `fflush`), `puts` écrit
  dans stdout via stdio ; ne pas mélanger les deux pour un ordre précis.
