# bin/ — binaire prêt à l'emploi (Windows x86-64)

| Fichier | Taille | Rôle |
| :--- | :---: | :--- |
| `kora.exe` | ~840 Ko | Compilateur + VM Kora : `kora build`, `kora run`, `kora check`, `kora cost`, `kora ast`, `kora fmt` |

Aucune installation : téléchargez le fichier et lancez-le.

```powershell
# Compiler un programme Kora en exécutable natif Windows
.\bin\kora.exe build examples\hello.kora -o hello.exe
.\hello.exe
```

- `kora.exe` est construit en Rust pour Windows x64 (aucun runtime à installer).
- Il est régénéré par `scripts\build.ps1` (ou `build.bat`) à partir de `kora\src\`.
- Les programmes compilés par `kora build` n'importent que des DLL système de Windows
  (`kernel32.dll`, plus `user32.dll`/`gdi32.dll`/`comdlg32.dll` si le programme appelle
  des fonctions Win32) : aucun CRT, aucun runtime Kora à embarquer.
