# bin/ - binaire prêt à l'emploi (Windows x86-64)

| Fichier | Taille | Rôle |
| :--- | :---: | :--- |
| `kora.exe` | ~840 Ko | Compilateur + VM Kora : `kora build`, `kora run`, `kora check`, `kora cost`, `kora ast`, `kora fmt` |

`kora.exe` n'est **pas versionné dans Git** (pour éviter qu'un binaire obsolète traîne dans
les sources). Récupérez-le de l'une de ces façons :

- **Release GitHub** (recommandé) :
  `irm https://github.com/ezekielcaron1-droid/Kora/releases/latest/download/kora.exe -OutFile kora.exe`
- **Construire depuis les sources** (Rust requis) : `.\scripts\build.ps1` ou `build.bat`,
  qui recompile `kora\src\` et copie le résultat dans `bin\kora.exe`.

Aucune installation : téléchargez le fichier et lancez-le.

```powershell
# Compiler un programme Kora en exécutable natif Windows
.\bin\kora.exe build examples\hello.kora -o hello.exe
.\hello.exe
```

- `kora.exe` est construit en Rust pour Windows x64 (aucun runtime à installer).
- Les programmes compilés par `kora build` n'importent que des DLL système de Windows
  (`kernel32.dll`, plus `user32.dll`/`gdi32.dll`/`comdlg32.dll` si le programme appelle
  des fonctions Win32) : aucun CRT, aucun runtime Kora à embarquer.
