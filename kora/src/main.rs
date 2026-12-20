mod ast;
mod elf_linux;
mod fmt;
mod json;
mod lexer;
mod parser;
mod sema;
mod vm;
mod x64_pe;

use std::env;
use std::fs;
use std::process;

fn main() {
    let args: Vec<String> = env::args().collect();
    if args.len() < 3 {
        print_usage();
        process::exit(1);
    }

    let cmd = args[1].as_str();
    let file = &args[2];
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
                eprintln!("{}:{}:{}: {}", file, e.span.line, e.span.col, e.message);
            }
            process::exit(1);
        }
    };

    let mut parser = parser::Parser::new(tokens);
    let program = match parser.parse_program() {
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
                eprintln!("{}:{}:{}: {}", file, e.span.line, e.span.col, e.message);
            }
            process::exit(1);
        }
    };

    match cmd {
        "check" | "cost" => {
            let report = sema::check(&program);
            if json_mode {
                println!("{}", report.to_json(file));
            } else {
                for d in &report.diagnostics {
                    eprintln!(
                        "{}:{}:{}: [{} {}] {}",
                        file, d.span.line, d.span.col, d.severity, d.code, d.message
                    );
                    if let Some(ref h) = d.hint {
                        eprintln!("    aide: {}", h);
                    }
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
            let result = std::thread::scope(|scope| {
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
            });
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

            let compiled = if linux {
                x64_pe::compile_to_elf(&program)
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
                            "Compilé en natif x86-64 ELF (Linux) : {} ({} octets, 0 dépendance libc)",
                            out_path,
                            bytes.len()
                        );
                    } else {
                        println!(
                            "Compilé en natif x86-64 PE32+ : {} ({} octets, 0 dépendance CRT)",
                            out_path,
                            bytes.len()
                        );
                    }
                }
                Err(e) => {
                    eprintln!("Erreur backend natif x86-64: {}", e);
                    process::exit(1);
                }
            }
        }
        _ => {
            print_usage();
            process::exit(1);
        }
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
    eprintln!("  kora check <file.kora> [--json]   Vérifie types, effets et coût mémoire");
    eprintln!("  kora cost  <file.kora> [--json]   Analyse boucles vectorisables et allocations");
    eprintln!("  kora ast   <file.kora> [--json]   Exporte la structure AST en JSON (pour IA)");
    eprintln!("  kora fmt   <file.kora>            Formate en syntaxe canonique");
    eprintln!("  kora run   <file.kora>            Exécute via la VM Kora");
    eprintln!("  kora build <file.kora> -o out.exe Compile en exécutable natif (PE32+ par défaut sur Windows)");
    eprintln!("  kora build <file.kora> --target linux -o out   Compile en exécutable natif Linux x86-64 (ELF64, zéro libc)");
    eprintln!("  kora build <file.kora> --target windows -o out.exe  Force la cible Windows (PE32+, zéro CRT)");
}
