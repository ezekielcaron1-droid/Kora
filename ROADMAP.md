# Feuille de route de Kora

Synthèse des retours externes (quatre relectures du dépôt en décembre 2026) et de l'état
réel du code, vérifié par la suite de tests. La référence du langage à jour reste
[`docs/08-REFERENCE-LANGAGE.md`](docs/08-REFERENCE-LANGAGE.md).

## Déjà fait (v0.1.0 → prochaine version)

- **Parité VM / natif sur les erreurs d'exécution** : index hors bornes (lecture et
  écriture), division et modulo par zéro, allocation invalide → même message
  `Kora panic: ...` et code de sortie `101` sur les deux backends
  (`tests/security_audit.py`, S1–S8).
- **Pile de la VM** : exécution sur un thread à pile de 64 Mo et profondeur d'appel limitée
  à 10 000 → `Kora panic: debordement de pile (recursion trop profonde)` au lieu d'un crash
  (R1–R2).
- **Vérificateur de types appliqué** : annotations (`E0303`), affectations, éléments de
  `vec`, arguments (`E0307`), retours (`E0306`), opérateurs sur `str` (`E0304`), indices et
  tailles non entiers (`E0305`), tables non mutables (`E0201`) ; 21 cas négatifs et 10 cas
  positifs dans `tests/test_typecheck.py`.
- **Conversion implicite `i64 → f64`** cohérente partout (variable annotée, affectation,
  argument, retour, fonction inlinée) sur les deux backends ; `f64 → i64` exige `as i64`.
- **Garde `n <= 1`** dans la passe Collatz du backend (le `bsf` sur 0 est indéfini).
- **Honnêteté des benchmarks** : les optimisations dédiées (déroulage des feuilles de `fib`,
  `bsf` pour Collatz, repliement de constantes de `sum_50M`) sont documentées dans
  `BENCHMARKS.md` ; ratios et totaux recalculés à partir des temps mesurés.
- **Fuzzing du compilateur** : 7 entrées malformées testées à chaque CI (F1–F7).
- **Sécurité documentée** : `SECURITY.md` (garanti / non garanti) et ce document.

## Priorité 1 — fiabilité du backend natif

- `i64::MIN / -1` : le natif déclenche aujourd'hui une exception matérielle `0xC0000095`
  (la VM enveloppe). Ajouter un test avant la division signée (ou envelopper comme la VM)
  et couvrir le cas dans `security_audit.py`.
- **Bornes des `vec`/`table` en paramètre de fonction** : passer aussi la longueur ou
  propager une vérification ; aujourd'hui le natif passe un pointeur nu.
- **Tests différentiels natif ↔ VM** systématiques (sorties + codes de retour) sur les
  exemples et une partie des benchmarks.
- **Diagnostics plus riches** : extraits de code colorés, suggestions applicables
  (les champs `patch_line`/`patch_with` existent déjà dans `Diagnostic`).
- Tests unitaires Rust (`cargo test`) pour le lexer, le parseur et le vérificateur.

## Priorité 2 — langage et outillage

- `requires` réellement vérifié à l'entrée/sortie des fonctions ; `region` avec une
  sémantique d'allocation réelle (arène libérée en fin de bloc).
- `match`, `Result`/`Option`, gestion d'erreurs (`?`), modules/imports, génériques simples.
- `%=`, `&=`, `|=`, `^=`, `<<=`, `>>=`.
- `vec` redimensionnables, `map`/`dict`, `str_split`, conversions `f64 ↔ str`.
- API Win32 Unicode (`*W`) en plus des versions ANSI `*A`.
- Affichage `stderr` distinct et `debug`/`assert`.
- Serveur de langage (LSP) et coloration syntaxique pour éditeurs.

## Priorité 3 — performance et portabilité

- SIMD réellement utilisé pour `f64` (aujourd'hui SSE2 scalaire pour les `f64`, SIMD pour
  les `f32` des tables SoA) ; vectorisation des boucles signalées par `kora cost`.
- Backend **ELF x86-64 (Linux)** en plus du PE32+ ; sortie `kora build --target linux`.
- Auto-hébergement à terme (le compilateur est aujourd'hui écrit en Rust, sans dépendance).
- Réduire les optimisations spécifiques à un benchmark au profit de passes générales
  (spécialisation d'appels, force brute des défauts bien choisis).

## Ce qui n'est pas prévu à court terme

- Ramasse-miettes (les `vec`/`table` restent libérés par portée ; les chaînes ne sont
  toujours pas libérées).
- Bac à sable d'exécution : un programme Kora a les droits de l'utilisateur.
- Bibliothèque standard étendue hors des builtins listés dans `docs/08`.
