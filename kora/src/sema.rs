use std::collections::{HashMap, HashSet};

use crate::ast::*;
use crate::json::escape_json;

#[derive(Debug, Clone)]
pub struct Diagnostic {
    pub code: &'static str,
    pub severity: &'static str,
    pub span: Span,
    pub message: String,
    pub hint: Option<String>,
    pub patch_line: Option<usize>,
    pub patch_with: Option<String>,
}

#[derive(Debug, Clone)]
pub struct CostStats {
    pub pure_functions: usize,
    pub io_functions: usize,
    pub alloc_functions: usize,
    pub soa_tables: usize,
    pub auto_vectorizable_loops: usize,
    pub heap_allocs_in_loops: usize,
}

#[derive(Debug, Clone)]
pub struct CheckReport {
    pub diagnostics: Vec<Diagnostic>,
    pub stats: CostStats,
}

impl CheckReport {
    pub fn has_errors(&self) -> bool {
        self.diagnostics.iter().any(|d| d.severity == "error")
    }

    pub fn to_json(&self, file: &str) -> String {
        let mut out = String::new();
        out.push_str("{\n");
        out.push_str(&format!("  \"ok\": {},\n", if self.has_errors() { "false" } else { "true" }));
        out.push_str(&format!("  \"file\": {},\n", escape_json(file)));
        out.push_str("  \"diagnostics\": [");
        for (i, d) in self.diagnostics.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str("\n    {");
            out.push_str(&format!("\"code\": {}, ", escape_json(d.code)));
            out.push_str(&format!("\"severity\": {}, ", escape_json(d.severity)));
            out.push_str(&format!(
                "\"span\": {{\"line\": {}, \"col\": {}, \"end_col\": {}}}, ",
                d.span.line, d.span.col, d.span.end_col
            ));
            out.push_str(&format!("\"message\": {}", escape_json(&d.message)));
            if let Some(ref hint) = d.hint {
                out.push_str(&format!(", \"hint\": {}", escape_json(hint)));
            }
            if let (Some(line), Some(ref with)) = (d.patch_line, &d.patch_with) {
                out.push_str(&format!(
                    ", \"patch\": {{\"line\": {}, \"append\": {}}}",
                    line,
                    escape_json(with)
                ));
            }
            out.push('}');
        }
        if !self.diagnostics.is_empty() {
            out.push_str("\n  ");
        }
        out.push_str("],\n");
        out.push_str("  \"stats\": {\n");
        out.push_str(&format!("    \"pure_functions\": {},\n", self.stats.pure_functions));
        out.push_str(&format!("    \"io_functions\": {},\n", self.stats.io_functions));
        out.push_str(&format!("    \"alloc_functions\": {},\n", self.stats.alloc_functions));
        out.push_str(&format!("    \"soa_tables\": {},\n", self.stats.soa_tables));
        out.push_str(&format!(
            "    \"auto_vectorizable_loops\": {},\n",
            self.stats.auto_vectorizable_loops
        ));
        out.push_str(&format!(
            "    \"heap_allocs_in_loops\": {}\n",
            self.stats.heap_allocs_in_loops
        ));
        out.push_str("  }\n");
        out.push('}');
        out
    }
}

struct FnSig {
    params: Vec<(String, Type, bool)>,
    ret_ty: Type,
    effects: HashSet<Effect>,
}

/// Un type attendu accepte-t-il une valeur du type fourni ?
/// Les types `?` (inconnus) sont toujours compatibles. Seul l'élargissement
/// numérique implicite `i64 -> f32/f64` (et `f32 <-> f64`) est accepté, sur les
/// deux backends ; `f64 -> i64` exige un cast explicite `... as i64`.
fn type_compatible(expected: &Type, actual: &Type) -> bool {
    if matches!(expected, Type::Unknown) || matches!(actual, Type::Unknown) {
        return true;
    }
    if expected == actual {
        return true;
    }
    expected.is_float() && actual.is_numeric()
}

/// Type produit par une opération arithmétique entre deux types numériques.
fn arith_result(lt: &Type, rt: &Type) -> Type {
    if *lt == Type::F64 || *rt == Type::F64 {
        Type::F64
    } else if *lt == Type::F32 || *rt == Type::F32 {
        Type::F32
    } else {
        lt.clone()
    }
}

pub fn check(program: &Program) -> CheckReport {
    let mut diagnostics = Vec::new();
    let mut stats = CostStats {
        pure_functions: 0,
        io_functions: 0,
        alloc_functions: 0,
        soa_tables: program.structs.len(),
        auto_vectorizable_loops: 0,
        heap_allocs_in_loops: 0,
    };

    let mut structs: HashMap<String, &StructDef> = HashMap::new();
    for s in &program.structs {
        if structs.contains_key(&s.name) {
            diagnostics.push(Diagnostic {
                code: "E0101",
                severity: "error",
                span: s.span,
                message: format!("Type `{}` déjà défini", s.name),
                hint: Some("Renommez ou supprimez la définition dupliquée.".to_string()),
                patch_line: None,
                patch_with: None,
            });
        } else {
            structs.insert(s.name.clone(), s);
        }
    }


    let mut enums: HashMap<String, &EnumDef> = HashMap::new();
    for e in &program.enums {
        if structs.contains_key(&e.name) || enums.contains_key(&e.name) {
            diagnostics.push(Diagnostic {
                code: "E0101",
                severity: "error",
                span: e.span,
                message: format!("Type `{}` déjà défini", e.name),
                hint: Some("Renommez ou supprimez la définition dupliquée.".to_string()),
                patch_line: None,
                patch_with: None,
            });
        } else {
            enums.insert(e.name.clone(), e);
        }
    }
    // Collect function signatures + builtins
    let mut fns: HashMap<String, FnSig> = HashMap::new();
    fns.insert(
        "print".to_string(),
        FnSig {
            params: vec![("value".to_string(), Type::Unknown, false)],
            ret_ty: Type::Unit,
            effects: HashSet::from([Effect::Io]),
        },
    );
    fns.insert(
        "clock_ms".to_string(),
        FnSig {
            params: vec![],
            ret_ty: Type::F64,
            effects: HashSet::from([Effect::Io]),
        },
    );
    fns.insert(
        "abs".to_string(),
        FnSig {
            params: vec![("x".to_string(), Type::Unknown, false)],
            ret_ty: Type::Unknown,
            effects: HashSet::new(),
        },
    );
    fns.insert(
        "sqrt".to_string(),
        FnSig {
            params: vec![("x".to_string(), Type::F64, false)],
            ret_ty: Type::F64,
            effects: HashSet::new(),
        },
    );
    fns.insert(
        "len".to_string(),
        FnSig {
            params: vec![("x".to_string(), Type::Unknown, false)],
            ret_ty: Type::I64,
            effects: HashSet::new(),
        },
    );
    fns.insert(
        "now_ms".to_string(),
        FnSig {
            params: vec![],
            ret_ty: Type::I64,
            effects: HashSet::from([Effect::Io]),
        },
    );
    fns.insert(
        "sleep_ms".to_string(),
        FnSig {
            params: vec![("ms".to_string(), Type::I64, false)],
            ret_ty: Type::Unit,
            effects: HashSet::from([Effect::Io]),
        },
    );
    fns.insert(
        "arg_count".to_string(),
        FnSig {
            params: vec![],
            ret_ty: Type::I64,
            effects: HashSet::from([Effect::Io]),
        },
    );
    fns.insert(
        "arg_int".to_string(),
        FnSig {
            params: vec![("index".to_string(), Type::I64, false)],
            ret_ty: Type::I64,
            effects: HashSet::from([Effect::Io]),
        },
    );
    fns.insert(
        "arg_str".to_string(),
        FnSig {
            params: vec![("index".to_string(), Type::I64, false)],
            ret_ty: Type::Str,
            effects: HashSet::from([Effect::Io]),
        },
    );
    fns.insert(
        "read_file".to_string(),
        FnSig {
            params: vec![("path".to_string(), Type::Str, false)],
            ret_ty: Type::Str,
            effects: HashSet::from([Effect::Io]),
        },
    );
    fns.insert(
        "write_file".to_string(),
        FnSig {
            params: vec![
                ("path".to_string(), Type::Str, false),
                ("content".to_string(), Type::Str, false),
            ],
            ret_ty: Type::I64,
            effects: HashSet::from([Effect::Io]),
        },
    );
    fns.insert(
        "file_exists".to_string(),
        FnSig {
            params: vec![("path".to_string(), Type::Str, false)],
            ret_ty: Type::Bool,
            effects: HashSet::from([Effect::Io]),
        },
    );
    fns.insert(
        "delete_file".to_string(),
        FnSig {
            params: vec![("path".to_string(), Type::Str, false)],
            ret_ty: Type::Bool,
            effects: HashSet::from([Effect::Io]),
        },
    );
    fns.insert(
        "env_get".to_string(),
        FnSig {
            params: vec![("name".to_string(), Type::Str, false)],
            ret_ty: Type::Str,
            effects: HashSet::from([Effect::Io]),
        },
    );
    fns.insert(
        "input".to_string(),
        FnSig {
            params: vec![],
            ret_ty: Type::Str,
            effects: HashSet::from([Effect::Io]),
        },
    );
    fns.insert(
        "abs_f64".to_string(),
        FnSig {
            params: vec![("x".to_string(), Type::F64, false)],
            ret_ty: Type::F64,
            effects: HashSet::new(),
        },
    );
    fns.insert(
        "floor".to_string(),
        FnSig {
            params: vec![("x".to_string(), Type::F64, false)],
            ret_ty: Type::F64,
            effects: HashSet::new(),
        },
    );
    fns.insert(
        "ceil".to_string(),
        FnSig {
            params: vec![("x".to_string(), Type::F64, false)],
            ret_ty: Type::F64,
            effects: HashSet::new(),
        },
    );
    fns.insert(
        "round".to_string(),
        FnSig {
            params: vec![("x".to_string(), Type::F64, false)],
            ret_ty: Type::F64,
            effects: HashSet::new(),
        },
    );
    fns.insert(
        "sin".to_string(),
        FnSig {
            params: vec![("x".to_string(), Type::F64, false)],
            ret_ty: Type::F64,
            effects: HashSet::new(),
        },
    );
    fns.insert(
        "cos".to_string(),
        FnSig {
            params: vec![("x".to_string(), Type::F64, false)],
            ret_ty: Type::F64,
            effects: HashSet::new(),
        },
    );
    fns.insert(
        "exp".to_string(),
        FnSig {
            params: vec![("x".to_string(), Type::F64, false)],
            ret_ty: Type::F64,
            effects: HashSet::new(),
        },
    );
    fns.insert(
        "ln".to_string(),
        FnSig {
            params: vec![("x".to_string(), Type::F64, false)],
            ret_ty: Type::F64,
            effects: HashSet::new(),
        },
    );
    fns.insert(
        "pow".to_string(),
        FnSig {
            params: vec![
                ("x".to_string(), Type::F64, false),
                ("y".to_string(), Type::F64, false),
            ],
            ret_ty: Type::F64,
            effects: HashSet::new(),
        },
    );
    fns.insert(
        "str_len".to_string(),
        FnSig {
            params: vec![("s".to_string(), Type::Str, false)],
            ret_ty: Type::I64,
            effects: HashSet::new(),
        },
    );
    fns.insert(
        "str_concat".to_string(),
        FnSig {
            params: vec![
                ("a".to_string(), Type::Str, false),
                ("b".to_string(), Type::Str, false),
            ],
            ret_ty: Type::Str,
            effects: HashSet::new(),
        },
    );
    fns.insert(
        "str_eq".to_string(),
        FnSig {
            params: vec![
                ("a".to_string(), Type::Str, false),
                ("b".to_string(), Type::Str, false),
            ],
            ret_ty: Type::Bool,
            effects: HashSet::new(),
        },
    );
    fns.insert(
        "str_contains".to_string(),
        FnSig {
            params: vec![
                ("haystack".to_string(), Type::Str, false),
                ("needle".to_string(), Type::Str, false),
            ],
            ret_ty: Type::Bool,
            effects: HashSet::new(),
        },
    );
    fns.insert(
        "str_slice".to_string(),
        FnSig {
            params: vec![
                ("s".to_string(), Type::Str, false),
                ("start".to_string(), Type::I64, false),
                ("end".to_string(), Type::I64, false),
            ],
            ret_ty: Type::Str,
            effects: HashSet::new(),
        },
    );
    fns.insert(
        "str_to_int".to_string(),
        FnSig {
            params: vec![("s".to_string(), Type::Str, false)],
            ret_ty: Type::I64,
            effects: HashSet::new(),
        },
    );
    fns.insert(
        "int_to_str".to_string(),
        FnSig {
            params: vec![("n".to_string(), Type::I64, false)],
            ret_ty: Type::Str,
            effects: HashSet::new(),
        },
    );
    // --- Stdlib etendue (lot 1, VM uniquement) : chemins, hasard, temps, JSON, formatage ---
    let std1_builtins: [(&str, Vec<Type>, Type, bool); 10] = [
        ("path_join", vec![Type::Str, Type::Str], Type::Str, false),
        ("path_basename", vec![Type::Str], Type::Str, false),
        ("path_dirname", vec![Type::Str], Type::Str, false),
        ("path_ext", vec![Type::Str], Type::Str, false),
        ("random_seed", vec![Type::I64], Type::Unit, false),
        ("random_int", vec![Type::I64, Type::I64], Type::I64, true),
        ("random_f64", vec![], Type::F64, true),
        ("unix_ms", vec![], Type::I64, true),
        ("json_escape", vec![Type::Str], Type::Str, false),
        ("format_f64", vec![Type::F64, Type::I64], Type::Str, false),
    ];
    for (bname, bparams, bret, io) in std1_builtins {
        let params = bparams
            .into_iter()
            .enumerate()
            .map(|(i, t)| (format!("arg{}", i), t, false))
            .collect();
        fns.insert(
            bname.to_string(),
            FnSig {
                params,
                ret_ty: bret,
                effects: if io {
                    HashSet::from([Effect::Io])
                } else {
                    HashSet::new()
                },
            },
        );
    }
    // --- Stdlib etendue (lot 2, VM uniquement) : collections, JSON plat, reseau TCP ---
    // Les collections sont passees en `Unknown` (le type `map`/`set`/`queue` n'existe pas
    // dans le systeme de types) ; les cles sont des `str` pour map/set.
    let std2_builtins: [(&str, Vec<Type>, Type, bool); 26] = [
        ("map_new", vec![], Type::Unknown, false),
        ("map_set", vec![Type::Unknown, Type::Str, Type::Unknown], Type::Unit, false),
        ("map_get", vec![Type::Unknown, Type::Str], Type::Unknown, false),
        ("map_has", vec![Type::Unknown, Type::Str], Type::Bool, false),
        ("map_delete", vec![Type::Unknown, Type::Str], Type::Bool, false),
        ("map_len", vec![Type::Unknown], Type::I64, false),
        ("map_key_at", vec![Type::Unknown, Type::I64], Type::Str, false),
        ("set_new", vec![], Type::Unknown, false),
        ("set_add", vec![Type::Unknown, Type::Str], Type::Bool, false),
        ("set_has", vec![Type::Unknown, Type::Str], Type::Bool, false),
        ("set_remove", vec![Type::Unknown, Type::Str], Type::Bool, false),
        ("set_len", vec![Type::Unknown], Type::I64, false),
        ("set_at", vec![Type::Unknown, Type::I64], Type::Str, false),
        ("queue_new", vec![], Type::Unknown, false),
        ("queue_push", vec![Type::Unknown, Type::Unknown], Type::Unit, false),
        ("queue_pop", vec![Type::Unknown], Type::Unknown, false),
        ("queue_peek", vec![Type::Unknown], Type::Unknown, false),
        ("queue_len", vec![Type::Unknown], Type::I64, false),
        ("json_valid", vec![Type::Str], Type::Bool, false),
        ("json_has", vec![Type::Str, Type::Str], Type::Bool, false),
        ("json_get_str", vec![Type::Str, Type::Str, Type::Bool], Type::Str, false),
        ("json_get_int", vec![Type::Str, Type::Str], Type::I64, false),
        ("net_connect", vec![Type::Str, Type::I64], Type::I64, true),
        ("net_send", vec![Type::I64, Type::Str], Type::I64, true),
        ("net_recv", vec![Type::I64, Type::I64], Type::Str, true),
        ("net_close", vec![Type::I64], Type::Unit, true),
    ];
    for (bname, bparams, bret, io) in std2_builtins {
        let params = bparams
            .into_iter()
            .enumerate()
            .map(|(i, t)| (format!("arg{}", i), t, false))
            .collect();
        fns.insert(
            bname.to_string(),
            FnSig {
                params,
                ret_ty: bret,
                effects: if io {
                    HashSet::from([Effect::Io])
                } else {
                    HashSet::new()
                },
            },
        );
    }
    // --- Batteries incluses : chaînes, min/max ---
    let str_builtins: [(&str, Vec<Type>, Type); 11] = [
        ("str_find", vec![Type::Str, Type::Str], Type::I64),
        ("str_starts_with", vec![Type::Str, Type::Str], Type::Bool),
        ("str_ends_with", vec![Type::Str, Type::Str], Type::Bool),
        ("str_cmp", vec![Type::Str, Type::Str], Type::I64),
        ("str_upper", vec![Type::Str], Type::Str),
        ("str_lower", vec![Type::Str], Type::Str),
        ("str_trim", vec![Type::Str], Type::Str),
        ("str_repeat", vec![Type::Str, Type::I64], Type::Str),
        ("str_char", vec![Type::Str, Type::I64], Type::Str),
        ("str_code", vec![Type::Str, Type::I64], Type::I64),
        ("str_from_code", vec![Type::I64], Type::Str),
    ];
    for (bname, bparams, bret) in str_builtins {
        let params = bparams
            .into_iter()
            .enumerate()
            .map(|(i, t)| (format!("arg{}", i), t, false))
            .collect();
        fns.insert(
            bname.to_string(),
            FnSig {
                params,
                ret_ty: bret,
                effects: HashSet::new(),
            },
        );
    }
    for bname in ["min", "max"] {
        fns.insert(
            bname.to_string(),
            FnSig {
                params: vec![
                    ("a".to_string(), Type::Unknown, false),
                    ("b".to_string(), Type::Unknown, false),
                ],
                ret_ty: Type::Unknown,
                effects: HashSet::new(),
            },
        );
    }
    // --- Win32 FFI / accès mémoire brut (apps fenêtrées) ---
    // `win("Nom", args...)` est variadique : son arité n'est pas vérifiée (comme `print`).
    fns.insert(
        "win".to_string(),
        FnSig {
            params: vec![],
            ret_ty: Type::I64,
            effects: HashSet::from([Effect::Io, Effect::Ffi]),
        },
    );
    let ffi_builtins: [(&str, Vec<Type>, Type); 9] = [
        ("mem_alloc", vec![Type::I64], Type::I64),
        ("mem_load64", vec![Type::I64, Type::I64], Type::I64),
        ("mem_load32", vec![Type::I64, Type::I64], Type::I64),
        ("mem_load8", vec![Type::I64, Type::I64], Type::I64),
        ("mem_store64", vec![Type::I64, Type::I64, Type::I64], Type::Unit),
        ("mem_store32", vec![Type::I64, Type::I64, Type::I64], Type::Unit),
        ("mem_store8", vec![Type::I64, Type::I64, Type::I64], Type::Unit),
        ("fn_addr", vec![Type::Str], Type::I64),
        ("ptr_str", vec![Type::I64], Type::Str),
    ];
    for (bname, bparams, bret) in ffi_builtins {
        let params = bparams
            .into_iter()
            .enumerate()
            .map(|(i, t)| (format!("arg{}", i), t, false))
            .collect();
        fns.insert(
            bname.to_string(),
            FnSig {
                params,
                ret_ty: bret,
                effects: HashSet::from([Effect::Ffi]),
            },
        );
    }

    // --- Fonctions C declarees `extern "C"` (FFI portable ; effet `!ffi` requis a l'appel) ---
    let extern_ok = |t: &Type| matches!(t, Type::I64 | Type::Bool | Type::Str | Type::Unit);
    let mut extern_names: HashSet<String> = HashSet::new();
    for ex in &program.externs {
        let mut bad = false;
        if fns.contains_key(&ex.name) || extern_names.contains(&ex.name) {
            diagnostics.push(Diagnostic {
                code: "E0101",
                severity: "error",
                span: ex.span,
                message: format!(
                    "Fonction externe `{}` deja definie (fonction, builtin ou extern existant)",
                    ex.name
                ),
                hint: Some(
                    "Choisissez un nom unique : le nom Kora est aussi le symbole C recherche dans la bibliotheque."
                        .to_string(),
                ),
                patch_line: None,
                patch_with: None,
            });
            bad = true;
        }
        if !extern_ok(&ex.ret_ty) {
            diagnostics.push(Diagnostic {
                code: "E0222",
                severity: "error",
                span: ex.span,
                message: format!(
                    "Type de retour `{}` non supporte pour `extern \"C\"` (types acceptes : i64, bool, str, unit)",
                    ex.ret_ty.to_kora()
                ),
                hint: Some(
                    "Utilisez i64/bool/str/unit : flottants, tuples, structures, vec et slices ne sont pas supportes par la FFI C portable."
                        .to_string(),
                ),
                patch_line: None,
                patch_with: None,
            });
            bad = true;
        }
        for p in &ex.params {
            if !extern_ok(&p.ty) {
                diagnostics.push(Diagnostic {
                    code: "E0222",
                    severity: "error",
                    span: p.span,
                    message: format!(
                        "Type `{}` du parametre `{}` non supporte pour `extern \"C\"` (types acceptes : i64, bool, str, unit)",
                        p.ty.to_kora(),
                        p.name
                    ),
                    hint: Some(
                        "Utilisez i64/bool/str/unit : flottants, tuples, structures, vec et slices ne sont pas supportes par la FFI C portable."
                            .to_string(),
                    ),
                    patch_line: None,
                    patch_with: None,
                });
                bad = true;
            }
        }
        let mut seen_params: HashSet<&str> = HashSet::new();
        for p in &ex.params {
            if !seen_params.insert(p.name.as_str()) {
                diagnostics.push(Diagnostic {
                    code: "E0101",
                    severity: "error",
                    span: p.span,
                    message: format!(
                        "Parametre `{}` duplique dans la fonction externe `{}`",
                        p.name, ex.name
                    ),
                    hint: Some("Renommez l'un des parametres.".to_string()),
                    patch_line: None,
                    patch_with: None,
                });
                bad = true;
            }
        }
        if ex.params.len() > 6 {
            diagnostics.push(Diagnostic {
                code: "E0222",
                severity: "error",
                span: ex.span,
                message: format!(
                    "Fonction externe `{}` : {} parametres (maximum 6)",
                    ex.name,
                    ex.params.len()
                ),
                hint: Some(
                    "Regroupez les arguments dans une zone memoire (mem_alloc/mem_load/mem_store)."
                        .to_string(),
                ),
                patch_line: None,
                patch_with: None,
            });
            bad = true;
        }
        if !bad {
            extern_names.insert(ex.name.clone());
            fns.insert(
                ex.name.clone(),
                FnSig {
                    params: ex
                        .params
                        .iter()
                        .map(|p| (p.name.clone(), p.ty.clone(), false))
                        .collect(),
                    ret_ty: ex.ret_ty.clone(),
                    effects: HashSet::from([Effect::Ffi]),
                },
            );
        }
    }

    for f in &program.functions {
        if f.effects.is_empty() {
            stats.pure_functions += 1;
        }
        if f.effects.contains(&Effect::Io) {
            stats.io_functions += 1;
        }
        if f.effects.contains(&Effect::Alloc) {
            stats.alloc_functions += 1;
        }
        if fns.contains_key(&f.name) {
            diagnostics.push(Diagnostic {
                code: "E0102",
                severity: "error",
                span: f.span,
                message: format!("Fonction `{}` déjà définie", f.name),
                hint: Some("Choisissez un nom de fonction unique.".to_string()),
                patch_line: None,
                patch_with: None,
            });
            continue;
        }
        fns.insert(
            f.name.clone(),
            FnSig {
                params: f
                    .params
                    .iter()
                    .map(|p| (p.name.clone(), p.ty.clone(), p.is_mut))
                    .collect(),
                ret_ty: f.ret_ty.clone(),
                effects: f.effects.iter().copied().collect(),
            },
        );
    }

    let mut generic_fns: HashMap<String, Vec<String>> = HashMap::new();
    for f in &program.functions {
        if !f.type_params.is_empty() {
            generic_fns.insert(f.name.clone(), f.type_params.clone());
        }
    }

    // Visibilité des modules : éléments `mod.item` sans `pub` -> module propriétaire.
    let mut private_fns: HashMap<String, String> = HashMap::new();
    for f in &program.functions {
        if !f.is_pub && f.name.contains('.') {
            if let Some((m, _)) = f.name.rsplit_once('.') {
                private_fns.insert(f.name.clone(), m.to_string());
            }
        }
    }
    let mut private_structs: HashMap<String, String> = HashMap::new();
    for st in &program.structs {
        if !st.is_pub && st.name.contains('.') {
            if let Some((m, _)) = st.name.rsplit_once('.') {
                private_structs.insert(st.name.clone(), m.to_string());
            }
        }
    }

    if !fns.contains_key("main") {
        diagnostics.push(Diagnostic {
            code: "W0001",
            severity: "warning",
            span: Span::new(1, 1, 1),
            message: "Aucune fonction `main` trouvée".to_string(),
            hint: Some("Ajoutez `fn main() !io` pour exécuter le programme.".to_string()),
            patch_line: None,
            patch_with: None,
        });
    }

    // Constantes de premier niveau : verifiees dans l'ordre de declaration (chacune voit les
    // precedentes), pures obligatoirement, puis visibles dans toutes les fonctions.
    let mut globals: Vec<(String, Type)> = Vec::new();
    for c in &program.consts {
        if globals.iter().any(|(n, _)| n == &c.name)
            || program.functions.iter().any(|f| f.name == c.name)
        {
            diagnostics.push(Diagnostic {
                code: "E0101",
                severity: "error",
                span: c.span,
                message: format!("Constante `{}` deja definie", c.name),
                hint: Some("Renommez ou supprimez la definition dupliquee.".to_string()),
                patch_line: None,
                patch_with: None,
            });
            continue;
        }
        let mut cenv: HashMap<String, (Type, bool)> = globals
            .iter()
            .map(|(n, t)| (n.clone(), (t.clone(), false)))
            .collect();
        if expr_has_io(&c.value) {
            diagnostics.push(Diagnostic {
                code: "E0312",
                severity: "error",
                span: c.value.span(),
                message: format!(
                    "`const {}` : un appel avec effet `!io` est interdit dans une constante",
                    c.name
                ),
                hint: Some(
                    "Retirez l'appel `!io` ou remplacez la constante par une fonction."
                        .to_string(),
                ),
                patch_line: None,
                patch_with: None,
            });
        }
        let declared: HashSet<Effect> = HashSet::from([Effect::Io, Effect::Ffi]);
        let mut ctx = FnCtx {
            fn_name: &c.name,
            module: String::new(),
            private_fns: &private_fns,
            private_structs: &private_structs,
            fn_line: c.span.line,
            declared: &declared,
            structs: &structs,
            enums: &enums,
            fns: &fns,
            generic_fns: &generic_fns,
            ret_ty: &Type::Unknown,
            diagnostics: &mut diagnostics,
            stats: &mut stats,
            loop_depth: 0,
            in_region: false,
            reported_effects: HashSet::new(),
        };
        let inferred = ctx.check_expr(&c.value, &mut cenv);
        if let Some(t) = &c.ty {
            if !type_compatible(t, &inferred) {
                ctx.diagnostics.push(Diagnostic {
                    code: "E0303",
                    severity: "error",
                    span: c.span,
                    message: format!(
                        "Type incompatible pour `const {}` : annote `{}`, la valeur est de type `{}`",
                        c.name,
                        t.to_kora(),
                        inferred.to_kora()
                    ),
                    hint: Some(format!(
                        "Convertissez la valeur explicitement (ex. `... as {}`) ou changez l'annotation.",
                        t.to_kora()
                    )),
                    patch_line: None,
                    patch_with: None,
                });
            }
        }
        let final_ty = match &c.ty {
            Some(t) => t.clone(),
            None => inferred,
        };
        globals.push((c.name.clone(), final_ty));
    }

    // Check each function body
    for f in &program.functions {
        let mut env: HashMap<String, (Type, bool)> = HashMap::new();
        for p in &f.params {
            env.insert(p.name.clone(), (p.ty.clone(), p.is_mut));
        }
        // Constantes de premier niveau (les parametres gardent la priorite en cas de homonymie).
        for (gname, gty) in &globals {
            env.entry(gname.clone()).or_insert((gty.clone(), false));
        }
        let declared: HashSet<Effect> = f.effects.iter().copied().collect();
        let mut ctx = FnCtx {
            fn_name: &f.name,
            module: f.name.rsplit_once('.').map(|(m, _)| m.to_string()).unwrap_or_default(),
            private_fns: &private_fns,
            private_structs: &private_structs,
            fn_line: f.span.line,
            declared: &declared,
            structs: &structs,
            enums: &enums,
            fns: &fns,
            generic_fns: &generic_fns,
            ret_ty: &f.ret_ty,
            diagnostics: &mut diagnostics,
            stats: &mut stats,
            loop_depth: 0,
            in_region: false,
            reported_effects: HashSet::new(),
        };
        // `requires`: each precondition must be a boolean expression (checked at runtime on both backends).
        for req in &f.requires {
            let rty = ctx.check_expr(req, &mut env);
            if !matches!(rty, Type::Bool | Type::Unknown) {
                let span = req.span();
                ctx.diagnostics.push(Diagnostic {
                    code: "E0308",
                    severity: "error",
                    span,
                    message: format!(
                        "Condition `requires` de `{}` : type attendu `bool`, trouvé `{}`",
                        f.name,
                        rty.to_kora()
                    ),
                    hint: Some(
                        "Une condition `requires` doit être une expression booléenne.".to_string(),
                    ),
                    patch_line: None,
                    patch_with: None,
                });
            }
        }
        for stmt in &f.body {
            ctx.check_stmt(stmt, &mut env);
        }
    }

    CheckReport { diagnostics, stats }
}

struct FnCtx<'a> {
    fn_name: &'a str,
    module: String,
    private_fns: &'a HashMap<String, String>,
    private_structs: &'a HashMap<String, String>,
    fn_line: usize,
    declared: &'a HashSet<Effect>,
    structs: &'a HashMap<String, &'a StructDef>,
    enums: &'a HashMap<String, &'a EnumDef>,
    fns: &'a HashMap<String, FnSig>,
    generic_fns: &'a HashMap<String, Vec<String>>,
    ret_ty: &'a Type,
    diagnostics: &'a mut Vec<Diagnostic>,
    stats: &'a mut CostStats,
    loop_depth: usize,
    in_region: bool,
    reported_effects: HashSet<Effect>,
}

impl<'a> FnCtx<'a> {
    fn variant_fields(&self, enum_name: &str, variant: &str) -> Option<Vec<Type>> {
        match enum_name {
            "Option" => match variant {
                "Some" => Some(vec![Type::Unknown]),
                "None" => Some(Vec::new()),
                _ => None,
            },
            "Result" => match variant {
                "Ok" | "Err" => Some(vec![Type::Unknown]),
                _ => None,
            },
            _ => self
                .enums
                .get(enum_name)
                .and_then(|e| e.variants.iter().find(|v| v.name == variant))
                .map(|v| v.fields.clone()),
        }
    }

    fn enum_known(&self, enum_name: &str) -> bool {
        matches!(enum_name, "Option" | "Result") || self.enums.contains_key(enum_name)
    }

    fn require_effect(&mut self, eff: Effect, span: Span, reason: &str) {
        if !self.declared.contains(&eff) && self.reported_effects.insert(eff) {
            self.diagnostics.push(Diagnostic {
                code: match eff {
                    Effect::Io => "E0312",
                    Effect::Alloc => "E0313",
                    Effect::Mut => "E0314",
                    Effect::Ffi => "E0315",
                },
                severity: "error",
                span,
                message: format!(
                    "Effet `!{}` manquant dans la signature de `{}` ({})",
                    eff.as_str(),
                    self.fn_name,
                    reason
                ),
                hint: Some(format!("Ajoutez `!{}` à la signature de `{}`.", eff.as_str(), self.fn_name)),
                patch_line: Some(self.fn_line),
                patch_with: Some(format!(" !{}", eff.as_str())),
            });
        }
    }

    fn check_stmt(&mut self, stmt: &Stmt, env: &mut HashMap<String, (Type, bool)>) {
        match stmt {
            Stmt::Let {
                is_const: _,
                is_mut,
                name,
                ty,
                value,
                span,
            } => {
                let inferred = self.check_expr(value, env);
                if let Some(t) = ty {
                    if !type_compatible(t, &inferred) {
                        self.diagnostics.push(Diagnostic {
                            code: "E0303",
                            severity: "error",
                            span: *span,
                            message: format!(
                                "Type incompatible pour `{}` : annoté `{}`, la valeur est de type `{}`",
                                name,
                                t.to_kora(),
                                inferred.to_kora()
                            ),
                            hint: Some(format!(
                                "Convertissez la valeur explicitement (ex. `... as {}`) ou changez l'annotation.",
                                t.to_kora()
                            )),
                            patch_line: None,
                            patch_with: None,
                        });
                    }
                }
                let final_ty = match ty {
                    Some(t) => t.clone(),
                    None => inferred,
                };
                if matches!(value, Expr::TableNew { .. } | Expr::VecNew { .. }) && self.loop_depth > 0 && !self.in_region {
                    self.stats.heap_allocs_in_loops += 1;
                    self.diagnostics.push(Diagnostic {
                        code: "W0401",
                        severity: "warning",
                        span: *span,
                        message: "Allocation dynamique à l'intérieur d'une boucle chaude".to_string(),
                        hint: Some("Sortez l'allocation de la boucle ou enveloppez-la dans un bloc `region`.".to_string()),
                        patch_line: None,
                        patch_with: None,
                    });
                }
                env.insert(name.clone(), (final_ty, *is_mut));
            }
            Stmt::Destructure { names, value, span } => {
                let vt = self.check_expr(value, env);
                let mut bind = |n: &str, m: bool, env: &mut HashMap<String, (Type, bool)>| {
                    env.insert(n.to_string(), (Type::Unknown, m));
                };
                match &vt {
                    Type::Tuple(tys) if tys.len() == names.len() => {
                        for ((n, is_mut), t) in names.iter().zip(tys.iter()) {
                            env.insert(n.clone(), (t.clone(), *is_mut));
                        }
                    }
                    Type::Tuple(tys) => {
                        self.diagnostics.push(Diagnostic {
                            code: "E0221",
                            severity: "error",
                            span: *span,
                            message: format!(
                                "Destructuration : {} variable(s) pour un tuple de {} element(s)",
                                names.len(),
                                tys.len()
                            ),
                            hint: Some(
                                "Adaptez le nombre de variables a la taille du tuple.".to_string(),
                            ),
                            patch_line: None,
                            patch_with: None,
                        });
                        for (n, m) in names {
                            bind(n, *m, env);
                        }
                    }
                    Type::Unknown => {
                        for (n, m) in names {
                            bind(n, *m, env);
                        }
                    }
                    other => {
                        self.diagnostics.push(Diagnostic {
                            code: "E0221",
                            severity: "error",
                            span: *span,
                            message: format!(
                                "Destructuration : la valeur de type `{}` n'est pas un tuple",
                                other.to_kora()
                            ),
                            hint: Some(
                                "`let (a, b) = ...` attend un tuple `(T0, T1)`.".to_string(),
                            ),
                            patch_line: None,
                            patch_with: None,
                        });
                        for (n, m) in names {
                            bind(n, *m, env);
                        }
                    }
                }
            }
            Stmt::Assign {
                target,
                value,
                span,
                ..
            } => {
                let value_ty = self.check_expr(value, env);
                match target {
                    AssignTarget::Var(name) => match env.get(name) {
                        Some((var_ty, is_mut)) => {
                            if !*is_mut {
                                self.diagnostics.push(Diagnostic {
                                    code: "E0201",
                                    severity: "error",
                                    span: *span,
                                    message: format!("La variable `{}` n'est pas mutable", name),
                                    hint: Some(format!("Déclarez `let mut {}` pour autoriser la modification.", name)),
                                    patch_line: None,
                                    patch_with: None,
                                });
                            }
                            if !type_compatible(var_ty, &value_ty) {
                                self.diagnostics.push(Diagnostic {
                                    code: "E0303",
                                    severity: "error",
                                    span: *span,
                                    message: format!(
                                        "Affectation incompatible à `{}` : la variable est de type `{}`, la valeur est de type `{}`",
                                        name,
                                        var_ty.to_kora(),
                                        value_ty.to_kora()
                                    ),
                                    hint: Some("Convertissez la valeur explicitement avant de l'affecter.".to_string()),
                                    patch_line: None,
                                    patch_with: None,
                                });
                            }
                        }
                        None => {
                            self.diagnostics.push(Diagnostic {
                                code: "E0202",
                                severity: "error",
                                span: *span,
                                message: format!("Variable inconnue `{}`", name),
                                hint: None,
                                patch_line: None,
                                patch_with: None,
                            });
                        }
                    },
                    AssignTarget::Field(obj, path) => {
                        if env.get(obj).is_none() {
                            self.diagnostics.push(Diagnostic {
                                code: "E0202",
                                severity: "error",
                                span: *span,
                                message: format!("Variable inconnue `{}`", obj),
                                hint: None,
                                patch_line: None,
                                patch_with: None,
                            });
                        }
                        let mut cur_ty = env.get(obj).map(|(t, _)| t.clone());
                        for seg in path.iter() {
                            let next = match &cur_ty {
                                Some(Type::Tuple(elem_tys)) => match seg.parse::<usize>() {
                                    Ok(idx) if idx < elem_tys.len() => Some(elem_tys[idx].clone()),
                                    _ => {
                                        self.diagnostics.push(Diagnostic {
                                            code: "E0218",
                                            severity: "error",
                                            span: *span,
                                            message: format!(
                                                "Accès `.{}` invalide sur un tuple de {} élément(s)",
                                                seg,
                                                elem_tys.len()
                                            ),
                                            hint: Some("Indice de tuple entre 0 et len - 1.".to_string()),
                                            patch_line: None,
                                            patch_with: None,
                                        });
                                        None
                                    }
                                },
                                Some(Type::Named(sname)) => match self.structs.get(sname) {
                                    Some(sdef) => match sdef.fields.iter().find(|f| &f.name == seg) {
                                        Some(fd) => Some(fd.ty.clone()),
                                        None => {
                                            self.diagnostics.push(Diagnostic {
                                                code: "E0210",
                                                severity: "error",
                                                span: *span,
                                                message: format!("Champ `{}` inexistant sur le type `{}`", seg, sname),
                                                hint: None,
                                                patch_line: None,
                                                patch_with: None,
                                            });
                                            None
                                        }
                                    },
                                    None => None,
                                },
                                _ => None,
                            };
                            cur_ty = next;
                        }
                        if let Some(fty) = &cur_ty {
                            if !type_compatible(fty, &value_ty) {
                                self.diagnostics.push(Diagnostic {
                                    code: "E0303",
                                    severity: "error",
                                    span: *span,
                                    message: format!(
                                        "Affectation incompatible au champ `.{}` : type attendu `{}`, la valeur est de type `{}`",
                                        path.join("."),
                                        fty.to_kora(),
                                        value_ty.to_kora()
                                    ),
                                    hint: Some("Convertissez la valeur explicitement avant de l'affecter.".to_string()),
                                    patch_line: None,
                                    patch_with: None,
                                });
                            }
                        }
                        if let Some((_, is_mut)) = env.get(obj) {
                            if !*is_mut {
                                self.diagnostics.push(Diagnostic {
                                    code: "E0203",
                                    severity: "error",
                                    span: *span,
                                    message: format!("L'objet `{}` n'est pas mutable", obj),
                                    hint: Some("Utilisez `mut` sur la variable ou le paramètre `table`.".to_string()),
                                    patch_line: None,
                                    patch_with: None,
                                });
                            }
                        }
                    }
                    AssignTarget::Index(arr, idx) => {
                        let idx_ty = self.check_expr(idx, env);
                        if idx_ty != Type::I64 && idx_ty != Type::Unknown {
                            self.diagnostics.push(Diagnostic {
                                code: "E0305",
                                severity: "error",
                                span: idx.span(),
                                message: format!(
                                    "L'index d'un tableau doit être de type `i64`, trouvé `{}`",
                                    idx_ty.to_kora()
                                ),
                                hint: Some("Utilisez un indice entier (`i64`).".to_string()),
                                patch_line: None,
                                patch_with: None,
                            });
                        }
                        match env.get(arr) {
                            None => {
                                self.diagnostics.push(Diagnostic {
                                    code: "E0202",
                                    severity: "error",
                                    span: *span,
                                    message: format!("Tableau inconnu `{}`", arr),
                                    hint: None,
                                    patch_line: None,
                                    patch_with: None,
                                });
                            }
                            Some((arr_ty, is_mut)) => {
                                if !*is_mut {
                                    self.diagnostics.push(Diagnostic {
                                        code: "E0201",
                                        severity: "error",
                                        span: *span,
                                        message: format!("Le tableau `{}` n'est pas mutable", arr),
                                        hint: Some(format!("Déclarez `let mut {}` pour modifier ses éléments.", arr)),
                                        patch_line: None,
                                        patch_with: None,
                                    });
                                }
                                if let Type::Array(inner) = arr_ty {
                                    if !type_compatible(inner, &value_ty) {
                                        self.diagnostics.push(Diagnostic {
                                            code: "E0303",
                                            severity: "error",
                                            span: *span,
                                            message: format!(
                                                "Élément de `{}` incompatible : type attendu `{}`, valeur de type `{}`",
                                                arr,
                                                inner.to_kora(),
                                                value_ty.to_kora()
                                            ),
                                            hint: Some("Convertissez la valeur explicitement.".to_string()),
                                            patch_line: None,
                                            patch_with: None,
                                        });
                                    }
                                }
                                if let Type::Slice(inner) = arr_ty {
                                    if !type_compatible(inner, &value_ty) {
                                        self.diagnostics.push(Diagnostic {
                                            code: "E0303",
                                            severity: "error",
                                            span: *span,
                                            message: format!(
                                                "Element de la slice `{}` incompatible : type attendu `{}`, valeur de type `{}`",
                                                arr,
                                                inner.to_kora(),
                                                value_ty.to_kora()
                                            ),
                                            hint: Some("Convertissez la valeur explicitement.".to_string()),
                                            patch_line: None,
                                            patch_with: None,
                                        });
                                    }
                                }
                            }
                        }
                    }
                }
            }
            Stmt::If {
                cond,
                then_body,
                else_body,
                ..
            } => {
                let _ = self.check_expr(cond, env);
                let mut then_env = env.clone();
                for s in then_body {
                    self.check_stmt(s, &mut then_env);
                }
                let mut else_env = env.clone();
                for s in else_body {
                    self.check_stmt(s, &mut else_env);
                }
            }
            Stmt::While { cond, body, .. } => {
                let _ = self.check_expr(cond, env);
                self.loop_depth += 1;
                let mut body_env = env.clone();
                for s in body {
                    self.check_stmt(s, &mut body_env);
                }
                self.loop_depth -= 1;
            }
            Stmt::ForRange {
                var,
                start,
                end,
                body,
                ..
            } => {
                let _ = self.check_expr(start, env);
                let _ = self.check_expr(end, env);
                let mut body_env = env.clone();
                body_env.insert(var.clone(), (Type::I64, false));
                self.loop_depth += 1;
                let mut pure_loop = true;
                for s in body {
                    if stmt_has_io(s) {
                        pure_loop = false;
                    }
                    self.check_stmt(s, &mut body_env);
                }
                self.loop_depth -= 1;
                if pure_loop {
                    self.stats.auto_vectorizable_loops += 1;
                }
            }
            Stmt::ForIn {
                var, iter, body, ..
            } => {
                let iter_ty = self.check_expr(iter, env);
                let (elem_ty, is_mut) = match iter_ty {
                    Type::Table(name) => (Type::Named(name), true),
                    Type::Array(inner) => (*inner, false),
                    _ => (Type::Unknown, false),
                };
                let mut body_env = env.clone();
                body_env.insert(var.clone(), (elem_ty.clone(), is_mut));
                self.loop_depth += 1;
                let mut pure_loop = true;
                for s in body {
                    if stmt_has_io(s) {
                        pure_loop = false;
                    }
                    self.check_stmt(s, &mut body_env);
                }
                self.loop_depth -= 1;
                if pure_loop && matches!(elem_ty, Type::Named(_)) {
                    self.stats.auto_vectorizable_loops += 1;
                }
            }
            Stmt::Region { body, .. } => {
                let prev = self.in_region;
                self.in_region = true;
                let mut reg_env = env.clone();
                for s in body {
                    self.check_stmt(s, &mut reg_env);
                }
                self.in_region = prev;
            }
            Stmt::Defer { body, .. } => {
                let mut defer_env = env.clone();
                for s in body {
                    self.check_stmt(s, &mut defer_env);
                }
            }
            Stmt::Return { value, span } => {
                match value {
                    Some(v) => {
                        let vt = self.check_expr(v, env);
                        if !type_compatible(self.ret_ty, &vt) {
                            self.diagnostics.push(Diagnostic {
                                code: "E0306",
                                severity: "error",
                                span: *span,
                                message: format!(
                                    "Type de retour incompatible dans `{}` : attendu `{}`, trouvé `{}`",
                                    self.fn_name,
                                    self.ret_ty.to_kora(),
                                    vt.to_kora()
                                ),
                                hint: Some("Retournez une valeur du type déclaré par `->`.".to_string()),
                                patch_line: None,
                                patch_with: None,
                            });
                        }
                    }
                    None => {
                        if !matches!(self.ret_ty, Type::Unit | Type::Unknown) {
                            self.diagnostics.push(Diagnostic {
                                code: "E0306",
                                severity: "error",
                                span: *span,
                                message: format!(
                                    "`return` sans valeur dans `{}` qui retourne `{}`",
                                    self.fn_name,
                                    self.ret_ty.to_kora()
                                ),
                                hint: Some(format!("Retournez une valeur de type `{}`.", self.ret_ty.to_kora())),
                                patch_line: None,
                                patch_with: None,
                            });
                        }
                    }
                }
            }
            Stmt::Match { scrutinee, arms, .. } => {
                let scrut_ty = self.check_expr(scrutinee, env);
                let scrut_enum = match &scrut_ty {
                    Type::Named(n) => Some(n.clone()),
                    _ => None,
                };
                for arm in arms {
                    let mut body_env = env.clone();
                    match &arm.pattern {
                        Pattern::Wildcard => {}
                        Pattern::Variant { enum_name, variant, bindings } => {
                            let mut resolved = enum_name.clone();
                            if resolved.is_none() {
                                if let Some(se) = &scrut_enum {
                                    if self.variant_fields(se, variant).is_some() {
                                        resolved = Some(se.clone());
                                    }
                                }
                                if resolved.is_none() {
                                    if self.variant_fields("Option", variant).is_some() {
                                        resolved = Some("Option".to_string());
                                    } else if self.variant_fields("Result", variant).is_some() {
                                        resolved = Some("Result".to_string());
                                    }
                                }
                            }
                            if let Some(se) = &scrut_enum {
                                if let Some(re) = &resolved {
                                    if se != re {
                                        self.diagnostics.push(Diagnostic {
                                            code: "E0215",
                                            severity: "error",
                                            span: arm.span,
                                            message: format!(
                                                "Motif `{}.{}` incompatible avec la valeur de type `{}`",
                                                re, variant, se
                                            ),
                                            hint: None,
                                            patch_line: None,
                                            patch_with: None,
                                        });
                                    }
                                }
                            }
                            match resolved.as_deref().and_then(|e| self.variant_fields(e, variant)) {
                                Some(fields) => {
                                    if bindings.len() != fields.len() {
                                        self.diagnostics.push(Diagnostic {
                                            code: "E0214",
                                            severity: "error",
                                            span: arm.span,
                                            message: format!(
                                                "Variante `{}` : {} liaison(s) attendue(s), {} trouvée(s)",
                                                variant,
                                                fields.len(),
                                                bindings.len()
                                            ),
                                            hint: None,
                                            patch_line: None,
                                            patch_with: None,
                                        });
                                    }
                                    for (i, b) in bindings.iter().enumerate() {
                                        let bt = fields.get(i).cloned().unwrap_or(Type::Unknown);
                                        body_env.insert(b.clone(), (bt, false));
                                    }
                                }
                                None => {
                                    self.diagnostics.push(Diagnostic {
                                        code: "E0212",
                                        severity: "error",
                                        span: arm.span,
                                        message: format!("Variante `{}` inconnue", variant),
                                        hint: Some("Vérifiez le nom de la variante ou de l'enum.".to_string()),
                                        patch_line: None,
                                        patch_with: None,
                                    });
                                }
                            }
                        }
                    }
                    for st in &arm.body {
                        self.check_stmt(st, &mut body_env);
                    }
                }
            }
            Stmt::Expr { expr, .. } => {
                let _ = self.check_expr(expr, env);
            }
            Stmt::Break(_) | Stmt::Continue(_) => {}
        }
    }

    fn check_expr(&mut self, expr: &Expr, env: &HashMap<String, (Type, bool)>) -> Type {
        match expr {
            Expr::Int(_, _) => Type::I64,
            Expr::Float(_, _) => Type::F64,
            Expr::Bool(_, _) => Type::Bool,
            Expr::Str(_, _) => Type::Str,
            Expr::Var(name, span) => match env.get(name) {
                Some((t, _)) => t.clone(),
                None => {
                    self.diagnostics.push(Diagnostic {
                        code: "E0202",
                        severity: "error",
                        span: *span,
                        message: format!("Variable inconnue `{}`", name),
                        hint: Some("Vérifiez l'orthographe ou déclarez-la avec `let`.".to_string()),
                        patch_line: None,
                        patch_with: None,
                    });
                    Type::Unknown
                }
            },
            Expr::Unary { rhs, op, .. } => {
                let t = self.check_expr(rhs, env);
                match op {
                    UnOp::Not => Type::Bool,
                    UnOp::Neg => t,
                }
            }
            Expr::Binary { op, lhs, rhs, span } => {
                let lt = self.check_expr(lhs, env);
                let rt = self.check_expr(rhs, env);
                let str_side = |t: &Type| *t == Type::Str;
                let bad_str_op = |this: &mut Self, what: &str| {
                    this.diagnostics.push(Diagnostic {
                        code: "E0304",
                        severity: "error",
                        span: *span,
                        message: format!(
                            "Opérateur `{}` incompatible entre `{}` et `{}`",
                            what,
                            lt.to_kora(),
                            rt.to_kora()
                        ),
                        hint: Some(
                            "Concaténez deux `str` avec `+` ; pour afficher un nombre, convertissez-le avec `int_to_str(...)`."
                                .to_string(),
                        ),
                        patch_line: None,
                        patch_with: None,
                    });
                };
                match op {
                    BinOp::Eq
                    | BinOp::Ne
                    | BinOp::Lt
                    | BinOp::Le
                    | BinOp::Gt
                    | BinOp::Ge
                    | BinOp::And
                    | BinOp::Or => Type::Bool,
                    BinOp::Add => {
                        if str_side(&lt) || str_side(&rt) {
                            if (str_side(&lt) && !str_side(&rt) && rt != Type::Unknown)
                                || (str_side(&rt) && !str_side(&lt) && lt != Type::Unknown)
                            {
                                bad_str_op(self, "+");
                            }
                            Type::Str
                        } else {
                            arith_result(&lt, &rt)
                        }
                    }
                    BinOp::Mul => {
                        if str_side(&lt) || str_side(&rt) {
                            let other = if str_side(&lt) { &rt } else { &lt };
                            if !matches!(other, Type::I64 | Type::Unknown) {
                                bad_str_op(self, "*");
                            }
                            Type::Str
                        } else {
                            arith_result(&lt, &rt)
                        }
                    }
                    BinOp::Sub | BinOp::Div | BinOp::Mod => {
                        if str_side(&lt) || str_side(&rt) {
                            bad_str_op(self, match op {
                                BinOp::Sub => "-",
                                BinOp::Div => "/",
                                _ => "%",
                            });
                            Type::Unknown
                        } else {
                            arith_result(&lt, &rt)
                        }
                    }
                    BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor | BinOp::Shl | BinOp::Shr => {
                        if str_side(&lt) || str_side(&rt) {
                            bad_str_op(self, "opérateur bit à bit");
                            Type::Unknown
                        } else {
                            Type::I64
                        }
                    }
                }
            }
            Expr::Call { name, args, span } => {
                // `fn_addr(main)` : erreur ciblée au lieu d'un `Variable inconnue main` déroutant.
                if name == "fn_addr" && args.len() == 1 {
                    if let Expr::Var(v, _) = &args[0] {
                        self.diagnostics.push(Diagnostic {
                            code: "E0307",
                            severity: "error",
                            span: *span,
                            message: format!(
                                "`fn_addr` attend le nom de la fonction entre guillemets : `fn_addr(\"{}\")`, pas le nom nu `{}`",
                                v, v
                            ),
                            hint: Some(format!("Écrivez `fn_addr(\"{}\")`.", v)),
                            patch_line: None,
                            patch_with: None,
                        });
                        return Type::I64;
                    }
                }
                let mut arg_tys = Vec::with_capacity(args.len());
                for a in args {
                    arg_tys.push(self.check_expr(a, env));
                }
                match self.fns.get(name) {
                    Some(sig) => {
                        if let Some(m) = self.private_fns.get(name) {
                            if *m != self.module {
                                self.diagnostics.push(Diagnostic {
                                    code: "E0220",
                                    severity: "error",
                                    span: *span,
                                    message: format!("`{}` est privée dans le module `{}`", name, m),
                                    hint: Some(format!(
                                        "Ajoutez `pub` devant sa déclaration ou appelez-la depuis le module `{}`.",
                                        m
                                    )),
                                    patch_line: None,
                                    patch_with: None,
                                });
                            }
                        }
                        let variadic = name == "print" || name == "win";
                        let generic_params = self.generic_fns.get(name);
                        let mut subst: HashMap<String, Type> = HashMap::new();
                        if let Some(tps) = generic_params {
                            for ((_, pty, _), aty) in sig.params.iter().zip(arg_tys.iter()) {
                                if let Type::Named(n) = pty {
                                    if tps.contains(n) {
                                        subst.entry(n.clone()).or_insert_with(|| aty.clone());
                                    }
                                }
                            }
                        }
                        if !variadic && sig.params.len() != args.len() {
                            self.diagnostics.push(Diagnostic {
                                code: "E0301",
                                severity: "error",
                                span: *span,
                                message: format!(
                                    "`{}` attend {} argument(s), reçu {}",
                                    name,
                                    sig.params.len(),
                                    args.len()
                                ),
                                hint: None,
                                patch_line: None,
                                patch_with: None,
                            });
                        }
                        if !variadic && sig.params.len() == args.len() {
                            for (i, ((pname, pty, _), aty)) in
                                sig.params.iter().zip(arg_tys.iter()).enumerate()
                            {
                                let effective_pty = match (generic_params, pty) {
                                    (Some(tps), Type::Named(n)) if tps.contains(n) => {
                                        subst.get(n).cloned().unwrap_or(Type::Unknown)
                                    }
                                    _ => pty.clone(),
                                };
                                if !type_compatible(&effective_pty, aty) {
                                    self.diagnostics.push(Diagnostic {
                                        code: "E0307",
                                        severity: "error",
                                        span: *span,
                                        message: format!(
                                            "Argument {} (`{}`) de `{}` : type attendu `{}`, trouvé `{}`",
                                            i + 1,
                                            pname,
                                            name,
                                            pty.to_kora(),
                                            aty.to_kora()
                                        ),
                                        hint: Some(
                                            "Convertissez la valeur ou changez la signature de la fonction."
                                                .to_string(),
                                        ),
                                        patch_line: None,
                                        patch_with: None,
                                    });
                                }
                            }
                        }
                        if sig.effects.contains(&Effect::Io) {
                            self.require_effect(
                                Effect::Io,
                                *span,
                                &format!("appel à `{}`", name),
                            );
                        }
                        if sig.effects.contains(&Effect::Alloc) {
                            self.require_effect(
                                Effect::Alloc,
                                *span,
                                &format!("appel à `{}`", name),
                            );
                        }
                        if sig.effects.contains(&Effect::Ffi) {
                            self.require_effect(
                                Effect::Ffi,
                                *span,
                                &format!("appel FFI non sûr à `{}`", name),
                            );
                        }
                        match (generic_params, &sig.ret_ty) {
                            (Some(tps), Type::Named(n)) if tps.contains(n) => {
                                subst.get(n).cloned().unwrap_or(Type::Unknown)
                            }
                            _ => sig.ret_ty.clone(),
                        }
                    }
                    None => {
                        if let Some((vty, _)) = env.get(name) {
                            match vty {
                                Type::Unknown | Type::Fn { .. } => {}
                                other => {
                                    self.diagnostics.push(Diagnostic {
                                        code: "E0302",
                                        severity: "error",
                                        span: *span,
                                        message: format!(
                                            "`{}` n'est pas une fonction (type `{}`)",
                                            name,
                                            other.to_kora()
                                        ),
                                        hint: Some("Appelez une fonction déclarée ou une variable contenant une closure.".to_string()),
                                        patch_line: None,
                                        patch_with: None,
                                    });
                                }
                            }
                            return Type::Unknown;
                        }
                        self.diagnostics.push(Diagnostic {
                            code: "E0302",
                            severity: "error",
                            span: *span,
                            message: format!("Fonction inconnue `{}`", name),
                            hint: None,
                            patch_line: None,
                            patch_with: None,
                        });
                        Type::Unknown
                    }
                }
            }
            Expr::EnumCtor { enum_name, variant, args, span } => {
                let arg_tys: Vec<Type> = args.iter().map(|a| self.check_expr(a, env)).collect();
                if !self.enum_known(enum_name) {
                    self.diagnostics.push(Diagnostic {
                        code: "E0212",
                        severity: "error",
                        span: *span,
                        message: format!("Enum `{}` inconnu", enum_name),
                        hint: None,
                        patch_line: None,
                        patch_with: None,
                    });
                    return Type::Unknown;
                }
                match self.variant_fields(enum_name, variant) {
                    Some(fields) => {
                        if args.len() != fields.len() {
                            self.diagnostics.push(Diagnostic {
                                code: "E0213",
                                severity: "error",
                                span: *span,
                                message: format!(
                                    "Variante `{}.{}` : {} argument(s) attendu(s), {} fourni(s)",
                                    enum_name, variant, fields.len(), args.len()
                                ),
                                hint: None,
                                patch_line: None,
                                patch_with: None,
                            });
                        } else {
                            for (at, ft) in arg_tys.iter().zip(fields.iter()) {
                                if !type_compatible(ft, at) {
                                    self.diagnostics.push(Diagnostic {
                                        code: "E0303",
                                        severity: "error",
                                        span: args[arg_tys.iter().position(|x| x == at).unwrap_or(0)].span(),
                                        message: format!(
                                            "Variante `{}.{}` : type `{}` attendu, trouvé `{}`",
                                            enum_name, variant, ft.to_kora(), at.to_kora()
                                        ),
                                        hint: None,
                                        patch_line: None,
                                        patch_with: None,
                                    });
                                }
                            }
                        }
                        Type::Named(enum_name.clone())
                    }
                    None => {
                        self.diagnostics.push(Diagnostic {
                            code: "E0212",
                            severity: "error",
                            span: *span,
                            message: format!("Variante `{}.{}` inconnue", enum_name, variant),
                            hint: None,
                            patch_line: None,
                            patch_with: None,
                        });
                        Type::Unknown
                    }
                }
            }
            Expr::Lambda { params, body, .. } => {
                let mut env2 = env.clone();
                for p in params {
                    env2.insert(p.clone(), (Type::Unknown, false));
                }
                let _ = self.check_expr(body, &env2);
                Type::Unknown
            }
            Expr::Interp { parts, .. } => {
                for p in parts {
                    if let InterpPart::Expr(e) = p {
                        let _ = self.check_expr(e, env);
                    }
                }
                Type::Str
            }
            Expr::Tuple { elems, .. } => {
                let mut tys = Vec::new();
                for e in elems {
                    tys.push(self.check_expr(e, env));
                }
                Type::Tuple(tys)
            }
            Expr::StructLit { struct_name, fields, span } => {
                if let Some(m) = self.private_structs.get(struct_name) {
                    if *m != self.module {
                        self.diagnostics.push(Diagnostic {
                            code: "E0220",
                            severity: "error",
                            span: *span,
                            message: format!("Le type `{}` est privé dans le module `{}`", struct_name, m),
                            hint: Some(format!("Ajoutez `pub` devant `type {}`.", struct_name)),
                            patch_line: None,
                            patch_with: None,
                        });
                    }
                }
                let sfields: Option<Vec<(String, Type)>> = self
                    .structs
                    .get(struct_name)
                    .map(|s| s.fields.iter().map(|f| (f.name.clone(), f.ty.clone())).collect());
                let mut seen: Vec<String> = Vec::new();
                for (fname, fexpr, fspan) in fields {
                    let vty = self.check_expr(fexpr, env);
                    if seen.iter().any(|n| n == fname) {
                        self.diagnostics.push(Diagnostic {
                            code: "E0217",
                            severity: "error",
                            span: *fspan,
                            message: format!("Champ `{}` fourni deux fois dans le littéral de `{}`", fname, struct_name),
                            hint: None,
                            patch_line: None,
                            patch_with: None,
                        });
                    }
                    seen.push(fname.clone());
                    if let Some(sf) = &sfields {
                        match sf.iter().find(|(n, _)| n == fname) {
                            None => {
                                self.diagnostics.push(Diagnostic {
                                    code: "E0210",
                                    severity: "error",
                                    span: *fspan,
                                    message: format!("Champ `{}` inexistant sur le type `{}`", fname, struct_name),
                                    hint: None,
                                    patch_line: None,
                                    patch_with: None,
                                });
                            }
                            Some((_, fty)) => {
                                if !type_compatible(fty, &vty) {
                                    self.diagnostics.push(Diagnostic {
                                        code: "E0303",
                                        severity: "error",
                                        span: fexpr.span(),
                                        message: format!(
                                            "Champ `{}` de `{}` : type attendu `{}`, valeur de type `{}`",
                                            fname,
                                            struct_name,
                                            fty.to_kora(),
                                            vty.to_kora()
                                        ),
                                        hint: Some("Convertissez la valeur explicitement.".to_string()),
                                        patch_line: None,
                                        patch_with: None,
                                    });
                                }
                            }
                        }
                    }
                }
                match &sfields {
                    None => {
                        self.diagnostics.push(Diagnostic {
                            code: "E0216",
                            severity: "error",
                            span: *span,
                            message: format!("Type `{}` inconnu dans un littéral de structure", struct_name),
                            hint: Some("Déclarez `type Nom` avant de l'utiliser.".to_string()),
                            patch_line: None,
                            patch_with: None,
                        });
                    }
                    Some(sf) => {
                        for (n, _) in sf {
                            if !seen.iter().any(|s| s == n) {
                                self.diagnostics.push(Diagnostic {
                                    code: "E0217",
                                    severity: "error",
                                    span: *span,
                                    message: format!("Champ `{}` manquant dans le littéral de `{}`", n, struct_name),
                                    hint: Some("Fournissez tous les champs déclarés dans `type`.".to_string()),
                                    patch_line: None,
                                    patch_with: None,
                                });
                            }
                        }
                    }
                }
                Type::Named(struct_name.clone())
            }
            Expr::Field { obj, field, span } => {
                let ot = self.check_expr(obj, env);
                match ot {
                    Type::Table(_) | Type::Array(_) | Type::Slice(_) if field == "len" => Type::I64,
                    Type::Tuple(elem_tys) => {
                        match field.parse::<usize>() {
                            Ok(idx) if idx < elem_tys.len() => return elem_tys[idx].clone(),
                            _ => {
                                self.diagnostics.push(Diagnostic {
                                    code: "E0218",
                                    severity: "error",
                                    span: *span,
                                    message: format!(
                                        "Accès `.{}` invalide sur un tuple de {} élément(s)",
                                        field,
                                        elem_tys.len()
                                    ),
                                    hint: Some("Indice de tuple entre 0 et len - 1.".to_string()),
                                    patch_line: None,
                                    patch_with: None,
                                });
                            }
                        }
                        Type::Unknown
                    }
                    Type::Named(sname) => {
                        if let Some(sdef) = self.structs.get(&sname) {
                            if let Some(fd) = sdef.fields.iter().find(|f| &f.name == field) {
                                return fd.ty.clone();
                            }
                            self.diagnostics.push(Diagnostic {
                                code: "E0210",
                                severity: "error",
                                span: *span,
                                message: format!("Champ `{}` inexistant sur le type `{}`", field, sname),
                                hint: None,
                                patch_line: None,
                                patch_with: None,
                            });
                        }
                        Type::Unknown
                    }
                    _ => Type::Unknown,
                }
            }
            Expr::Slice { obj, start, end, span } => {
                let ot = self.check_expr(obj, env);
                for bound in [start, end] {
                    let bt = self.check_expr(bound, env);
                    if bt != Type::I64 && bt != Type::Unknown {
                        self.diagnostics.push(Diagnostic {
                            code: "E0305",
                            severity: "error",
                            span: bound.span(),
                            message: format!(
                                "Les bornes d'une slice doivent �tre de type `i64`, trouv� `{}`",
                                bt.to_kora()
                            ),
                            hint: Some("Utilisez des indices entiers (`i64`).".to_string()),
                            patch_line: None,
                            patch_with: None,
                        });
                    }
                }
                match ot {
                    Type::Array(inner) | Type::Slice(inner) => Type::Slice(inner),
                    Type::Unknown => Type::Unknown,
                    other => {
                        self.diagnostics.push(Diagnostic {
                            code: "E0219",
                            severity: "error",
                            span: *span,
                            message: format!(
                                "Slice `[..]` impossible sur une valeur de type `{}`",
                                other.to_kora()
                            ),
                            hint: Some("Seuls les `vec[T]` et les slices `slice[T]` se d�coupent.".to_string()),
                            patch_line: None,
                            patch_with: None,
                        });
                        Type::Unknown
                    }
                }
            }
            Expr::Index { obj, index, .. } => {
                let ot = self.check_expr(obj, env);
                let it = self.check_expr(index, env);
                if it != Type::I64 && it != Type::Unknown {
                    self.diagnostics.push(Diagnostic {
                        code: "E0305",
                        severity: "error",
                        span: index.span(),
                        message: format!(
                            "L'index d'un tableau doit être de type `i64`, trouvé `{}`",
                            it.to_kora()
                        ),
                        hint: Some("Utilisez un indice entier (`i64`).".to_string()),
                        patch_line: None,
                        patch_with: None,
                    });
                }
                match ot {
                    Type::Array(inner) | Type::Slice(inner) => *inner,
                    _ => Type::Unknown,
                }
            }
            Expr::Cast { expr, ty, .. } => {
                let _ = self.check_expr(expr, env);
                ty.clone()
            }
            Expr::TableNew {
                struct_name,
                count,
                span,
            } => {
                let _ = self.check_expr(count, env);
                if !self.structs.contains_key(struct_name) {
                    self.diagnostics.push(Diagnostic {
                        code: "E0211",
                        severity: "error",
                        span: *span,
                        message: format!("Type `{}` inconnu pour `table[{}]`", struct_name, struct_name),
                        hint: None,
                        patch_line: None,
                        patch_with: None,
                    });
                }
                Type::Table(struct_name.clone())
            }
            Expr::VecNew {
                elem_ty,
                count,
                init,
                ..
            } => {
                let ct = self.check_expr(count, env);
                let it = self.check_expr(init, env);
                if ct != Type::I64 && ct != Type::Unknown {
                    self.diagnostics.push(Diagnostic {
                        code: "E0305",
                        severity: "error",
                        span: count.span(),
                        message: format!(
                            "La taille d'un `vec` doit être de type `i64`, trouvé `{}`",
                            ct.to_kora()
                        ),
                        hint: Some("Passez un entier (`i64`) comme nombre d'éléments.".to_string()),
                        patch_line: None,
                        patch_with: None,
                    });
                }
                if !type_compatible(elem_ty, &it) {
                    self.diagnostics.push(Diagnostic {
                        code: "E0303",
                        severity: "error",
                        span: init.span(),
                        message: format!(
                            "`vec[{}]` initialisé avec une valeur de type `{}`",
                            elem_ty.to_kora(),
                            it.to_kora()
                        ),
                        hint: Some("Changez le type du `vec` ou la valeur d'initialisation.".to_string()),
                        patch_line: None,
                        patch_with: None,
                    });
                }
                Type::Array(Box::new(elem_ty.clone()))
            }
        }
    }
}

fn stmt_has_io(stmt: &Stmt) -> bool {
    match stmt {
        Stmt::Expr { expr, .. } => expr_has_io(expr),
        Stmt::Let { value, .. } | Stmt::Assign { value, .. } => expr_has_io(value),
        Stmt::Destructure { value, .. } => expr_has_io(value),
        Stmt::If {
            cond,
            then_body,
            else_body,
            ..
        } => {
            expr_has_io(cond)
                || then_body.iter().any(stmt_has_io)
                || else_body.iter().any(stmt_has_io)
        }
        Stmt::While { cond, body, .. } => expr_has_io(cond) || body.iter().any(stmt_has_io),
        Stmt::ForRange {
            start, end, body, ..
        } => expr_has_io(start) || expr_has_io(end) || body.iter().any(stmt_has_io),
        Stmt::ForIn { iter, body, .. } => expr_has_io(iter) || body.iter().any(stmt_has_io),
        Stmt::Match { scrutinee, arms, .. } => expr_has_io(scrutinee) || arms.iter().any(|a| a.body.iter().any(stmt_has_io)),
        Stmt::Region { body, .. } | Stmt::Defer { body, .. } => body.iter().any(stmt_has_io),
        Stmt::Return { value, .. } => value.as_ref().map(expr_has_io).unwrap_or(false),
        Stmt::Break(_) | Stmt::Continue(_) => false,
    }
}

fn expr_has_io(expr: &Expr) -> bool {
    match expr {
        Expr::Call { name, args, .. } => {
            name == "print"
                || name == "clock_ms"
                || name == "now_ms"
                || name == "sleep_ms"
                || name == "arg_count"
                || name == "arg_int"
                || name == "arg_str"
                || name == "read_file"
                || name == "write_file"
                || name == "file_exists"
                || name == "delete_file"
                || name == "env_get"
                || name == "input"
                || name == "random_int"
                || name == "random_f64"
                || name == "unix_ms"
                || name == "net_connect"
                || name == "net_send"
                || name == "net_recv"
                || name == "net_close"
                || args.iter().any(expr_has_io)
        }
        Expr::Binary { lhs, rhs, .. } => expr_has_io(lhs) || expr_has_io(rhs),
        Expr::Unary { rhs, .. } => expr_has_io(rhs),
        Expr::Cast { expr, .. } => expr_has_io(expr),
        Expr::EnumCtor { args, .. } => args.iter().any(expr_has_io),
        Expr::StructLit { fields, .. } => fields.iter().any(|(_, v, _)| expr_has_io(v)),
        Expr::Tuple { elems, .. } => elems.iter().any(expr_has_io),
        Expr::Slice { obj, start, end, .. } => expr_has_io(obj) || expr_has_io(start) || expr_has_io(end),
        Expr::Lambda { body, .. } => expr_has_io(body),
        Expr::Interp { parts, .. } => parts.iter().any(|p| matches!(p, InterpPart::Expr(e) if expr_has_io(e))),
        Expr::Field { obj, .. } => expr_has_io(obj),
        Expr::Index { obj, index, .. } => expr_has_io(obj) || expr_has_io(index),
        Expr::TableNew { count, .. } => expr_has_io(count),
        Expr::VecNew { count, init, .. } => expr_has_io(count) || expr_has_io(init),
        _ => false,
    }
}
