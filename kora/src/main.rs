mod ast;
mod bytecode;
mod elf_linux;
mod fmt;
mod json;
mod lexer;
mod lsp;
mod parser;
mod sema;
mod vm;
mod x64_pe;

use std::env;
use std::fs;
use std::process;

/// Extrait de code source avec la ligne fautive et un soulignement `^^^^`.
fn print_source_excerpt(src: &str, line: usize, col: usize, end_col: usize) {
    if line == 0 {
        return;
    }
    if let Some(text) = src.lines().nth(line - 1) {
        let lnum = line.to_string();
        let pad = " ".repeat(lnum.len());
        let trimmed = text.trim_end_matches('\r');
        eprintln!("{} | {}", lnum, trimmed);
        let start = col.saturating_sub(1);
        let width = end_col.saturating_sub(col).max(1);
        eprintln!("{} | {}{}", pad, " ".repeat(start), "^".repeat(width));
    }
}

fn print_error_snippet(src: &str, file: &str, line: usize, col: usize, end_col: usize, message: &str) {
    eprintln!("{}:{}:{}: {}", file, line, col, message);
    print_source_excerpt(src, line, col, end_col);
}

/// Affiche un diagnostic du vérificateur avec l'extrait de code souligné et son aide.
fn print_diagnostic(src: &str, file: &str, d: &sema::Diagnostic) {
    eprintln!(
        "{}:{}:{}: [{} {}] {}",
        file, d.span.line, d.span.col, d.severity, d.code, d.message
    );
    print_source_excerpt(src, d.span.line, d.span.col, d.span.end_col);
    if let Some(ref h) = d.hint {
        eprintln!("    aide: {}", h);
    }
}

/// Catalogue `kora explain E0xxx` / `kora --explain E0xxx`.
fn explain_code(code: &str) -> Option<&'static str> {
    Some(match code {
        "E0000" => "E0000 — Lecture du fichier impossible.\n  Le fichier passé à kora est absent, illisible ou n'est pas de l'UTF-8 valide.\n  Vérifiez le chemin et l'encodage (UTF-8 sans BOM).",
        "E0001" => "E0001 — Erreur de lexage.\n  Un caractère ou un littéral est invalide (entier hors i64, chaîne non terminée, indentation\n  incohérente...). Vérifiez la ligne soulignée ; les entiers négatifs extrêmes s'écrivent\n  directement `-9223372036854775808`.",
        "E0002" => "E0002 — Erreur de syntaxe.\n  Le parseur ne reconnaît pas la structure du programme (indentation, `:` manquant,\n  expressions mal formées...). Comparez avec la référence docs/08-REFERENCE-LANGAGE.md.",
        "E0222" => "E0222 - Declaration ou appel `extern \"C\"` invalide.\n  Une fonction `extern \"C\"` accepte au plus 6 parametres, de types i64, bool, str ou unit\n  (retour compris), et son nom doit etre libre (ni fonction, ni builtin, ni autre extern).\n  Son appel exige l'effet `!ffi` et n'est pas disponible dans la VM (`kora run`).",
        "E0201" => "E0201 — Écriture dans un tableau non mutable.\n  Un `vec` ou une `table` doit être déclaré `let mut` pour être modifié.\n  Correction : `let mut a = ...`.",
        "E0202" => "E0202 — Variable inconnue.\n  Le nom utilisé n'est pas déclaré dans la portée courante, ou n'est pas un paramètre.\n  Vérifiez l'orthographe ; pour passer une fonction à `fn_addr`, mettez son nom entre\n  guillemets : `fn_addr(\"main\")`.",
        "E0301" => "E0301 — Nombre d'arguments incorrect.\n  La fonction appelée n'attend pas ce nombre d'arguments. Consultez sa signature (`fn`).",
        "E0302" => "E0302 — Fonction inconnue.\n  Aucune fonction de ce nom n'est déclarée (ni builtin). Vérifiez l'orthographe ou la déclaration.",
        "E0303" => "E0303 — Type incompatible dans une annotation ou une affectation.\n  La valeur ne correspond pas au type déclaré. Seule conversion implicite : `i64 -> f32/f64`.\n  Pour l'inverse, écrivez `x as i64`.",
        "E0304" => "E0304 — Opérateur invalide sur `str`.\n  Les chaînes supportent `+`, `*` (répétition), les comparaisons et l'égalité, pas l'arithmétique.",
        "E0305" => "E0305 — Indice ou taille de `vec` non entier.\n  Un indice ou une taille doit être de type `i64` (ex. `a[0]`, `vec[n]`).",
        "E0306" => "E0306 — Type de retour incompatible.\n  La valeur retournée ne correspond pas au type annoté après `->`. Ajoutez `as i64`/`as f64` si besoin.",
        "E0307" => "E0307 — Argument de type incompatible (ou mauvais argument pour un builtin).\n  La valeur passée ne correspond pas au type attendu. Exemple : `fn_addr` attend une chaîne\n  entre guillemets (`fn_addr(\"main\")`), pas un nom nu.",
        "E0308" => "E0308 — `requires` non booléen.\n  La condition d'une précondition `requires` doit être de type `bool` (comparaison, `and`/`or`/`not`).",
        "E0312" => "E0312 — Effet `!io` manquant.\n  La fonction appelle une opération d'entrée/sortie (print, fichiers, args...) sans déclarer\n  `!io` dans sa signature. Ajoutez `!io` ou propagez l'effet à l'appelant.",
        "E0313" => "E0313 — Effet `!alloc` manquant.\n  La fonction alloue (`vec[...]`, `table[...]`) sans déclarer `!alloc`. Ajoutez `!alloc`.",
        "E0314" => "E0314 — Effet `!mut` manquant.\n  La fonction modifie un état (variable globale ou paramètre) sans déclarer `!mut`.",
        "E0315" => "E0315 — Effet `!ffi` manquant.\n  `win(...)`, `mem_alloc`, `mem_load*`, `mem_store*`, `fn_addr` et `ptr_str` exigent `!ffi`\n  dans la signature de la fonction appelante : `fn main() !io !ffi`.",
        "E0220" => "E0220 - Élément privé utilisé hors de son module.\n  Un élément `mod.item` sans `pub` n'est accessible que depuis l'intérieur du module `mod`.",
        "E0221" => "E0221 - Destructuration invalide.\n  `let (a, b) = valeur` attend un tuple de meme taille que le nombre de variables ;\n  un `mut` peut preciser les variables reassignables (`let (a, mut b) = t`).",
        "E0219" => "E0219 - Slice impossible sur ce type.\n  Seuls les `vec[T]` et les slices `slice[T]` se découpent avec `v[a..b]`.",
        "E0218" => "E0218 - Accès à un élément de tuple invalide.\n  Sur un tuple `(T0, T1, ...)`, seuls les indices `.0` à `.len - 1` existent (pas de nom de champ).",
        "E0216" => "E0216 - Type inconnu dans un littéral de structure.\n  Le nom utilisé dans `Nom { champ: valeur }` ne correspond à aucun `type Nom` déclaré.",
        "E0217" => "E0217 - Champ manquant ou fourni deux fois dans un littéral de structure.\n  Un littéral `Nom { ... }` doit fournir chaque champ déclaré exactement une fois.",
        "E0212" => "E0212 - Enum ou variante inconnu.\n  Verifiez le nom de l'enum (ex. Shape, Option, Result) et de la variante.\n  Les variantes d'un enum doivent etre declarees dans son bloc `enum`.",
        "E0213" => "E0213 - Nombre d'arguments incorrect pour une variante.\n  `Nom.Variante(a, b)` doit recevoir exactement le nombre de champs declares pour la variante.",
        "E0214" => "E0214 - Nombre de liaisons incorrect dans un motif `match`.\n  `Nom.Variante(x, y)` doit lier exactement le nombre de champs de la variante.",
        "E0215" => "E0215 - Motif incompatible avec le type de la valeur.\n  La variante citee n'appartient pas a l'enum de l'expression testee dans `match`.",
        _ => return None,
    })
}

/// Charge recursivement les modules `import "chemin.kora"` (chemin relatif au fichier
/// importateur). Un meme fichier n'est charge qu'une fois ; les declarations en double
/// (hors module deja visite) sont refusees.
fn load_imports(
    program: &mut ast::Program,
    file: &str,
    visited: &mut std::collections::HashSet<String>,
) -> Result<(), String> {
    let imports = std::mem::take(&mut program.imports);
    let base_dir = std::path::Path::new(file)
        .parent()
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| std::path::PathBuf::from("."));
    for (imp, _span) in imports {
        let full = base_dir.join(&imp);
        let key = std::fs::canonicalize(&full)
            .unwrap_or_else(|_| full.clone())
            .to_string_lossy()
            .to_string();
        if !visited.insert(key) {
            continue;
        }
        let src = std::fs::read_to_string(&full)
            .map_err(|e| format!("Import `{}` introuvable: {}", imp, e))?;
        let toks = lexer::tokenize(&src).map_err(|e| {
            format!("{}:{}:{}: {}", full.display(), e.span.line, e.span.col, e.message)
        })?;
        let mut parser = parser::Parser::new(toks);
        let mut sub = parser.parse_program().map_err(|e| {
            format!("{}:{}:{}: {}", full.display(), e.span.line, e.span.col, e.message)
        })?;
        load_imports(&mut sub, &full.to_string_lossy(), visited)?;
        for c in sub.consts {
            if program.consts.iter().any(|x| x.name == c.name) {
                return Err(format!("Import `{}`: constante `{}` deja declaree", imp, c.name));
            }
            program.consts.push(c);
        }
        for ex in sub.externs {
            if program.externs.iter().any(|x| x.name == ex.name) {
                return Err(format!(
                    "Import `{}`: fonction externe `{}` deja declaree",
                    imp, ex.name
                ));
            }
            program.externs.push(ex);
        }
        for st in sub.structs {
            if program.structs.iter().any(|x| x.name == st.name) {
                return Err(format!("Import `{}`: type `{}` deja declare", imp, st.name));
            }
            program.structs.push(st);
        }
        for f in sub.functions {
            if program.functions.iter().any(|x| x.name == f.name) {
                return Err(format!("Import `{}`: fonction `{}` deja declaree", imp, f.name));
            }
            program.functions.push(f);
        }
    }
    Ok(())
}

fn main() {
    let args: Vec<String> = env::args().collect();
    // Mode explicatif : `kora explain E0xxx` ou `kora --explain E0xxx` (sans fichier).
    if args.len() >= 3 && (args[1] == "--explain" || args[1] == "explain") {
        match explain_code(&args[2]) {
            Some(text) => {
                println!("{}", text);
                process::exit(0);
            }
            None => {
                eprintln!(
                    "Code inconnu: {} (codes: E0000, E0001, E0002, E0201, E0202, E0212-E0222, E0301-E0308, E0312-E0315).",
                    args[2]
                );
                process::exit(1);
            }
        }
    }
    // Serveur LSP (JSON-RPC sur stdin/stdout), sans fichier ni argument supplementaire.
    if args.len() >= 2 && args[1] == "lsp" {
        process::exit(lsp::run());
    }
    if args.len() < 3 {
        print_usage();
        process::exit(1);
    }

    let cmd = args[1].as_str();
    // `-g` / `--debug` peut preceder le fichier (`kora build -g hello.kora`) ; les
    // autres options (`-o`, `--target`, `--json`) restent attendues apres le fichier.
    let mut file_idx = 2usize;
    while file_idx < args.len() {
        let a = args[file_idx].as_str();
        if a == "-g" || a == "--debug" {
            file_idx += 1;
        } else if a == "--target" || a == "-o" {
            file_idx += 2;
        } else {
            break;
        }
    }
    if file_idx >= args.len() {
        print_usage();
        process::exit(1);
    }
    let file = &args[file_idx];
    let json_mode = args.iter().any(|a| a == "--json");

    let src = match fs::read_to_string(file) {
        Ok(s) => s,
        Err(e) => {
            if json_mode {
                println!(
                    "{{\"ok\": false, \"file\": {}, \"diagnostics\": [{{\"code\": \"E0000\", \"severity\": \"error\", \"span\": {{\"line\": 1, \"col\": 1, \"end_col\": 1}}, \"message\": {}}}]}}",
                    json::escape_json(file),
                    json::escape_json(&format!("Erreur lecture: {}", e))
                );
            } else {
                eprintln!("Erreur lecture `{}`: {}", file, e);
            }
            process::exit(1);
        }
    };

    let tokens = match lexer::tokenize(&src) {
        Ok(t) => t,
        Err(e) => {
            if json_mode {
                println!(
                    "{{\"ok\": false, \"file\": {}, \"diagnostics\": [{{\"code\": \"E0001\", \"severity\": \"error\", \"span\": {{\"line\": {}, \"col\": {}, \"end_col\": {}}}, \"message\": {}}}]}}",
                    json::escape_json(file),
                    e.span.line,
                    e.span.col,
                    e.span.end_col,
                    json::escape_json(&e.message)
                );
            } else {
                print_error_snippet(&src, file, e.span.line, e.span.col, e.span.end_col, &e.message);
            }
            process::exit(1);
        }
    };

    let mut parser = parser::Parser::new(tokens);
    let mut program = match parser.parse_program() {
        Ok(p) => p,
        Err(e) => {
            if json_mode {
                println!(
                    "{{\"ok\": false, \"file\": {}, \"diagnostics\": [{{\"code\": \"E0002\", \"severity\": \"error\", \"span\": {{\"line\": {}, \"col\": {}, \"end_col\": {}}}, \"message\": {}}}]}}",
                    json::escape_json(file),
                    e.span.line,
                    e.span.col,
                    e.span.end_col,
                    json::escape_json(&e.message)
                );
            } else {
                print_error_snippet(&src, file, e.span.line, e.span.col, e.span.end_col, &e.message);
            }
            process::exit(1);
        }
    };

    // `kora doc` documente le seul fichier demande (les imports ne sont pas fusionnes).
    if cmd != "doc" {
        let mut visited = std::collections::HashSet::new();
        let main_key = std::fs::canonicalize(file)
            .unwrap_or_else(|_| std::path::PathBuf::from(file))
            .to_string_lossy()
            .to_string();
        visited.insert(main_key);
        if let Err(msg) = load_imports(&mut program, file, &mut visited) {
            eprintln!("Erreur import: {}", msg);
            process::exit(1);
        }
    }

    match cmd {
        "check" | "cost" => {
            let report = sema::check(&program);
            if json_mode {
                println!("{}", report.to_json(file));
            } else {
                for d in &report.diagnostics {
                    print_diagnostic(&src, file, d);
                }
                println!(
                    "Kora check {}: {} fonction(s) pure(s), {} table(s) SoA, {} boucle(s) vectorisable(s), {} alloc(s) en boucle.",
                    if report.has_errors() { "ÉCHEC" } else { "OK" },
                    report.stats.pure_functions,
                    report.stats.soa_tables,
                    report.stats.auto_vectorizable_loops,
                    report.stats.heap_allocs_in_loops
                );
            }
            if report.has_errors() {
                process::exit(1);
            }
        }
        "ast" => {
            println!("{}", ast_to_json(&program, file));
        }
        "fmt" => {
            print!("{}", fmt::format_program(&program));
        }
        "run" => {
            let report = sema::check(&program);
            if report.has_errors() {
                for d in &report.diagnostics {
                    eprintln!(
                        "{}:{}:{}: [{} {}] {}",
                        file, d.span.line, d.span.col, d.severity, d.code, d.message
                    );
                }
                process::exit(1);
            }
            // La VM tourne sur un thread dont la pile est assez grande pour la récursion
            // profonde ; au-delà de `vm::MAX_CALL_DEPTH`, elle panique proprement.
            // Arguments CLI transmis au programme : `kora run prog.kora a b` -> argv = [prog.kora, a, b].
            let cli_args: Vec<String> = args[2..].to_vec();
            // VM a bytecode (sous-ensemble noyau) ; `None` = programme hors sous-ensemble
            // (ou utilisant `arg_*`, absent du sous-ensemble), on retombe alors sur
            // l'interpreteur d'AST (`vm::Vm`). `KORA_NO_BYTECODE=1` force la VM d'AST
            // (utile pour comparer les deux moteurs) ; `KORA_VM_TRACE=1` trace le moteur
            // choisi sur stderr.
            let bc = if std::env::var_os("KORA_NO_BYTECODE").is_some() {
                None
            } else {
                bytecode::try_run(&program)
            };
            let result = match bc {
                Some(r) => r,
                None => {
                    if std::env::var_os("KORA_VM_TRACE").is_some() {
                        eprintln!("[kora] vm: ast (repli)");
                    }
                    std::thread::scope(|scope| {
                    match std::thread::Builder::new()
                        .name("kora-vm".to_string())
                        .stack_size(64 * 1024 * 1024)
                        .spawn_scoped(scope, || vm::Vm::with_cli_args(&program, cli_args).run().map(|_| ()))
                    {
                        Ok(handle) => handle.join().unwrap_or_else(|_| {
                            Err("débordement de pile (recursion trop profonde)".to_string())
                        }),
                        Err(e) => Err(format!("impossible de démarrer la VM: {}", e)),
                    }
                    })
                }
            };
            if let Err(e) = result {
                if let Some(msg) = vm::panic_message(&e) {
                    println!("Kora panic: {}", msg);
                    process::exit(101);
                }
                eprintln!("Erreur d'exécution: {}", e);
                process::exit(1);
            }
        }
        "build" => {
            let report = sema::check(&program);
            if report.has_errors() {
                for d in &report.diagnostics {
                    eprintln!(
                        "{}:{}:{}: [{} {}] {}",
                        file, d.span.line, d.span.col, d.severity, d.code, d.message
                    );
                }
                process::exit(1);
            }
            // Cible native : `--target linux` (ELF64) ou `--target windows` (PE32+).
            // Par défaut : Windows sur un hôte Windows, Linux ailleurs.
            let default_target = if cfg!(target_os = "windows") { "windows" } else { "linux" };
            let target = args
                .windows(2)
                .find(|w| w[0] == "--target")
                .map(|w| w[1].to_ascii_lowercase())
                .unwrap_or_else(|| default_target.to_string());
            let linux = match target.as_str() {
                "linux" | "elf" => true,
                "windows" | "win" | "pe" => false,
                other => {
                    eprintln!(
                        "Cible inconnue `{}` pour --target (attendu: linux ou windows)",
                        other
                    );
                    process::exit(1);
                }
            };
            let out_path = args
                .windows(2)
                .find(|w| w[0] == "-o")
                .map(|w| w[1].clone())
                .unwrap_or_else(|| {
                    if linux {
                        "a.out".to_string()
                    } else {
                        "a.exe".to_string()
                    }
                });

            // `-g` / `--debug` : ajoute les symboles de debug (DWARF v4 + .symtab pour
            // ELF, table de symboles COFF pour PE). Sans ce drapeau, sortie inchangee.
            let debug = args.iter().any(|a| a == "-g" || a == "--debug");
            let compiled = if linux {
                if debug {
                    x64_pe::compile_to_elf_debug(&program, file)
                } else {
                    x64_pe::compile_to_elf(&program)
                }
            } else if debug {
                x64_pe::compile_to_pe_debug(&program, file)
            } else {
                x64_pe::compile_to_pe(&program)
            };
            match compiled {
                Ok(bytes) => {
                    if let Err(e) = fs::write(&out_path, &bytes) {
                        eprintln!("Erreur écriture `{}`: {}", out_path, e);
                        process::exit(1);
                    }
                    if linux {
                        // Sur un hôte Unix, rendre le binaire ELF directement exécutable.
                        #[cfg(unix)]
                        {
                            use std::os::unix::fs::PermissionsExt;
                            let _ = fs::set_permissions(
                                &out_path,
                                fs::Permissions::from_mode(0o755),
                            );
                        }
                        println!(
                            "Compilé en natif x86-64 ELF (Linux) : {} ({} octets, 0 dépendance libc{})",
                            out_path,
                            bytes.len(),
                            if debug { ", symboles DWARF" } else { "" }
                        );
                    } else {
                        println!(
                            "Compilé en natif x86-64 PE32+ : {} ({} octets, 0 dépendance CRT{})",
                            out_path,
                            bytes.len(),
                            if debug { ", symboles COFF" } else { "" }
                        );
                    }
                }
                Err(e) => {
                    eprintln!("Erreur backend natif x86-64: {}", e);
                    process::exit(1);
                }
            }
        }
        "test" => {
            run_tests(&program, file);
        }
        "doc" => {
            run_doc(&program, file, &args);
        }
        _ => {
            print_usage();
            process::exit(1);
        }
    }
}

// ============================================================ `kora doc`
// Documentation generee depuis l'AST : fonctions, types, enums, constantes, extern "C".
// Les docstrings sont les commentaires `#` consecutifs situes juste au-dessus de la
// declaration (convention identique a la plupart des langages a indentation).

struct DocParam {
    name: String,
    ty: String,
    is_mut: bool,
}

struct DocItem {
    /// Ancre HTML (nom qualifie avec `.` remplace par `-`).
    id: String,
    /// Signature affichee, par ex. `pub square(x: i64) -> i64 !io`.
    signature: String,
    doc: Vec<String>,
    params: Vec<DocParam>,
    preconditions: Vec<String>,
    effects: String,
    /// Champs d'une structure (`nom: type`) ou variantes d'un enum (`Nom(T1, T2)`).
    members: Vec<String>,
    /// Bibliotheque d'une fonction `extern "C"` (`None` = bibliotheque par defaut).
    lib: Option<String>,
}

/// Lignes de commentaires `#` consecutives juste au-dessus de la ligne `decl_line`
/// (1-based). Le `#` et un espace eventuel sont retires.
fn doc_comment_lines(src: &str, decl_line: usize) -> Vec<String> {
    let lines: Vec<&str> = src.lines().collect();
    let mut out: Vec<String> = Vec::new();
    let mut i = decl_line.saturating_sub(1);
    while i > 0 {
        i -= 1;
        let l = lines.get(i).copied().unwrap_or("").trim();
        if let Some(rest) = l.strip_prefix('#') {
            out.push(rest.strip_prefix(' ').unwrap_or(rest).trim_end().to_string());
        } else {
            break;
        }
    }
    out.reverse();
    out
}

fn doc_slug(name: &str) -> String {
    name.chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect()
}

fn doc_effects(effects: &[ast::Effect]) -> String {
    if effects.is_empty() {
        "aucun".to_string()
    } else {
        effects
            .iter()
            .map(|e| format!("!{}", e.as_str()))
            .collect::<Vec<String>>()
            .join(" ")
    }
}

fn doc_fn_signature(f: &ast::FnDef) -> String {
    let mut sig = String::new();
    if f.is_pub {
        sig.push_str("pub ");
    }
    sig.push_str(&f.name);
    if !f.type_params.is_empty() {
        sig.push_str(&format!("[{}]", f.type_params.join(", ")));
    }
    let ps: Vec<String> = f
        .params
        .iter()
        .map(|p| {
            format!(
                "{}{}: {}",
                if p.is_mut { "mut " } else { "" },
                p.name,
                p.ty.to_kora()
            )
        })
        .collect();
    sig.push_str(&format!("({})", ps.join(", ")));
    if !matches!(f.ret_ty, ast::Type::Unit) {
        sig.push_str(&format!(" -> {}", f.ret_ty.to_kora()));
    }
    for e in &f.effects {
        sig.push_str(&format!(" !{}", e.as_str()));
    }
    sig
}

/// Construit le modele documentaire a partir de l'AST et du source.
fn doc_items(program: &ast::Program, src: &str) -> (Vec<DocItem>, Vec<DocItem>, Vec<DocItem>, Vec<DocItem>, Vec<DocItem>) {
    let mut fns: Vec<DocItem> = Vec::new();
    for f in &program.functions {
        let params: Vec<DocParam> = f
            .params
            .iter()
            .map(|p| DocParam {
                name: p.name.clone(),
                ty: p.ty.to_kora(),
                is_mut: p.is_mut,
            })
            .collect();
        fns.push(DocItem {
            id: "fn-".to_string() + &doc_slug(&f.name),
            signature: doc_fn_signature(f),
            doc: doc_comment_lines(src, f.span.line),
            params,
            preconditions: f.requires.iter().map(fmt::fmt_expr).collect(),
            effects: doc_effects(&f.effects),
            members: Vec::new(),
            lib: None,
        });
    }

    let mut types: Vec<DocItem> = Vec::new();
    for s in &program.structs {
        types.push(DocItem {
            id: "type-".to_string() + &doc_slug(&s.name),
            signature: format!("{}{}", if s.is_pub { "pub " } else { "" }, s.name),
            doc: doc_comment_lines(src, s.span.line),
            params: Vec::new(),
            preconditions: Vec::new(),
            effects: String::new(),
            members: s
                .fields
                .iter()
                .map(|fd| format!("{}: {}", fd.name, fd.ty.to_kora()))
                .collect(),
            lib: None,
        });
    }

    let mut enums: Vec<DocItem> = Vec::new();
    for e in &program.enums {
        enums.push(DocItem {
            id: "enum-".to_string() + &doc_slug(&e.name),
            signature: format!("enum {}", e.name),
            doc: doc_comment_lines(src, e.span.line),
            params: Vec::new(),
            preconditions: Vec::new(),
            effects: String::new(),
            members: e
                .variants
                .iter()
                .map(|v| {
                    if v.fields.is_empty() {
                        v.name.clone()
                    } else {
                        format!(
                            "{}({})",
                            v.name,
                            v.fields.iter().map(|t| t.to_kora()).collect::<Vec<String>>().join(", ")
                        )
                    }
                })
                .collect(),
            lib: None,
        });
    }

    let mut consts: Vec<DocItem> = Vec::new();
    for c in &program.consts {
        let mut sig = format!("const {}", c.name);
        if let Some(t) = &c.ty {
            sig.push_str(&format!(": {}", t.to_kora()));
        }
        sig.push_str(&format!(" = {}", fmt::fmt_expr(&c.value)));
        consts.push(DocItem {
            id: "const-".to_string() + &doc_slug(&c.name),
            signature: sig,
            doc: doc_comment_lines(src, c.span.line),
            params: Vec::new(),
            preconditions: Vec::new(),
            effects: String::new(),
            members: Vec::new(),
            lib: None,
        });
    }

    let mut externs: Vec<DocItem> = Vec::new();
    for x in &program.externs {
        let ps: Vec<String> = x
            .params
            .iter()
            .map(|p| format!("{}: {}", p.name, p.ty.to_kora()))
            .collect();
        let mut sig = format!("extern \"C\" {}({})", x.name, ps.join(", "));
        if !matches!(x.ret_ty, ast::Type::Unit) {
            sig.push_str(&format!(" -> {}", x.ret_ty.to_kora()));
        }
        externs.push(DocItem {
            id: "extern-".to_string() + &doc_slug(&x.name),
            signature: sig,
            doc: doc_comment_lines(src, x.span.line),
            params: Vec::new(),
            preconditions: Vec::new(),
            effects: "!ffi".to_string(),
            members: Vec::new(),
            lib: x.lib.clone(),
        });
    }

    (fns, types, enums, consts, externs)
}

/// Nom de fichier seul (sans repertoire) pour le titre de la documentation.
fn doc_title(file: &str) -> String {
    std::path::Path::new(file)
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| file.to_string())
}

fn doc_markdown(program: &ast::Program, file: &str, src: &str) -> String {
    let (fns, types, enums, consts, externs) = doc_items(program, src);
    let mut out = String::new();
    out.push_str(&format!("# Documentation de `{}`\n\n", doc_title(file)));
    out.push_str("_Genere par `kora doc` (lecture de l'AST, sans execution)._\n");

    let sections: Vec<(&str, &Vec<DocItem>)> = vec![
        ("Fonctions", &fns),
        ("Types", &types),
        ("Enums", &enums),
        ("Constantes", &consts),
        ("Fonctions externes (`extern \"C\"`)", &externs),
    ];
    for (title, items) in &sections {
        if items.is_empty() {
            continue;
        }
        out.push_str(&format!("\n## {}\n", title));
        for it in items.iter() {
            out.push_str(&format!("\n### `{}`\n", it.signature));
            if !it.doc.is_empty() {
                out.push_str(&format!("\n{}\n", it.doc.join("\n")));
            }
            if !it.members.is_empty() {
                out.push_str("\n- **Membres** :\n");
                for m in &it.members {
                    out.push_str(&format!("  - `{}`\n", m));
                }
            }
            if !it.params.is_empty() {
                out.push_str("\n- **Parametres** :\n");
                for p in &it.params {
                    out.push_str(&format!(
                        "  - `{}` : `{}`{}\n",
                        p.name,
                        p.ty,
                        if p.is_mut { " (`mut`)" } else { "" }
                    ));
                }
            }
            if !it.effects.is_empty() {
                if it.effects == "aucun" {
                    out.push_str("\n- **Effets** : aucun\n");
                } else {
                    out.push_str(&format!("\n- **Effets** : `{}`\n", it.effects));
                }
            }
            if !it.preconditions.is_empty() {
                out.push_str("\n- **Preconditions** :\n");
                for c in &it.preconditions {
                    out.push_str(&format!("  - `{}`\n", c));
                }
            }
            if let Some(lib) = &it.lib {
                out.push_str(&format!("\n- **Bibliotheque** : `{}`\n", lib));
            }
        }
    }
    out
}

fn html_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(c),
        }
    }
    out
}

fn doc_html_card(it: &DocItem) -> String {
    let mut h = String::new();
    h.push_str(&format!(
        "<article class=\"item\" id=\"{}\">\n<h3><code>{}</code></h3>\n",
        html_escape(&it.id),
        html_escape(&it.signature)
    ));
    if !it.doc.is_empty() {
        let mut paras: Vec<String> = Vec::new();
        let mut cur: Vec<&str> = Vec::new();
        for l in &it.doc {
            if l.trim().is_empty() {
                if !cur.is_empty() {
                    paras.push(cur.join("\n"));
                    cur.clear();
                }
            } else {
                cur.push(l.as_str());
            }
        }
        if !cur.is_empty() {
            paras.push(cur.join("\n"));
        }
        for p in paras {
            h.push_str(&format!("<p class=\"doc\">{}</p>\n", html_escape(&p)));
        }
    }
    if !it.members.is_empty() {
        h.push_str("<ul class=\"members\">\n");
        for m in &it.members {
            h.push_str(&format!("<li><code>{}</code></li>\n", html_escape(m)));
        }
        h.push_str("</ul>\n");
    }
    if !it.params.is_empty() || !it.preconditions.is_empty() || !it.effects.is_empty() || it.lib.is_some() {
        h.push_str("<dl class=\"meta\">\n");
        if !it.params.is_empty() {
            let ps: Vec<String> = it
                .params
                .iter()
                .map(|p| {
                    format!(
                        "<code>{}</code> : <code>{}</code>{}",
                        html_escape(&p.name),
                        html_escape(&p.ty),
                        if p.is_mut { " <span class=\"badge\">mut</span>" } else { "" }
                    )
                })
                .collect();
            h.push_str(&format!("<dt>Param&egrave;tres</dt><dd>{}</dd>\n", ps.join(", ")));
        }
        if !it.effects.is_empty() {
            let e = if it.effects == "aucun" {
                "aucun".to_string()
            } else {
                format!("<code>{}</code>", html_escape(&it.effects))
            };
            h.push_str(&format!("<dt>Effets</dt><dd>{}</dd>\n", e));
        }
        if !it.preconditions.is_empty() {
            let cs: Vec<String> = it
                .preconditions
                .iter()
                .map(|c| format!("<code>{}</code>", html_escape(c)))
                .collect();
            h.push_str(&format!("<dt>Pr&eacute;conditions</dt><dd>{}</dd>\n", cs.join(", ")));
        }
        if let Some(lib) = &it.lib {
            h.push_str(&format!("<dt>Biblioth&egrave;que</dt><dd><code>{}</code></dd>\n", html_escape(lib)));
        }
        h.push_str("</dl>\n");
    }
    h.push_str("</article>\n");
    h
}

fn doc_html(program: &ast::Program, file: &str, src: &str) -> String {
    let (fns, types, enums, consts, externs) = doc_items(program, src);
    let mut h = String::new();
    h.push_str("<!DOCTYPE html>\n<html lang=\"fr\">\n<head>\n<meta charset=\"utf-8\">\n");
    h.push_str("<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n");
    h.push_str(&format!("<title>Kora - Documentation de {}</title>\n", html_escape(&doc_title(file))));
    h.push_str(
        "<style>\n\
:root{color-scheme:light dark;--bg:#f7f7f5;--fg:#1d1d1f;--muted:#5f6368;--card:#ffffff;--line:#e2e2df;--accent:#1f5fbf;--code:#f0f0ee}\n\
@media (prefers-color-scheme:dark){:root{--bg:#17181a;--fg:#e8e8e6;--muted:#9aa0a6;--card:#1f2124;--line:#2f3236;--accent:#7aa7ff;--code:#26292d}}\n\
*{box-sizing:border-box}\n\
body{margin:0;background:var(--bg);color:var(--fg);font:15px/1.55 system-ui,-apple-system,\"Segoe UI\",Roboto,sans-serif}\n\
header,main{max-width:860px;margin:0 auto;padding:0 18px}\n\
header{padding-top:28px;padding-bottom:6px}\n\
h1{font-size:1.5rem;margin:0 0 4px}\n\
h1 code{font-size:1.1em}\n\
.meta-line{color:var(--muted);margin:0 0 8px}\n\
nav{display:flex;flex-wrap:wrap;gap:6px 14px;margin:10px 0 4px}\n\
nav a{color:var(--accent);text-decoration:none;font-size:.92rem}\n\
nav a:hover{text-decoration:underline}\n\
h2{font-size:1.15rem;margin:28px 0 10px;padding-bottom:4px;border-bottom:1px solid var(--line)}\n\
.item{background:var(--card);border:1px solid var(--line);border-radius:8px;padding:12px 14px;margin:10px 0}\n\
.item h3{font-size:.98rem;margin:0 0 6px;font-weight:600;overflow-wrap:anywhere}\n\
code{font:.92em ui-monospace,SFMono-Regular,Consolas,\"Liberation Mono\",monospace;background:var(--code);padding:1px 4px;border-radius:4px;overflow-wrap:anywhere}\n\
.item h3 code{background:none;padding:0;font-weight:600}\n\
.doc{margin:4px 0 8px;white-space:pre-wrap;overflow-wrap:anywhere}\n\
.members{margin:4px 0 8px;padding-left:18px}\n\
.members li{margin:2px 0}\n\
dl.meta{display:grid;grid-template-columns:max-content 1fr;gap:3px 12px;margin:6px 0 0;font-size:.92rem}\n\
dl.meta dt{color:var(--muted)}\n\
dl.meta dd{margin:0;overflow-wrap:anywhere}\n\
.badge{display:inline-block;margin-left:8px;padding:0 6px;border-radius:10px;background:var(--code);color:var(--muted);font-size:.75em;font-weight:600;vertical-align:middle}\n\
@media (max-width:520px){dl.meta{grid-template-columns:1fr}dl.meta dt{margin-top:4px}}\n\
</style>\n</head>\n<body>\n",
    );
    h.push_str(&format!(
        "<header>\n<h1>Documentation de <code>{}</code></h1>\n<p class=\"meta-line\">Kora &middot; generee par <code>kora doc</code> : {} fonction(s), {} type(s), {} enum(s), {} constante(s), {} fonction(s) externe(s).</p>\n",
        html_escape(&doc_title(file)),
        fns.len(),
        types.len(),
        enums.len(),
        consts.len(),
        externs.len()
    ));
    let sections: Vec<(&str, &str, &Vec<DocItem>)> = vec![
        ("fonctions", "Fonctions", &fns),
        ("types", "Types", &types),
        ("enums", "Enums", &enums),
        ("constantes", "Constantes", &consts),
        ("externs", "Fonctions externes (extern \"C\")", &externs),
    ];
    let mut nav = String::new();
    for (sid, title, items) in &sections {
        if !items.is_empty() {
            nav.push_str(&format!("<a href=\"#{}\">{}</a>", sid, html_escape(title)));
        }
    }
    if !nav.is_empty() {
        h.push_str(&format!("<nav>{}</nav>\n", nav));
    }
    h.push_str("</header>\n<main>\n");
    for (sid, title, items) in &sections {
        if items.is_empty() {
            continue;
        }
        h.push_str(&format!("<section id=\"{}\">\n<h2>{}</h2>\n", sid, html_escape(title)));
        for it in items.iter() {
            h.push_str(&doc_html_card(it));
        }
        h.push_str("</section>\n");
    }
    h.push_str("</main>\n</body>\n</html>\n");
    h
}

/// `kora doc <fichier.kora> [--html] [-o sortie]` : documentation Markdown (par defaut) ou
/// HTML autonome (une seule page, CSS embarquee) sur stdout, ou dans le fichier `-o`.
fn run_doc(program: &ast::Program, file: &str, args: &[String]) {
    let src = match fs::read_to_string(file) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("Erreur lecture `{}`: {}", file, e);
            process::exit(1);
        }
    };
    let html = args.iter().any(|a| a == "--html");
    let out_path: Option<String> = args
        .iter()
        .position(|a| a == "-o")
        .and_then(|i| args.get(i + 1).cloned());
    let out = if html {
        doc_html(program, file, &src)
    } else {
        doc_markdown(program, file, &src)
    };
    match out_path {
        Some(p) => {
            if let Err(e) = fs::write(&p, out.as_bytes()) {
                eprintln!("Erreur ecriture `{}`: {}", p, e);
                process::exit(1);
            }
            println!(
                "Documentation {} ecrite : {} ({} lignes)",
                if html { "HTML" } else { "Markdown" },
                p,
                out.lines().count()
            );
        }
        None => print!("{}", out),
    }
}

/// `kora test <file.kora>` : execute chaque fonction `test_*` sans parametre dans une VM
/// isolee (fraiche pour chaque test). La sortie `print` d'un test est capturee et n'est
/// affichee qu'en cas d'echec (indentation de 4 espaces). Un test reussit s'il se termine
/// normalement ; `requires` faux ou panic -> FAIL avec le message `Kora panic: ...`.
/// Code de retour : 0 si tous les tests passent, 1 sinon (echec, aucun test, erreur sema).
fn run_tests(program: &ast::Program, file: &str) {
    use std::io::Write;

    let report = sema::check(program);
    if report.has_errors() {
        for d in report.diagnostics.iter().filter(|d| d.severity == "error") {
            eprintln!(
                "{}:{}:{}: [{} {}] {}",
                file, d.span.line, d.span.col, d.severity, d.code, d.message
            );
        }
        process::exit(1);
    }

    let tests: Vec<&ast::FnDef> = program
        .functions
        .iter()
        .filter(|f| f.name.starts_with("test_"))
        .collect();
    if tests.is_empty() {
        eprintln!(
            "Kora test {}: aucun test (fonctions `test_*` sans parametre)",
            file
        );
        process::exit(1);
    }

    let mut passed = 0usize;
    let mut failed = 0usize;
    for f in &tests {
        if !f.params.is_empty() {
            failed += 1;
            println!(
                "FAIL {}  (un test `test_*` ne prend pas de parametre)",
                f.name
            );
            continue;
        }
        let name = f.name.clone();
        let (res, out) = std::thread::scope(|scope| {
            match std::thread::Builder::new()
                .name("kora-test".to_string())
                .stack_size(64 * 1024 * 1024)
                .spawn_scoped(scope, || {
                    let mut vm = vm::Vm::with_cli_args(program, vec![file.to_string()]);
                    vm.begin_capture();
                    let r = vm.run_named(&name).map(|_| ());
                    (r, vm.end_capture())
                }) {
                Ok(handle) => handle.join().unwrap_or_else(|_| {
                    (
                        Err("débordement de pile (recursion trop profonde)".to_string()),
                        String::new(),
                    )
                }),
                Err(e) => (
                    Err(format!("impossible de démarrer la VM: {}", e)),
                    String::new(),
                ),
            }
        });
        match res {
            Ok(()) => {
                passed += 1;
                println!("PASS {}", f.name);
            }
            Err(e) => {
                failed += 1;
                let msg = match vm::panic_message(&e) {
                    Some(m) => format!("Kora panic: {}", m),
                    None => format!("Erreur d'exécution: {}", e),
                };
                println!("FAIL {}  ({})", f.name, msg);
                for line in out.lines() {
                    println!("    {}", line);
                }
            }
        }
    }
    println!();
    println!("Kora test {}: {} PASS, {} FAIL", file, passed, failed);
    let _ = std::io::stdout().flush();
    if failed > 0 {
        process::exit(1);
    }
}

fn ast_to_json(program: &ast::Program, file: &str) -> String {
    let mut out = String::new();
    out.push_str("{\n");
    out.push_str(&format!("  \"file\": {},\n", json::escape_json(file)));
    out.push_str("  \"types\": [");
    for (i, s) in program.structs.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        let fields: Vec<String> = s
            .fields
            .iter()
            .map(|f| format!("{{\"name\": {}, \"type\": {}}}", json::escape_json(&f.name), json::escape_json(&f.ty.to_kora())))
            .collect();
        out.push_str(&format!(
            "{{\"name\": {}, \"layout\": \"SoA\", \"fields\": [{}]}}",
            json::escape_json(&s.name),
            fields.join(", ")
        ));
    }
    out.push_str("],\n");
    out.push_str("  \"functions\": [");
    for (i, f) in program.functions.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        let params: Vec<String> = f
            .params
            .iter()
            .map(|p| {
                format!(
                    "{{\"name\": {}, \"type\": {}, \"mut\": {}}}",
                    json::escape_json(&p.name),
                    json::escape_json(&p.ty.to_kora()),
                    if p.is_mut { "true" } else { "false" }
                )
            })
            .collect();
        let effs: Vec<String> = f
            .effects
            .iter()
            .map(|e| json::escape_json(e.as_str()))
            .collect();
        out.push_str(&format!(
            "{{\"name\": {}, \"params\": [{}], \"return\": {}, \"effects\": [{}], \"stmts\": {}}}",
            json::escape_json(&f.name),
            params.join(", "),
            json::escape_json(&f.ret_ty.to_kora()),
            effs.join(", "),
            f.body.len()
        ));
    }
    out.push_str("]\n}");
    out
}

fn print_usage() {
    eprintln!("Usage:");
    eprintln!("  kora explain <E0xxx>              Explique un code d'erreur (ex. E0307, E0315)");
    eprintln!("  kora check <file.kora> [--json]   Vérifie types, effets et coût mémoire");
    eprintln!("  kora cost  <file.kora> [--json]   Analyse boucles vectorisables et allocations");
    eprintln!("  kora ast   <file.kora> [--json]   Exporte la structure AST en JSON (pour IA)");
    eprintln!("  kora fmt   <file.kora>            Formate en syntaxe canonique");
    eprintln!("  kora lsp                          Lance le serveur LSP (JSON-RPC sur stdin/stdout)");
    eprintln!("  kora run   <file.kora>            Exécute via la VM Kora");
    eprintln!("  kora test  <file.kora>            Exécute les fonctions `test_*` en VM (PASS/FAIL)");
    eprintln!("  kora doc   <file.kora> [--html] [-o sortie]  Documentation Markdown ou HTML autonome (docstrings = commentaires `#` au-dessus des déclarations)");
    eprintln!("  kora build <file.kora> -o out.exe Compile en exécutable natif (PE32+ par défaut sur Windows)");
    eprintln!("  kora build <file.kora> --target linux -o out   Compile en exécutable natif Linux x86-64 (ELF64, zéro libc)");
    eprintln!("  kora build <file.kora> --target windows -o out.exe  Force la cible Windows (PE32+, zéro CRT)");
    eprintln!("  kora build -g <file.kora> -o out  Ajoute les symboles de debug (COFF pour PE32+, DWARF v4 + .symtab pour ELF64)");
}
