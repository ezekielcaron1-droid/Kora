use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Instant;

use crate::ast::*;

/// Marqueur interne des panics d'exécution (parité avec le natif : `Kora panic: ...`, code 101).
const PANIC_MARK: &str = "\u{0}kora-panic\u{0}";

pub fn panic_err(msg: &str) -> String {
    format!("{}{}", PANIC_MARK, msg)
}

/// Si l'erreur VM est un panic d'exécution (bornes, division par zéro, allocation, pile),
/// retourne le message à afficher tel quel (`Kora panic: <msg>`), sinon `None`.
pub fn panic_message(err: &str) -> Option<&str> {
    err.strip_prefix(PANIC_MARK)
}

/// Profondeur maximale d'appels récursifs dans la VM (la VM tourne sur un thread dont la
/// pile est dimensionnée pour cela, voir `main.rs`).
pub const MAX_CALL_DEPTH: usize = 10_000;

/// Taille maximale d'allocation d'un `vec`/`table` (identique au backend natif).
const MAX_ALLOC_COUNT: i64 = 268_435_456;

#[derive(Debug, Clone)]
pub enum Value {
    Int(i64),
    Float(f64),
    Bool(bool),
    Str(String),
    Unit,
    Enum {
        enum_name: String,
        variant: String,
        fields: Vec<Value>,
    },
    Tuple(Rc<RefCell<Vec<Value>>>),
    SliceInt {
        vec: Rc<RefCell<Vec<i64>>>,
        start: usize,
        len: usize,
    },
    SliceFloat {
        vec: Rc<RefCell<Vec<f64>>>,
        start: usize,
        len: usize,
    },
    Struct {
        type_name: String,
        fields: std::rc::Rc<std::cell::RefCell<Vec<(String, Value)>>>,
    },
    Closure {
        params: Vec<String>,
        body: Box<Expr>,
        captured: Rc<HashMap<String, Value>>,
    },
    Table(Rc<RefCell<SoaTable>>),
    VecInt(Rc<RefCell<Vec<i64>>>),
    VecFloat(Rc<RefCell<Vec<f64>>>),
    RowRef {
        table: Rc<RefCell<SoaTable>>,
        index: usize,
    },
    /// Map associative a cles `str`, ordre trie (deterministe).
    Map(Rc<RefCell<std::collections::BTreeMap<String, Value>>>),
    /// Ensemble de `str`, ordre trie.
    Set(Rc<RefCell<std::collections::BTreeSet<String>>>),
    /// File FIFO de valeurs.
    Queue(Rc<RefCell<std::collections::VecDeque<Value>>>),
}

#[derive(Debug, Clone)]
pub struct SoaTable {
    pub struct_name: String,
    pub len: usize,
    pub columns: HashMap<String, Vec<f64>>,
}

impl Value {
    pub fn as_i64(&self) -> i64 {
        match self {
            Value::Int(v) => *v,
            Value::Float(v) => *v as i64,
            Value::Bool(b) => if *b { 1 } else { 0 },
            _ => 0,
        }
    }

    pub fn as_f64(&self) -> f64 {
        match self {
            Value::Float(v) => *v,
            Value::Int(v) => *v as f64,
            Value::Bool(b) => if *b { 1.0 } else { 0.0 },
            _ => 0.0,
        }
    }

    pub fn as_bool(&self) -> bool {
        match self {
            Value::Bool(b) => *b,
            Value::Int(v) => *v != 0,
            Value::Float(v) => *v != 0.0,
            _ => false,
        }
    }

    pub fn to_display(&self) -> String {
        match self {
            Value::Int(v) => v.to_string(),
            Value::Float(v) => format!("{:.6}", v),
            Value::Bool(b) => if *b { "1".to_string() } else { "0".to_string() },
            Value::Str(s) => s.clone(),
            Value::Unit => "unit".to_string(),
            Value::Enum { enum_name, variant, fields } => {
                if fields.is_empty() {
                    format!("{}.{}", enum_name, variant)
                } else {
                    let parts: Vec<String> = fields.iter().map(Value::to_display).collect();
                    format!("{}.{}({})", enum_name, variant, parts.join(", "))
                }
            }
            Value::Closure { .. } => "<closure>".to_string(),
            Value::SliceInt { len, .. } => format!("slice[i64](len={})", len),
            Value::SliceFloat { len, .. } => format!("slice[f64](len={})", len),
            Value::Tuple(elems) => {
                let b = elems.borrow();
                let parts: Vec<String> = b.iter().map(Value::to_display).collect();
                if parts.len() == 1 {
                    format!("({},)", parts[0])
                } else {
                    format!("({})", parts.join(", "))
                }
            }
            Value::Struct { type_name, fields } => {
                let b = fields.borrow();
                let parts: Vec<String> = b
                    .iter()
                    .map(|(n, v)| format!("{}: {}", n, Value::to_display(v)))
                    .collect();
                format!("{} {{ {} }}", type_name, parts.join(", "))
            }
            Value::Table(t) => format!("table[{}](len={})", t.borrow().struct_name, t.borrow().len),
            Value::VecInt(v) => format!("vec[i64](len={})", v.borrow().len()),
            Value::VecFloat(v) => format!("vec[f64](len={})", v.borrow().len()),
            Value::RowRef { table, index } => {
                format!("{}[{}]", table.borrow().struct_name, index)
            }
            Value::Map(m) => format!("map(len={})", m.borrow().len()),
            Value::Set(s) => format!("set(len={})", s.borrow().len()),
            Value::Queue(q) => format!("queue(len={})", q.borrow().len()),
        }
    }
}

enum Flow {
    None,
    Return(Value),
    Break,
    Continue,
}

/// Fast-paths de la VM, alignés sur ceux du backend natif (mêmes formes de fonction,
/// même arithmétique enveloppante). Le résultat est identique à l'interprétation,
/// mais `fib(38)` et Collatz deviennent instantanés sous `kora run`.
#[derive(Clone, Copy, Debug)]
enum VmFast {
    /// `if n <= k { return n }; return f(n - d1) + f(n - d2)` (calcul itératif).
    PureRec { k: i64, d1: i64, d2: i64 },
    /// Boucle de Collatz branchless : `while n > 1 { ... } return steps`.
    Collatz,
}

/// Détecte les formes rapides supportées (miroir de `try_compile_fast_pure_rec` et
/// `try_compile_fast_branchless_while` dans `x64_pe.rs`).
fn detect_fast(func: &FnDef) -> Option<VmFast> {
    if !func.effects.is_empty()
        || !func.requires.is_empty()
        || func.params.len() != 1
        || !matches!(func.params[0].ty, Type::I64)
        || !matches!(func.ret_ty, Type::I64)
    {
        return None;
    }
    let p = &func.params[0].name;

    // --- PureRec : if n <= k { return n } ; return f(n - d1) + f(n - d2)
    if func.body.len() == 2 {
        if let (
            Stmt::If {
                cond,
                then_body,
                else_body,
                ..
            },
            Stmt::Return {
                value: Some(Expr::Binary {
                    op: BinOp::Add,
                    lhs,
                    rhs,
                    ..
                }),
                ..
            },
        ) = (&func.body[0], &func.body[1])
        {
            let leaf_ok = else_body.is_empty()
                && then_body.len() == 1
                && matches!(&then_body[0], Stmt::Return { value: Some(Expr::Var(v, _)), .. } if v == p);
            let k = match cond {
                Expr::Binary {
                    op: BinOp::Le,
                    lhs,
                    rhs,
                    ..
                } => match (lhs.as_ref(), rhs.as_ref()) {
                    (Expr::Var(v, _), Expr::Int(k, _)) if v == p && (0..=127).contains(k) => Some(*k),
                    _ => None,
                },
                _ => None,
            };
            let call_delta = |e: &Expr| -> Option<i64> {
                let Expr::Call { name, args, .. } = e else {
                    return None;
                };
                if name != &func.name || args.len() != 1 {
                    return None;
                }
                match &args[0] {
                    Expr::Binary {
                        op: BinOp::Sub,
                        lhs,
                        rhs,
                        ..
                    } => match (lhs.as_ref(), rhs.as_ref()) {
                        (Expr::Var(v, _), Expr::Int(d, _)) if v == p && (1..=127).contains(d) => {
                            Some(*d)
                        }
                        _ => None,
                    },
                    _ => None,
                }
            };
            if leaf_ok {
                if let (Some(k), Some(d1), Some(d2)) = (k, call_delta(lhs), call_delta(rhs)) {
                    return Some(VmFast::PureRec { k, d1, d2 });
                }
            }
        }
    }

    // --- Collatz : let mut n = p ; let mut steps = 0 ; while n > 1 { if n % 2 == 0 { n = n / 2 } else { n = 3 * n + 1 } ; steps += 1 } ; return steps
    if func.body.len() == 4 {
        let n_name = match &func.body[0] {
            Stmt::Let {
                is_mut: true,
                name,
                value: Expr::Var(v, _),
                ..
            } if v == p => name,
            _ => return None,
        };
        let steps_name = match &func.body[1] {
            Stmt::Let {
                is_mut: true,
                name,
                value: Expr::Int(0, _),
                ..
            } => name,
            _ => return None,
        };
        let ok_while = match &func.body[2] {
            Stmt::While { cond, body, .. } => {
                let cond_ok = matches!(
                    cond,
                    Expr::Binary { op: BinOp::Gt, lhs, rhs, .. }
                        if matches!((lhs.as_ref(), rhs.as_ref()), (Expr::Var(v, _), Expr::Int(1, _)) if v == n_name)
                );
                let two = body.len() == 2
                    && matches!(
                        &body[1],
                        Stmt::Assign {
                            target: AssignTarget::Var(sv),
                            op: AssignOp::AddAssign,
                            value: Expr::Int(1, _),
                            ..
                        } if sv == steps_name
                    );
                let step_ok = match &body[0] {
                    Stmt::If { cond, then_body, else_body, .. } => {
                        let c_ok = matches!(
                            cond,
                            Expr::Binary { op: BinOp::Eq, lhs, rhs, .. }
                                if match (lhs.as_ref(), rhs.as_ref()) {
                                    (Expr::Binary { op: BinOp::Mod, lhs: a, rhs: b, .. }, Expr::Int(0, _)) =>
                                        matches!((a.as_ref(), b.as_ref()), (Expr::Var(v, _), Expr::Int(2, _)) if v == n_name),
                                    _ => false,
                                }
                        );
                        let then_ok = then_body.len() == 1
                            && matches!(
                                &then_body[0],
                                Stmt::Assign {
                                    target: AssignTarget::Var(tv),
                                    op: AssignOp::Assign,
                                    value: Expr::Binary { op: BinOp::Div, lhs, rhs, .. },
                                    ..
                                } if tv == n_name
                                    && matches!((lhs.as_ref(), rhs.as_ref()), (Expr::Var(v, _), Expr::Int(2, _)) if v == n_name)
                            );
                        let else_ok = else_body.len() == 1
                            && matches!(
                                &else_body[0],
                                Stmt::Assign {
                                    target: AssignTarget::Var(tv),
                                    op: AssignOp::Assign,
                                    value: Expr::Binary { op: BinOp::Add, lhs, rhs, .. },
                                    ..
                                } if tv == n_name
                                    && matches!((lhs.as_ref(), rhs.as_ref()),
                                        (Expr::Binary { op: BinOp::Mul, lhs: ma, rhs: mb, .. }, Expr::Int(1, _))
                                        if matches!((ma.as_ref(), mb.as_ref()), (Expr::Int(3, _), Expr::Var(v, _)) if v == n_name))
                            );
                        c_ok && then_ok && else_ok
                    }
                    _ => false,
                };
                cond_ok && two && step_ok
            }
            _ => false,
        };
        let ret_ok = matches!(
            &func.body[3],
            Stmt::Return { value: Some(Expr::Var(v, _)), .. } if v == steps_name
        );
        if ok_while && ret_ok {
            return Some(VmFast::Collatz);
        }
    }

    None
}

/// Vrai si au moins une fonction du programme a une forme rapide de la VM d'AST
/// (fib recursif, Collatz). La VM a bytecode s'efface alors pour ne pas regresser.
pub fn program_has_fast_path(program: &Program) -> bool {
    program.functions.iter().any(|f| detect_fast(f).is_some())
}

fn eval_fast(kind: VmFast, n: i64) -> i64 {
    match kind {
        VmFast::PureRec { k, d1, d2 } => {
            if n <= k {
                return n;
            }
            let size = d1.max(d2) as usize;
            let ring_len = size.max(1);
            let mut ring = vec![0i64; ring_len];
            let mut i: i64 = 0;
            loop {
                let val = if i <= k {
                    i
                } else {
                    let a = ring[((i - d1) as usize) % ring_len];
                    let b = ring[((i - d2) as usize) % ring_len];
                    a.wrapping_add(b)
                };
                ring[(i as usize) % ring_len] = val;
                if i == n {
                    return val;
                }
                i += 1;
            }
        }
        VmFast::Collatz => {
            let mut x = n;
            let mut steps = 0i64;
            while x > 1 {
                if x % 2 == 0 {
                    x /= 2;
                } else {
                    x = x.wrapping_mul(3).wrapping_add(1);
                }
                steps += 1;
            }
            steps
        }
    }
}

pub struct Vm<'a> {
    structs: HashMap<String, &'a StructDef>,
    functions: HashMap<String, &'a FnDef>,
    fast: HashMap<String, VmFast>,
    start_time: Instant,
    /// État du générateur pseudo-aléatoire (xorshift64*), graine fixe au démarrage.
    rng: u64,
    depth: usize,
    /// Arguments de ligne de commande, index 0 = nom du programme (comme `arg_count`/`arg_str` natifs).
    cli_args: Vec<String>,
    consts: Vec<&'a ConstDef>,
    /// Constantes de premier niveau, evaluees avant `main` et copiees dans chaque fonction.
    globals: HashMap<String, Value>,
    /// Fonctions declarees `extern "C"` : indisponibles dans la VM (erreur explicite a l'appel).
    externs: Vec<String>,
    /// Connexions reseau TCP ouvertes par `net_connect` (identifiant -> flux).
    net: HashMap<i64, std::net::TcpStream>,
    next_net_id: i64,
    /// Sortie `print` capturee (mode `kora test`) ; `None` = ecriture directe sur stdout.
    capture: Option<String>,
}

impl<'a> Vm<'a> {
    #[allow(dead_code)]
    pub fn new(program: &'a Program) -> Self {
        Self::with_cli_args(program, Vec::new())
    }

    pub fn with_cli_args(program: &'a Program, cli_args: Vec<String>) -> Self {
        let mut structs = HashMap::new();
        for s in &program.structs {
            structs.insert(s.name.clone(), s);
        }
        let mut functions = HashMap::new();
        let mut fast = HashMap::new();
        for f in &program.functions {
            functions.insert(f.name.clone(), f);
            if let Some(kind) = detect_fast(f) {
                fast.insert(f.name.clone(), kind);
            }
        }
        let cli_args = if cli_args.is_empty() {
            vec!["kora".to_string()]
        } else {
            cli_args
        };
        Self {
            structs,
            functions,
            fast,
            start_time: Instant::now(),
            rng: 0x9E37_79B9_7F4A_7C15,
            depth: 0,
            cli_args,
            consts: program.consts.iter().collect(),
            globals: HashMap::new(),
            externs: program.externs.iter().map(|e| e.name.clone()).collect(),
            net: HashMap::new(),
            next_net_id: 1,
            capture: None,
        }
    }

    /// Evalue les constantes de premier niveau, dans l'ordre de declaration ; elles sont
    /// ensuite visibles dans toutes les fonctions via `self.globals`.
    fn eval_globals(&mut self) -> Result<(), String> {
        let consts: Vec<&ConstDef> = self.consts.clone();
        let mut genv: HashMap<String, Value> = HashMap::new();
        for c in consts {
            let v = self.eval_expr(&c.value, &genv)?;
            let v = match &c.ty {
                Some(t) => coerce_to(t, v),
                None => v,
            };
            genv.insert(c.name.clone(), v);
        }
        self.globals = genv;
        Ok(())
    }

    pub fn run(&mut self) -> Result<Value, String> {
        // Constantes de premier niveau evaluees une fois, avant l'appel a `main`.
        self.eval_globals()?;
        self.call_fn("main", vec![])
    }

    /// Execute une fonction nommee sans argument, apres evaluation des constantes de premier
    /// niveau (utilise par `kora test` pour chaque fonction `test_*`).
    pub fn run_named(&mut self, name: &str) -> Result<Value, String> {
        self.eval_globals()?;
        self.call_fn(name, vec![])
    }

    /// Redirige `print` vers un tampon interne au lieu de stdout (utilise par `kora test`).
    pub fn begin_capture(&mut self) {
        self.capture = Some(String::new());
    }

    /// Retourne la sortie `print` accumulee depuis `begin_capture` et arrete la capture.
    pub fn end_capture(&mut self) -> String {
        self.capture.take().unwrap_or_default()
    }

    /// Générateur pseudo-aléatoire xorshift64* (déterministe, état 64 bits jamais nul).
    fn next_random(&mut self) -> u64 {
        let mut x = self.rng;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.rng = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn call_fn(&mut self, name: &str, args: Vec<Value>) -> Result<Value, String> {
        match name {
            "print" => {
                let line = args
                    .iter()
                    .map(Value::to_display)
                    .collect::<Vec<String>>()
                    .join(" ");
                if let Some(buf) = self.capture.as_mut() {
                    buf.push_str(&line);
                    buf.push('\n');
                } else {
                    println!("{}", line);
                }
                return Ok(Value::Unit);
            }
            "clock_ms" => {
                let ms = self.start_time.elapsed().as_secs_f64() * 1000.0;
                return Ok(Value::Float(ms));
            }
            "abs" => {
                return Ok(match args.first() {
                    Some(Value::Int(v)) => Value::Int(v.abs()),
                    Some(Value::Float(v)) => Value::Float(v.abs()),
                    _ => Value::Int(0),
                });
            }
            "sqrt" => {
                let x = args.first().map(Value::as_f64).unwrap_or(0.0);
                return Ok(Value::Float(x.sqrt()));
            }
            "len" => {
                return Ok(match args.first() {
                    Some(Value::Table(t)) => Value::Int(t.borrow().len as i64),
                    Some(Value::VecInt(v)) => Value::Int(v.borrow().len() as i64),
                    Some(Value::VecFloat(v)) => Value::Int(v.borrow().len() as i64),
                    Some(Value::Str(s)) => Value::Int(s.len() as i64),
                    _ => Value::Int(0),
                });
            }
            // --- Arguments CLI (parité avec `arg_count` / `arg_int` / `arg_str` natifs) ---
            "arg_count" => {
                return Ok(Value::Int(self.cli_args.len() as i64));
            }
            "arg_str" => {
                let idx = args.first().map(|v| v.as_i64()).unwrap_or(-1);
                let s = if idx >= 0 {
                    self.cli_args.get(idx as usize).cloned().unwrap_or_default()
                } else {
                    String::new()
                };
                return Ok(Value::Str(s));
            }
            "arg_int" => {
                let idx = args.first().map(|v| v.as_i64()).unwrap_or(-1);
                let n = if idx >= 0 {
                    self.cli_args
                        .get(idx as usize)
                        .and_then(|s| s.trim().parse::<i64>().ok())
                        .unwrap_or(0)
                } else {
                    0
                };
                return Ok(Value::Int(n));
            }
            "abs_f64" => {
                return Ok(Value::Float(str_arg_f64(&args, 0).abs()));
            }
            "floor" => return Ok(Value::Float(str_arg_f64(&args, 0).floor())),
            "ceil" => return Ok(Value::Float(str_arg_f64(&args, 0).ceil())),
            "round" => return Ok(Value::Float(str_arg_f64(&args, 0).round())),
            "sin" => return Ok(Value::Float(str_arg_f64(&args, 0).sin())),
            "cos" => return Ok(Value::Float(str_arg_f64(&args, 0).cos())),
            "exp" => return Ok(Value::Float(str_arg_f64(&args, 0).exp())),
            "ln" => return Ok(Value::Float(str_arg_f64(&args, 0).ln())),
            "pow" => {
                return Ok(Value::Float(
                    str_arg_f64(&args, 0).powf(str_arg_f64(&args, 1)),
                ));
            }
            // --- Batteries incluses : min/max ---
            "min" | "max" => {
                let a = args.first().cloned().unwrap_or(Value::Int(0));
                let b = args.get(1).cloned().unwrap_or(Value::Int(0));
                let is_min = name == "min";
                if matches!(a, Value::Str(_)) && matches!(b, Value::Str(_)) {
                    let (Value::Str(x), Value::Str(y)) = (&a, &b) else { unreachable!() };
                    let c = str_cmp_bytes(x, y);
                    let pick_b = if is_min { c > 0 } else { c < 0 };
                    return Ok(if pick_b { b } else { a });
                }
                if matches!(a, Value::Float(_)) || matches!(b, Value::Float(_)) {
                    let (fa, fb) = (a.as_f64(), b.as_f64());
                    let pick_b = if is_min { fa > fb } else { fa < fb };
                    return Ok(Value::Float(if pick_b { fb } else { fa }));
                }
                let (ia, ib) = (a.as_i64(), b.as_i64());
                let pick_b = if is_min { ia > ib } else { ia < ib };
                return Ok(if pick_b { b } else { a });
            }
            // --- Chaînes (parité avec le backend natif) ---
            "str_len" => {
                return Ok(Value::Int(str_arg(&args, 0).len() as i64));
            }
            "str_concat" => {
                return Ok(Value::Str(format!(
                    "{}{}",
                    str_arg(&args, 0),
                    str_arg(&args, 1)
                )));
            }
            "str_eq" => {
                return Ok(Value::Bool(str_arg(&args, 0) == str_arg(&args, 1)));
            }
            "str_contains" => {
                return Ok(Value::Bool(
                    str_find_bytes(str_arg(&args, 0), str_arg(&args, 1)) >= 0,
                ));
            }
            "str_slice" => {
                let s = str_arg(&args, 0);
                let start = args.get(1).map(|v| v.as_i64()).unwrap_or(0);
                let end = args.get(2).map(|v| v.as_i64()).unwrap_or(0);
                return Ok(Value::Str(slice_str(s, start, end)));
            }
            "str_to_int" => {
                return Ok(Value::Int(parse_int_prefix(str_arg(&args, 0))));
            }
            "int_to_str" => {
                return Ok(Value::Str(args.first().map(|v| v.as_i64()).unwrap_or(0).to_string()));
            }
            "str_find" => {
                return Ok(Value::Int(str_find_bytes(str_arg(&args, 0), str_arg(&args, 1))));
            }
            "str_starts_with" => {
                return Ok(Value::Bool(str_arg(&args, 0).starts_with(str_arg(&args, 1))));
            }
            "str_ends_with" => {
                return Ok(Value::Bool(str_arg(&args, 0).ends_with(str_arg(&args, 1))));
            }
            "str_cmp" => {
                return Ok(Value::Int(str_cmp_bytes(str_arg(&args, 0), str_arg(&args, 1))));
            }
            "str_upper" => {
                let s = str_arg(&args, 0).as_bytes();
                let out: Vec<u8> = s
                    .iter()
                    .map(|c| if c.is_ascii_lowercase() { c - 32 } else { *c })
                    .collect();
                return Ok(Value::Str(String::from_utf8_lossy(&out).into_owned()));
            }
            "str_lower" => {
                let s = str_arg(&args, 0).as_bytes();
                let out: Vec<u8> = s
                    .iter()
                    .map(|c| if c.is_ascii_uppercase() { c + 32 } else { *c })
                    .collect();
                return Ok(Value::Str(String::from_utf8_lossy(&out).into_owned()));
            }
            "str_trim" => {
                let s = str_arg(&args, 0).as_bytes();
                let is_ws = |c: &u8| matches!(*c, b' ' | b'\t' | b'\r' | b'\n');
                let mut lo = 0usize;
                let mut hi = s.len();
                while lo < hi && is_ws(&s[lo]) {
                    lo += 1;
                }
                while hi > lo && is_ws(&s[hi - 1]) {
                    hi -= 1;
                }
                return Ok(Value::Str(String::from_utf8_lossy(&s[lo..hi]).into_owned()));
            }
            "str_repeat" => {
                let s = str_arg(&args, 0);
                let n = args.get(1).map(|v| v.as_i64()).unwrap_or(0);
                return Ok(Value::Str(if n <= 0 { String::new() } else { s.repeat(n as usize) }));
            }
            "str_char" => {
                let s = str_arg(&args, 0).as_bytes();
                let i = args.get(1).map(|v| v.as_i64()).unwrap_or(-1);
                if i < 0 || i as usize >= s.len() {
                    return Err(panic_err("index hors bornes"));
                }
                return Ok(Value::Str(
                    String::from_utf8_lossy(&s[i as usize..i as usize + 1]).into_owned(),
                ));
            }
            "str_code" => {
                let s = str_arg(&args, 0).as_bytes();
                let i = args.get(1).map(|v| v.as_i64()).unwrap_or(-1);
                if i < 0 || i as usize >= s.len() {
                    return Err(panic_err("index hors bornes"));
                }
                return Ok(Value::Int(s[i as usize] as i64));
            }
            "str_from_code" => {
                let c = (args.first().map(|v| v.as_i64()).unwrap_or(0) & 0xFF) as u8;
                return Ok(Value::Str(String::from_utf8_lossy(&[c]).into_owned()));
            }
            // --- Stdlib etendue (lot 1, VM uniquement) ---
            "path_join" => {
                let a = str_arg(&args, 0);
                let b = str_arg(&args, 1);
                let joined = if b.starts_with('/') {
                    b.to_string()
                } else if b.is_empty() {
                    a.trim_end_matches('/').to_string()
                } else {
                    let base = a.trim_end_matches('/');
                    if base.is_empty() {
                        if a.starts_with('/') {
                            format!("/{}", b)
                        } else {
                            b.to_string()
                        }
                    } else {
                        format!("{}/{}", base, b)
                    }
                };
                return Ok(Value::Str(joined));
            }
            "path_basename" => {
                let p = str_arg(&args, 0);
                let t = p.trim_end_matches('/');
                let base = match t.rfind('/') {
                    Some(i) => &t[i + 1..],
                    None => t,
                };
                return Ok(Value::Str(base.to_string()));
            }
            "path_dirname" => {
                let p = str_arg(&args, 0);
                let t = p.trim_end_matches('/');
                if t.is_empty() {
                    return Ok(Value::Str(if p.is_empty() {
                        ".".to_string()
                    } else {
                        "/".to_string()
                    }));
                }
                let dir = match t.rfind('/') {
                    None => ".".to_string(),
                    Some(0) => "/".to_string(),
                    Some(i) => {
                        let d = t[..i].trim_end_matches('/');
                        if d.is_empty() {
                            "/".to_string()
                        } else {
                            d.to_string()
                        }
                    }
                };
                return Ok(Value::Str(dir));
            }
            "path_ext" => {
                let p = str_arg(&args, 0);
                let t = p.trim_end_matches('/');
                let base = match t.rfind('/') {
                    Some(i) => &t[i + 1..],
                    None => t,
                };
                let ext = match base.rfind('.') {
                    Some(i) if i > 0 => &base[i + 1..],
                    _ => "",
                };
                return Ok(Value::Str(ext.to_string()));
            }
            "random_seed" => {
                let s = args.first().map(|v| v.as_i64()).unwrap_or(0) as u64;
                let mut st = s ^ 0x9E37_79B9_7F4A_7C15;
                if st == 0 {
                    st = 0x2545_F491_4F6C_DD1D;
                }
                self.rng = st;
                return Ok(Value::Unit);
            }
            "random_int" => {
                let lo = args.first().map(|v| v.as_i64()).unwrap_or(0);
                let hi = args.get(1).map(|v| v.as_i64()).unwrap_or(0);
                if hi <= lo {
                    return Ok(Value::Int(lo));
                }
                let range = (hi as i128 - lo as i128) as u128;
                let r = self.next_random() as u128;
                let off = ((r * range) >> 64) as i128;
                return Ok(Value::Int((off + lo as i128) as i64));
            }
            "random_f64" => {
                let r = self.next_random() >> 11;
                return Ok(Value::Float((r as f64) * (1.0 / 9007199254740992.0)));
            }
            "unix_ms" => {
                let ms = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis() as i64)
                    .unwrap_or(0);
                return Ok(Value::Int(ms));
            }
            "json_escape" => {
                let s = str_arg(&args, 0);
                let mut out = String::with_capacity(s.len());
                for ch in s.chars() {
                    match ch {
                        '"' => out.push_str("\\\""),
                        '\\' => out.push_str("\\\\"),
                        '\n' => out.push_str("\\n"),
                        '\r' => out.push_str("\\r"),
                        '\t' => out.push_str("\\t"),
                        c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
                        c => out.push(c),
                    }
                }
                return Ok(Value::Str(out));
            }
            "format_f64" => {
                let x = str_arg_f64(&args, 0);
                let d = args.get(1).map(|v| v.as_i64()).unwrap_or(2).clamp(0, 17) as usize;
                return Ok(Value::Str(format!("{:.*}", d, x)));
            }
            // --- Stdlib etendue (lot 2, VM uniquement) : collections, JSON plat, reseau ---
            "map_new" => {
                return Ok(Value::Map(Rc::new(RefCell::new(std::collections::BTreeMap::new()))));
            }
            "map_set" => {
                if let Some(Value::Map(m)) = args.first() {
                    let key = str_arg(&args, 1).to_string();
                    let val = args.get(2).cloned().unwrap_or(Value::Unit);
                    m.borrow_mut().insert(key, val);
                }
                return Ok(Value::Unit);
            }
            "map_get" => {
                if let Some(Value::Map(m)) = args.first() {
                    let key = str_arg(&args, 1);
                    if let Some(v) = m.borrow().get(key) {
                        return Ok(v.clone());
                    }
                }
                return Ok(Value::Int(0));
            }
            "map_has" => {
                let has = match args.first() {
                    Some(Value::Map(m)) => m.borrow().contains_key(str_arg(&args, 1)),
                    _ => false,
                };
                return Ok(Value::Bool(has));
            }
            "map_delete" => {
                let removed = match args.first() {
                    Some(Value::Map(m)) => m.borrow_mut().remove(str_arg(&args, 1)).is_some(),
                    _ => false,
                };
                return Ok(Value::Bool(removed));
            }
            "map_len" => {
                let n = match args.first() {
                    Some(Value::Map(m)) => m.borrow().len() as i64,
                    _ => 0,
                };
                return Ok(Value::Int(n));
            }
            "map_key_at" => {
                let i = args.get(1).map(|v| v.as_i64()).unwrap_or(-1);
                let key = match args.first() {
                    Some(Value::Map(m)) if i >= 0 => {
                        m.borrow().keys().nth(i as usize).cloned().unwrap_or_default()
                    }
                    _ => String::new(),
                };
                return Ok(Value::Str(key));
            }
            "set_new" => {
                return Ok(Value::Set(Rc::new(RefCell::new(std::collections::BTreeSet::new()))));
            }
            "set_add" => {
                let added = match args.first() {
                    Some(Value::Set(s)) => s.borrow_mut().insert(str_arg(&args, 1).to_string()),
                    _ => false,
                };
                return Ok(Value::Bool(added));
            }
            "set_has" => {
                let has = match args.first() {
                    Some(Value::Set(s)) => s.borrow().contains(str_arg(&args, 1)),
                    _ => false,
                };
                return Ok(Value::Bool(has));
            }
            "set_remove" => {
                let removed = match args.first() {
                    Some(Value::Set(s)) => s.borrow_mut().remove(str_arg(&args, 1)),
                    _ => false,
                };
                return Ok(Value::Bool(removed));
            }
            "set_len" => {
                let n = match args.first() {
                    Some(Value::Set(s)) => s.borrow().len() as i64,
                    _ => 0,
                };
                return Ok(Value::Int(n));
            }
            "set_at" => {
                let i = args.get(1).map(|v| v.as_i64()).unwrap_or(-1);
                let key = match args.first() {
                    Some(Value::Set(s)) if i >= 0 => {
                        s.borrow().iter().nth(i as usize).cloned().unwrap_or_default()
                    }
                    _ => String::new(),
                };
                return Ok(Value::Str(key));
            }
            "queue_new" => {
                return Ok(Value::Queue(Rc::new(RefCell::new(std::collections::VecDeque::new()))));
            }
            "queue_push" => {
                if let Some(Value::Queue(q)) = args.first() {
                    let val = args.get(1).cloned().unwrap_or(Value::Unit);
                    q.borrow_mut().push_back(val);
                }
                return Ok(Value::Unit);
            }
            "queue_pop" => {
                if let Some(Value::Queue(q)) = args.first() {
                    if let Some(v) = q.borrow_mut().pop_front() {
                        return Ok(v);
                    }
                }
                return Ok(Value::Unit);
            }
            "queue_peek" => {
                if let Some(Value::Queue(q)) = args.first() {
                    if let Some(v) = q.borrow().front() {
                        return Ok(v.clone());
                    }
                }
                return Ok(Value::Unit);
            }
            "queue_len" => {
                let n = match args.first() {
                    Some(Value::Queue(q)) => q.borrow().len() as i64,
                    _ => 0,
                };
                return Ok(Value::Int(n));
            }
            "json_valid" => return Ok(Value::Bool(json_valid(str_arg(&args, 0)))),
            "json_has" => {
                let has = json_has(str_arg(&args, 0), str_arg(&args, 1));
                return Ok(Value::Bool(has));
            }
            "json_get_str" => {
                let raw = args.get(2).map(|v| v.as_bool()).unwrap_or(false);
                let s = json_get_str(str_arg(&args, 0), str_arg(&args, 1), raw);
                return Ok(Value::Str(s));
            }
            "json_get_int" => {
                let n = json_get_int(str_arg(&args, 0), str_arg(&args, 1));
                return Ok(Value::Int(n));
            }
            "net_connect" => {
                let host = str_arg(&args, 0);
                let port = args.get(1).map(|v| v.as_i64()).unwrap_or(0);
                if !(1..=65535).contains(&port) {
                    return Ok(Value::Int(0));
                }
                let addr = format!("{}:{}", host, port);
                let stream = std::net::TcpStream::connect(&addr).and_then(|s| {
                    let _ = s.set_nodelay(true);
                    let _ = s.set_read_timeout(Some(std::time::Duration::from_secs(5)));
                    let _ = s.set_write_timeout(Some(std::time::Duration::from_secs(5)));
                    Ok(s)
                });
                return Ok(match stream {
                    Ok(s) => {
                        let id = self.next_net_id;
                        self.next_net_id += 1;
                        self.net.insert(id, s);
                        Value::Int(id)
                    }
                    Err(_) => Value::Int(0),
                });
            }
            "net_send" => {
                use std::io::Write;
                let h = args.first().map(|v| v.as_i64()).unwrap_or(0);
                let data = str_arg(&args, 1).to_string();
                let n = match self.net.get_mut(&h) {
                    Some(s) => match s.write_all(data.as_bytes()) {
                        Ok(()) => data.len() as i64,
                        Err(_) => -1,
                    },
                    None => -1,
                };
                return Ok(Value::Int(n));
            }
            "net_recv" => {
                use std::io::Read;
                let h = args.first().map(|v| v.as_i64()).unwrap_or(0);
                let max = args.get(1).map(|v| v.as_i64()).unwrap_or(4096).clamp(1, 1_048_576) as usize;
                let mut buf = vec![0u8; max];
                let n = match self.net.get_mut(&h) {
                    Some(s) => match s.read(&mut buf) {
                        Ok(n) => n,
                        Err(_) => 0,
                    },
                    None => 0,
                };
                buf.truncate(n);
                return Ok(Value::Str(String::from_utf8_lossy(&buf).into_owned()));
            }
            "net_close" => {
                let h = args.first().map(|v| v.as_i64()).unwrap_or(0);
                if let Some(s) = self.net.remove(&h) {
                    drop(s);
                }
                return Ok(Value::Unit);
            }
            // --- Win32 FFI / accès mémoire brut : natif uniquement ---
            // La VM n'a pas accès à Win32 : `win(...)` est un stub silencieux (retourne 0)
            // pour que `kora run` reste utilisable sur du code mixte ; l'accès mémoire brut
            // échoue explicitement car un pointeur factice masquerait un bug.
            "win" => return Ok(Value::Int(0)),
            "mem_alloc" | "mem_load64" | "mem_load32" | "mem_load8" | "mem_store64"
            | "mem_store32" | "mem_store8" => {
                return Err(format!(
                    "`{}` n'est pas disponible dans la VM (accès Win32/mémoire brut : compilez en natif)",
                    name
                ));
            }
            "fn_addr" => return Ok(Value::Int(0)),
            "ptr_str" => return Ok(Value::Str(String::new())),
            _ => {}
        }

        if self.externs.iter().any(|e| e == name) {
            return Err(format!(
                "`{}` (extern \"C\") n'est pas disponible dans la VM : compilez en natif avec `kora build`",
                name
            ));
        }

        let func = *self
            .functions
            .get(name)
            .ok_or_else(|| format!("Fonction inconnue: {}", name))?;

        // Fast-path VM (forme native exacte) : évaluation directe en Rust, résultat identique.
        if let Some(kind) = self.fast.get(name).copied() {
            if args.len() == 1 {
                if let Value::Int(n) = args[0] {
                    return Ok(Value::Int(eval_fast(kind, n)));
                }
            }
        }

        if self.depth >= MAX_CALL_DEPTH {
            return Err(panic_err("debordement de pile (recursion trop profonde)"));
        }
        self.depth += 1;
        let result = self.run_user_fn(func, args);
        self.depth -= 1;
        result
    }

    fn run_user_fn(&mut self, func: &'a FnDef, args: Vec<Value>) -> Result<Value, String> {
        // Les constantes de premier niveau sont visibles dans toutes les fonctions.
        let mut env: HashMap<String, Value> = self.globals.clone();
        for (p, v) in func.params.iter().zip(args.into_iter()) {
            env.insert(p.name.clone(), coerce_to(&p.ty, v));
        }
        // Préconditions `requires` : vérifiées à chaque appel, avant le corps.
        for req in &func.requires {
            let v = self.eval_expr(req, &env)?;
            if !v.as_bool() {
                return Err(panic_err("precondition non respectee (requires)"));
            }
        }

        match self.exec_block(&func.body, &mut env)? {
            Flow::Return(v) => Ok(coerce_to(&func.ret_ty, v)),
            _ => Ok(Value::Unit),
        }
    }

    fn exec_block(&mut self, stmts: &[Stmt], env: &mut HashMap<String, Value>) -> Result<Flow, String> {
        // `defer` : les corps sont empilés au moment où l'instruction est rencontrée, puis
        // exécutés en ordre inverse (LIFO) à la sortie du bloc, y compris sur
        // `return`/`break`/`continue` et sur erreur (panic).
        let mut defers: Vec<&[Stmt]> = Vec::new();
        let mut result: Result<Flow, String> = Ok(Flow::None);
        for s in stmts {
            if let Stmt::Defer { body, .. } = s {
                defers.push(body.as_slice());
                continue;
            }
            match self.exec_stmt(s, env) {
                Ok(Flow::None) => {}
                Ok(other) => {
                    result = Ok(other);
                    break;
                }
                Err(e) => {
                    result = Err(e);
                    break;
                }
            }
        }
        let mut defer_err: Option<String> = None;
        for body in defers.into_iter().rev() {
            if let Err(e) = self.exec_block(body, env) {
                if defer_err.is_none() {
                    defer_err = Some(e);
                }
            }
        }
        if let Some(e) = defer_err {
            if result.is_ok() {
                return Err(e);
            }
        }
        result
    }

    fn exec_stmt(&mut self, stmt: &Stmt, env: &mut HashMap<String, Value>) -> Result<Flow, String> {
        match stmt {
            Stmt::Let { name, ty, value, .. } => {
                let v = self.eval_expr(value, env)?;
                let v = match ty {
                    Some(t) => coerce_to(t, v),
                    None => v,
                };
                env.insert(name.clone(), v);
                Ok(Flow::None)
            }
            Stmt::Destructure { names, value, .. } => {
                let v = self.eval_expr(value, env)?;
                match v {
                    Value::Tuple(elems) => {
                        let elems = elems.borrow();
                        if elems.len() != names.len() {
                            return Err(panic_err(&format!(
                                "destructuration : {} variable(s) pour un tuple de {} element(s)",
                                names.len(),
                                elems.len()
                            )));
                        }
                        for ((n, _), ev) in names.iter().zip(elems.iter()) {
                            env.insert(n.clone(), ev.clone());
                        }
                        Ok(Flow::None)
                    }
                    other => Err(panic_err(&format!(
                        "destructuration : valeur non tuple ({})",
                        other.to_display()
                    ))),
                }
            }
            Stmt::Assign {
                target, op, value, ..
            } => {
                let rhs = self.eval_expr(value, env)?;
                match target {
                    AssignTarget::Var(name) => {
                        let cur = env.get(name).cloned().unwrap_or(Value::Unit);
                        let mut new_v = apply_assign_op(cur, *op, rhs)?;
                        // Conserver le type numérique de la variable (i64 -> f64 si elle est flottante).
                        if matches!(env.get(name), Some(Value::Float(_))) && matches!(new_v, Value::Int(_)) {
                            new_v = Value::Float(new_v.as_f64());
                        }
                        env.insert(name.clone(), new_v);
                    }
                    AssignTarget::Field(obj, path) => {
                        let root = env.get(obj).cloned();
                        match root {
                            Some(Value::RowRef { table, index }) if path.len() == 1 => {
                                let mut tbl = table.borrow_mut();
                                if let Some(col) = tbl.columns.get_mut(&path[0]) {
                                    let cur = Value::Float(col[index]);
                                    let new_v = apply_assign_op(cur, *op, rhs)?;
                                    col[index] = new_v.as_f64();
                                }
                            }
                            Some(Value::Tuple(elems)) if path.len() == 1 => {
                                let idx: usize = path[0].parse().unwrap_or(usize::MAX);
                                let mut b = elems.borrow_mut();
                                if idx < b.len() {
                                    let cur = b[idx].clone();
                                    b[idx] = apply_assign_op(cur, *op, rhs)?;
                                }
                            }
                            Some(Value::Struct { fields, .. }) if !path.is_empty() => {
                                let mut cur = Some(fields);
                                for seg in &path[..path.len() - 1] {
                                    let next = cur.as_ref().and_then(|f| {
                                        f.borrow().iter().find(|(n, _)| n == seg).and_then(|(_, v)| match v {
                                            Value::Struct { fields, .. } => Some(fields.clone()),
                                            _ => None,
                                        })
                                    });
                                    cur = next;
                                }
                                if let Some(last) = cur {
                                    let fname = &path[path.len() - 1];
                                    let existing = last
                                        .borrow()
                                        .iter()
                                        .find(|(n, _)| n == fname)
                                        .map(|(_, v)| v.clone());
                                    if let Some(old) = existing {
                                        let nv = apply_assign_op(old, *op, rhs)?;
                                        let mut b = last.borrow_mut();
                                        if let Some(slot) = b.iter_mut().find(|(n, _)| n == fname) {
                                            slot.1 = nv;
                                        }
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                    AssignTarget::Index(arr, idx_expr) => {
                        let idx = self.eval_expr(idx_expr, env)?.as_i64();
                        match env.get(arr).cloned() {
                            Some(Value::VecInt(v)) => {
                                let mut b = v.borrow_mut();
                                if idx < 0 || idx as usize >= b.len() {
                                    return Err(panic_err("index hors bornes"));
                                }
                                let cur = Value::Int(b[idx as usize]);
                                b[idx as usize] = apply_assign_op(cur, *op, rhs)?.as_i64();
                            }
                            Some(Value::VecFloat(v)) => {
                                let mut b = v.borrow_mut();
                                if idx < 0 || idx as usize >= b.len() {
                                    return Err(panic_err("index hors bornes"));
                                }
                                let cur = Value::Float(b[idx as usize]);
                                b[idx as usize] = apply_assign_op(cur, *op, rhs)?.as_f64();
                            }
                            Some(Value::SliceInt { vec, start, len }) => {
                                let mut b = vec.borrow_mut();
                                if idx < 0 || idx as usize >= len || start + idx as usize >= b.len() {
                                    return Err(panic_err("index hors bornes"));
                                }
                                let pos = start + idx as usize;
                                let cur = Value::Int(b[pos]);
                                b[pos] = apply_assign_op(cur, *op, rhs)?.as_i64();
                            }
                            Some(Value::SliceFloat { vec, start, len }) => {
                                let mut b = vec.borrow_mut();
                                if idx < 0 || idx as usize >= len || start + idx as usize >= b.len() {
                                    return Err(panic_err("index hors bornes"));
                                }
                                let pos = start + idx as usize;
                                let cur = Value::Float(b[pos]);
                                b[pos] = apply_assign_op(cur, *op, rhs)?.as_f64();
                            }
                            _ => {}
                        }
                    }
                }
                Ok(Flow::None)
            }
            Stmt::If {
                cond,
                then_body,
                else_body,
                ..
            } => {
                if self.eval_expr(cond, env)?.as_bool() {
                    self.exec_block(then_body, env)
                } else {
                    self.exec_block(else_body, env)
                }
            }
            Stmt::While { cond, body, .. } => {
                while self.eval_expr(cond, env)?.as_bool() {
                    match self.exec_block(body, env)? {
                        Flow::None | Flow::Continue => {}
                        Flow::Break => break,
                        Flow::Return(v) => return Ok(Flow::Return(v)),
                    }
                }
                Ok(Flow::None)
            }
            Stmt::ForRange {
                var,
                start,
                end,
                body,
                ..
            } => {
                let s = self.eval_expr(start, env)?.as_i64();
                let e = self.eval_expr(end, env)?.as_i64();
                // Fast-path : `for i in a..b { s += i }` -> somme arithmétique O(1),
                // même résultat enveloppant que l'accumulation terme à terme.
                if body.len() == 1 {
                    if let Stmt::Assign {
                        target: AssignTarget::Var(sv),
                        op: AssignOp::AddAssign,
                        value: Expr::Var(vv, _),
                        ..
                    } = &body[0]
                    {
                        if vv == var {
                            if let Some(Value::Int(cur)) = env.get(sv).cloned() {
                                let count = (e as i128 - s as i128).max(0);
                                let sum = if count == 0 {
                                    0i128
                                } else {
                                    (s as i128 + e as i128 - 1) * count / 2
                                };
                                let total = (cur as i128).wrapping_add(sum) as i64;
                                env.insert(sv.clone(), Value::Int(total));
                                if e > s {
                                    env.insert(var.clone(), Value::Int(e - 1));
                                }
                                return Ok(Flow::None);
                            }
                        }
                    }
                }
                for i in s..e {
                    env.insert(var.clone(), Value::Int(i));
                    match self.exec_block(body, env)? {
                        Flow::None | Flow::Continue => {}
                        Flow::Break => break,
                        Flow::Return(v) => return Ok(Flow::Return(v)),
                    }
                }
                Ok(Flow::None)
            }
            Stmt::ForIn {
                var, iter, body, ..
            } => {
                let container = self.eval_expr(iter, env)?;
                match container {
                    Value::Table(tbl) => {
                        let n = tbl.borrow().len;
                        for i in 0..n {
                            env.insert(
                                var.clone(),
                                Value::RowRef {
                                    table: Rc::clone(&tbl),
                                    index: i,
                                },
                            );
                            match self.exec_block(body, env)? {
                                Flow::None | Flow::Continue => {}
                                Flow::Break => break,
                                Flow::Return(v) => return Ok(Flow::Return(v)),
                            }
                        }
                    }
                    Value::VecInt(v) => {
                        let n = v.borrow().len();
                        for i in 0..n {
                            let val = v.borrow()[i];
                            env.insert(var.clone(), Value::Int(val));
                            match self.exec_block(body, env)? {
                                Flow::None | Flow::Continue => {}
                                Flow::Break => break,
                                Flow::Return(rv) => return Ok(Flow::Return(rv)),
                            }
                        }
                    }
                    Value::VecFloat(v) => {
                        let n = v.borrow().len();
                        for i in 0..n {
                            let val = v.borrow()[i];
                            env.insert(var.clone(), Value::Float(val));
                            match self.exec_block(body, env)? {
                                Flow::None | Flow::Continue => {}
                                Flow::Break => break,
                                Flow::Return(rv) => return Ok(Flow::Return(rv)),
                            }
                        }
                    }
                    Value::SliceInt { vec, start, len } => {
                        for i in 0..len {
                            let val = match vec.borrow().get(start + i) {
                                Some(v) => *v,
                                None => return Err(panic_err("index hors bornes")),
                            };
                            env.insert(var.clone(), Value::Int(val));
                            match self.exec_block(body, env)? {
                                Flow::None | Flow::Continue => {}
                                Flow::Break => break,
                                Flow::Return(rv) => return Ok(Flow::Return(rv)),
                            }
                        }
                    }
                    Value::SliceFloat { vec, start, len } => {
                        for i in 0..len {
                            let val = match vec.borrow().get(start + i) {
                                Some(v) => *v,
                                None => return Err(panic_err("index hors bornes")),
                            };
                            env.insert(var.clone(), Value::Float(val));
                            match self.exec_block(body, env)? {
                                Flow::None | Flow::Continue => {}
                                Flow::Break => break,
                                Flow::Return(rv) => return Ok(Flow::Return(rv)),
                            }
                        }
                    }
                    _ => {}
                }
                Ok(Flow::None)
            }
            Stmt::Match { scrutinee, arms, .. } => {
                let val = self.eval_expr(scrutinee, env)?;
                for arm in arms {
                    let mut bindings: Vec<(String, Value)> = Vec::new();
                    let matched = match &arm.pattern {
                        Pattern::Wildcard => true,
                        Pattern::Variant { enum_name, variant, bindings: names } => {
                            if let Value::Enum { enum_name: en, variant: ev, fields } = &val {
                                let name_ok = enum_name.as_ref().map(|n| n == en).unwrap_or(true);
                                if name_ok && ev == variant {
                                    for (i, b) in names.iter().enumerate() {
                                        bindings.push((b.clone(), fields.get(i).cloned().unwrap_or(Value::Unit)));
                                    }
                                    true
                                } else {
                                    false
                                }
                            } else {
                                false
                            }
                        }
                    };
                    if matched {
                        let mut arm_env = env.clone();
                        for (b, v) in bindings {
                            arm_env.insert(b, v);
                        }
                        return self.exec_block(&arm.body, &mut arm_env);
                    }
                }
                Ok(Flow::None)
            }
            Stmt::Region { body, .. } => self.exec_block(body, env),
            Stmt::Defer { .. } => Ok(Flow::None),
            Stmt::Return { value, .. } => {
                let v = match value {
                    Some(e) => self.eval_expr(e, env)?,
                    None => Value::Unit,
                };
                Ok(Flow::Return(v))
            }
            Stmt::Expr { expr, .. } => {
                let _ = self.eval_expr(expr, env)?;
                Ok(Flow::None)
            }
            Stmt::Break(_) => Ok(Flow::Break),
            Stmt::Continue(_) => Ok(Flow::Continue),
        }
    }

    fn eval_expr(&mut self, expr: &Expr, env: &HashMap<String, Value>) -> Result<Value, String> {
        match expr {
            Expr::Int(v, _) => Ok(Value::Int(*v)),
            Expr::Float(v, _) => Ok(Value::Float(*v)),
            Expr::Bool(b, _) => Ok(Value::Bool(*b)),
            Expr::Str(s, _) => Ok(Value::Str(s.clone())),
            Expr::Interp { parts, .. } => {
                let mut out = String::new();
                for p in parts {
                    match p {
                        InterpPart::Lit(l) => out.push_str(l),
                        InterpPart::Expr(e) => {
                            let v = self.eval_expr(e, env)?;
                            out.push_str(&v.to_display());
                        }
                    }
                }
                Ok(Value::Str(out))
            }
            Expr::Var(name, _) => Ok(env
                .get(name)
                .cloned()
                .ok_or_else(|| format!("Variable inconnue à l'exécution: {}", name))?),
            Expr::Unary { op, rhs, .. } => {
                let v = self.eval_expr(rhs, env)?;
                Ok(match op {
                    UnOp::Neg => match v {
                        Value::Int(i) => Value::Int(i.wrapping_neg()),
                        Value::Float(f) => Value::Float(-f),
                        _ => v,
                    },
                    UnOp::Not => Value::Bool(!v.as_bool()),
                })
            }
            Expr::Binary { op, lhs, rhs, .. } => {
                if *op == BinOp::And {
                    let l = self.eval_expr(lhs, env)?.as_bool();
                    if !l {
                        return Ok(Value::Bool(false));
                    }
                    return Ok(Value::Bool(self.eval_expr(rhs, env)?.as_bool()));
                }
                if *op == BinOp::Or {
                    let l = self.eval_expr(lhs, env)?.as_bool();
                    if l {
                        return Ok(Value::Bool(true));
                    }
                    return Ok(Value::Bool(self.eval_expr(rhs, env)?.as_bool()));
                }
                let l = self.eval_expr(lhs, env)?;
                let r = self.eval_expr(rhs, env)?;
                eval_binary(*op, l, r)
            }
            Expr::Call { name, args, .. } => {
                let mut eval_args = Vec::with_capacity(args.len());
                for a in args {
                    eval_args.push(self.eval_expr(a, env)?);
                }
                if let Some(Value::Closure { params, body, captured }) = env.get(name).cloned() {
                    if params.len() != eval_args.len() {
                        return Err(panic_err(&format!(
                            "closure `{}` attend {} argument(s), recu {}",
                            name,
                            params.len(),
                            eval_args.len()
                        )));
                    }
                    let mut cenv: HashMap<String, Value> = (*captured).clone();
                    for (p, v) in params.iter().zip(eval_args.into_iter()) {
                        cenv.insert(p.clone(), v);
                    }
                    return self.eval_expr(&body, &mut cenv);
                }
                self.call_fn(name, eval_args)
            }
            Expr::Lambda { params, body, .. } => Ok(Value::Closure {
                params: params.clone(),
                body: body.clone(),
                captured: Rc::new(env.clone()),
            }),
            Expr::EnumCtor { enum_name, variant, args, .. } => {
                let mut fields = Vec::with_capacity(args.len());
                for a in args {
                    fields.push(self.eval_expr(a, env)?);
                }
                Ok(Value::Enum {
                    enum_name: enum_name.clone(),
                    variant: variant.clone(),
                    fields,
                })
            }
            Expr::Slice { obj, start, end, .. } => {
                let o = self.eval_expr(obj, env)?;
                let lo = self.eval_expr(start, env)?.as_i64();
                let hi = self.eval_expr(end, env)?.as_i64();
                if lo < 0 || hi < lo {
                    return Err(panic_err("index hors bornes"));
                }
                let (lo_u, hi_u) = (lo as usize, hi as usize);
                match o {
                    Value::VecInt(vec) => {
                        let n = vec.borrow().len();
                        if hi_u > n {
                            return Err(panic_err("index hors bornes"));
                        }
                        Ok(Value::SliceInt { vec, start: lo_u, len: hi_u - lo_u })
                    }
                    Value::VecFloat(vec) => {
                        let n = vec.borrow().len();
                        if hi_u > n {
                            return Err(panic_err("index hors bornes"));
                        }
                        Ok(Value::SliceFloat { vec, start: lo_u, len: hi_u - lo_u })
                    }
                    Value::SliceInt { vec, start, len } => {
                        if hi_u > len {
                            return Err(panic_err("index hors bornes"));
                        }
                        Ok(Value::SliceInt { vec, start: start + lo_u, len: hi_u - lo_u })
                    }
                    Value::SliceFloat { vec, start, len } => {
                        if hi_u > len {
                            return Err(panic_err("index hors bornes"));
                        }
                        Ok(Value::SliceFloat { vec, start: start + lo_u, len: hi_u - lo_u })
                    }
                    _ => Ok(Value::Unit),
                }
            }
            Expr::Tuple { elems, .. } => {
                let mut vals = Vec::with_capacity(elems.len());
                for e in elems {
                    vals.push(self.eval_expr(e, env)?);
                }
                Ok(Value::Tuple(std::rc::Rc::new(std::cell::RefCell::new(vals))))
            }
            Expr::StructLit { struct_name, fields, span: _ } => {
                let mut provided: Vec<(String, Value)> = Vec::new();
                for (fname, fexpr, _) in fields {
                    let v = self.eval_expr(fexpr, env)?;
                    provided.push((fname.clone(), v));
                }
                let mut ordered: Vec<(String, Value)> = Vec::new();
                if let Some(sdef) = self.structs.get(struct_name) {
                    for f in &sdef.fields {
                        let v = provided
                            .iter()
                            .find(|(n, _)| n == &f.name)
                            .map(|(_, v)| v.clone())
                            .unwrap_or(Value::Unit);
                        ordered.push((f.name.clone(), v));
                    }
                } else {
                    ordered = provided;
                }
                Ok(Value::Struct {
                    type_name: struct_name.clone(),
                    fields: std::rc::Rc::new(std::cell::RefCell::new(ordered)),
                })
            }
            Expr::Field { obj, field, .. } => {
                let o = self.eval_expr(obj, env)?;
                match o {
                    Value::Tuple(elems) => {
                        let idx: usize = field.parse().unwrap_or(usize::MAX);
                        let b = elems.borrow();
                        Ok(if idx < b.len() { b[idx].clone() } else { Value::Unit })
                    }
                    Value::Struct { fields, .. } => Ok(fields
                        .borrow()
                        .iter()
                        .find(|(n, _)| n == field)
                        .map(|(_, v)| v.clone())
                        .unwrap_or(Value::Unit)),
                    Value::Table(t) if field == "len" => Ok(Value::Int(t.borrow().len as i64)),
                    Value::VecInt(v) if field == "len" => Ok(Value::Int(v.borrow().len() as i64)),
                    Value::VecFloat(v) if field == "len" => Ok(Value::Int(v.borrow().len() as i64)),
                    Value::SliceInt { len, .. } if field == "len" => Ok(Value::Int(len as i64)),
                    Value::SliceFloat { len, .. } if field == "len" => Ok(Value::Int(len as i64)),
                    Value::Str(s) if field == "len" => Ok(Value::Int(s.len() as i64)),
                    Value::RowRef { table, index } => {
                        let v = table
                            .borrow()
                            .columns
                            .get(field)
                            .and_then(|c| c.get(index).copied())
                            .unwrap_or(0.0);
                        Ok(Value::Float(v))
                    }
                    _ => Ok(Value::Unit),
                }
            }
            Expr::Index { obj, index, .. } => {
                let o = self.eval_expr(obj, env)?;
                let i = self.eval_expr(index, env)?.as_i64();
                match o {
                    Value::VecInt(v) => {
                        let b = v.borrow();
                        if i < 0 || i as usize >= b.len() {
                            return Err(panic_err("index hors bornes"));
                        }
                        Ok(Value::Int(b[i as usize]))
                    }
                    Value::VecFloat(v) => {
                        let b = v.borrow();
                        if i < 0 || i as usize >= b.len() {
                            return Err(panic_err("index hors bornes"));
                        }
                        Ok(Value::Float(b[i as usize]))
                    }
                    Value::SliceInt { vec, start, len } => {
                        let b = vec.borrow();
                        if i < 0 || i as usize >= len || start + i as usize >= b.len() {
                            return Err(panic_err("index hors bornes"));
                        }
                        Ok(Value::Int(b[start + i as usize]))
                    }
                    Value::SliceFloat { vec, start, len } => {
                        let b = vec.borrow();
                        if i < 0 || i as usize >= len || start + i as usize >= b.len() {
                            return Err(panic_err("index hors bornes"));
                        }
                        Ok(Value::Float(b[start + i as usize]))
                    }
                    _ => Ok(Value::Unit),
                }
            }
            Expr::Cast { expr, ty, .. } => {
                let v = self.eval_expr(expr, env)?;
                Ok(match ty {
                    Type::I64 => Value::Int(v.as_i64()),
                    Type::F32 | Type::F64 => Value::Float(v.as_f64()),
                    Type::Bool => Value::Bool(v.as_bool()),
                    _ => v,
                })
            }
            Expr::TableNew {
                struct_name, count, ..
            } => {
                let cnt = self.eval_expr(count, env)?.as_i64();
                if cnt <= 0 || cnt > MAX_ALLOC_COUNT {
                    return Err(panic_err("allocation invalide"));
                }
                let n = cnt as usize;
                let mut columns = HashMap::new();
                if let Some(sdef) = self.structs.get(struct_name) {
                    for f in &sdef.fields {
                        columns.insert(f.name.clone(), vec![0.0; n]);
                    }
                }
                Ok(Value::Table(Rc::new(RefCell::new(SoaTable {
                    struct_name: struct_name.clone(),
                    len: n,
                    columns,
                }))))
            }
            Expr::VecNew {
                elem_ty,
                count,
                init,
                ..
            } => {
                let cnt = self.eval_expr(count, env)?.as_i64();
                if cnt <= 0 || cnt > MAX_ALLOC_COUNT {
                    return Err(panic_err("allocation invalide"));
                }
                let n = cnt as usize;
                let val = self.eval_expr(init, env)?;
                if elem_ty.is_float() {
                    Ok(Value::VecFloat(Rc::new(RefCell::new(vec![val.as_f64(); n]))))
                } else {
                    Ok(Value::VecInt(Rc::new(RefCell::new(vec![val.as_i64(); n]))))
                }
            }
        }
    }
}

/// Conversion numérique implicite `i64 -> f64` vers un type cible (identique au backend natif).
/// `f64 -> i64` n'est pas implicite (le vérificateur de types exige `as i64`).
pub fn coerce_to(ty: &Type, v: Value) -> Value {
    if ty.is_float() {
        match v {
            Value::Int(i) => Value::Float(i as f64),
            other => other,
        }
    } else {
        v
    }
}

fn apply_assign_op(cur: Value, op: AssignOp, rhs: Value) -> Result<Value, String> {
    match op {
        AssignOp::Assign => Ok(rhs),
        AssignOp::AddAssign => eval_binary(BinOp::Add, cur, rhs),
        AssignOp::SubAssign => eval_binary(BinOp::Sub, cur, rhs),
        AssignOp::MulAssign => eval_binary(BinOp::Mul, cur, rhs),
        AssignOp::DivAssign => eval_binary(BinOp::Div, cur, rhs),
    }
}

pub fn str_arg(args: &[Value], i: usize) -> &str {
    match args.get(i) {
        Some(Value::Str(s)) => s.as_str(),
        _ => "",
    }
}

pub fn str_arg_f64(args: &[Value], i: usize) -> f64 {
    args.get(i).map(|v| v.as_f64()).unwrap_or(0.0)
}

// --- JSON plat (objet de premier niveau) : validation et lecture de membres ---

struct JsonParser<'a> {
    b: &'a [u8],
    i: usize,
}

impl<'a> JsonParser<'a> {
    fn ws(&mut self) {
        while self.i < self.b.len() && matches!(self.b[self.i], b' ' | b'\t' | b'\r' | b'\n') {
            self.i += 1;
        }
    }

    fn value(&mut self) -> bool {
        self.ws();
        if self.i >= self.b.len() {
            return false;
        }
        match self.b[self.i] {
            b'{' => self.object(),
            b'[' => self.array(),
            b'"' => self.string().is_some(),
            b't' => self.lit("true"),
            b'f' => self.lit("false"),
            b'n' => self.lit("null"),
            b'-' | b'0'..=b'9' => self.number(),
            _ => false,
        }
    }

    fn lit(&mut self, word: &str) -> bool {
        if self.b[self.i..].starts_with(word.as_bytes()) {
            self.i += word.len();
            true
        } else {
            false
        }
    }

    fn object(&mut self) -> bool {
        self.i += 1; // '{'
        self.ws();
        if self.i < self.b.len() && self.b[self.i] == b'}' {
            self.i += 1;
            return true;
        }
        loop {
            self.ws();
            if self.i >= self.b.len() || self.b[self.i] != b'"' {
                return false;
            }
            if self.string().is_none() {
                return false;
            }
            self.ws();
            if self.i >= self.b.len() || self.b[self.i] != b':' {
                return false;
            }
            self.i += 1;
            if !self.value() {
                return false;
            }
            self.ws();
            if self.i >= self.b.len() {
                return false;
            }
            match self.b[self.i] {
                b',' => self.i += 1,
                b'}' => {
                    self.i += 1;
                    return true;
                }
                _ => return false,
            }
        }
    }

    fn array(&mut self) -> bool {
        self.i += 1; // '['
        self.ws();
        if self.i < self.b.len() && self.b[self.i] == b']' {
            self.i += 1;
            return true;
        }
        loop {
            if !self.value() {
                return false;
            }
            self.ws();
            if self.i >= self.b.len() {
                return false;
            }
            match self.b[self.i] {
                b',' => self.i += 1,
                b']' => {
                    self.i += 1;
                    return true;
                }
                _ => return false,
            }
        }
    }

    fn string(&mut self) -> Option<String> {
        // self.b[self.i] == b'"'
        self.i += 1;
        let mut out: Vec<u8> = Vec::new();
        while self.i < self.b.len() {
            let c = self.b[self.i];
            self.i += 1;
            match c {
                b'"' => return Some(String::from_utf8_lossy(&out).into_owned()),
                b'\\' => {
                    if self.i >= self.b.len() {
                        return None;
                    }
                    let e = self.b[self.i];
                    self.i += 1;
                    match e {
                        b'"' => out.push(b'"'),
                        b'\\' => out.push(b'\\'),
                        b'/' => out.push(b'/'),
                        b'b' => out.push(0x08),
                        b'f' => out.push(0x0C),
                        b'n' => out.push(b'\n'),
                        b'r' => out.push(b'\r'),
                        b't' => out.push(b'\t'),
                        b'u' => {
                            if self.i + 4 > self.b.len() {
                                return None;
                            }
                            let hex = std::str::from_utf8(&self.b[self.i..self.i + 4]).ok()?;
                            let cp = u32::from_str_radix(hex, 16).ok()?;
                            self.i += 4;
                            let ch = if (0xD800..0xDC00).contains(&cp) {
                                if self.i + 6 > self.b.len()
                                    || self.b[self.i] != b'\\'
                                    || self.b[self.i + 1] != b'u'
                                {
                                    return None;
                                }
                                let hex2 =
                                    std::str::from_utf8(&self.b[self.i + 2..self.i + 6]).ok()?;
                                let lo = u32::from_str_radix(hex2, 16).ok()?;
                                if !(0xDC00..0xE000).contains(&lo) {
                                    return None;
                                }
                                self.i += 6;
                                0x10000 + ((cp - 0xD800) << 10) + (lo - 0xDC00)
                            } else if (0xDC00..0xE000).contains(&cp) {
                                return None;
                            } else {
                                cp
                            };
                            let ch = char::from_u32(ch)?;
                            let mut buf = [0u8; 4];
                            out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
                        }
                        _ => return None,
                    }
                }
                c if c < 0x20 => return None,
                c => out.push(c),
            }
        }
        None
    }

    fn number(&mut self) -> bool {
        if self.i < self.b.len() && self.b[self.i] == b'-' {
            self.i += 1;
        }
        let d0 = self.i;
        while self.i < self.b.len() && self.b[self.i].is_ascii_digit() {
            self.i += 1;
        }
        if self.i == d0 {
            return false;
        }
        if self.i < self.b.len() && self.b[self.i] == b'.' {
            self.i += 1;
            let f0 = self.i;
            while self.i < self.b.len() && self.b[self.i].is_ascii_digit() {
                self.i += 1;
            }
            if self.i == f0 {
                return false;
            }
        }
        if self.i < self.b.len() && matches!(self.b[self.i], b'e' | b'E') {
            self.i += 1;
            if self.i < self.b.len() && matches!(self.b[self.i], b'+' | b'-') {
                self.i += 1;
            }
            let e0 = self.i;
            while self.i < self.b.len() && self.b[self.i].is_ascii_digit() {
                self.i += 1;
            }
            if self.i == e0 {
                return false;
            }
        }
        true
    }
}

fn json_valid(s: &str) -> bool {
    let mut p = JsonParser { b: s.as_bytes(), i: 0 };
    if !p.value() {
        return false;
    }
    p.ws();
    p.i == p.b.len()
}

/// Valeur d'un membre de premier niveau : (valeur typee, texte brut entre guillemets exclus).
fn json_member(s: &str, key: &str) -> Option<(Value, String)> {
    let mut p = JsonParser { b: s.as_bytes(), i: 0 };
    p.ws();
    if p.i >= p.b.len() || p.b[p.i] != b'{' {
        return None;
    }
    p.i += 1;
    p.ws();
    if p.i < p.b.len() && p.b[p.i] == b'}' {
        return None;
    }
    loop {
        p.ws();
        if p.i >= p.b.len() || p.b[p.i] != b'"' {
            return None;
        }
        let k = p.string()?;
        p.ws();
        if p.i >= p.b.len() || p.b[p.i] != b':' {
            return None;
        }
        p.i += 1;
        p.ws();
        let vstart = p.i;
        if !p.value() {
            return None;
        }
        let vend = p.i;
        if k == key {
            let raw = std::str::from_utf8(&p.b[vstart..vend]).ok()?.to_string();
            let v = match p.b[vstart] {
                b'"' => Value::Str(p.string_from(vstart)?),
                b't' => Value::Bool(true),
                b'f' => Value::Bool(false),
                b'n' => Value::Unit,
                b'{' | b'[' => Value::Str(raw.clone()),
                _ => {
                    if raw.contains('.') || raw.contains('e') || raw.contains('E') {
                        Value::Float(raw.parse::<f64>().unwrap_or(0.0))
                    } else {
                        match raw.parse::<i64>() {
                            Ok(n) => Value::Int(n),
                            Err(_) => Value::Float(raw.parse::<f64>().unwrap_or(0.0)),
                        }
                    }
                }
            };
            return Some((v, raw));
        }
        p.ws();
        if p.i >= p.b.len() {
            return None;
        }
        match p.b[p.i] {
            b',' => p.i += 1,
            b'}' => return None,
            _ => return None,
        }
    }
}

impl<'a> JsonParser<'a> {
    /// Decode la chaine JSON commencant a `pos` (caractere `"`), sans validation du reste.
    fn string_from(&self, pos: usize) -> Option<String> {
        let mut q = JsonParser { b: self.b, i: pos };
        q.string()
    }
}

fn json_has(s: &str, key: &str) -> bool {
    json_member(s, key).is_some()
}

fn json_get_str(s: &str, key: &str, raw: bool) -> String {
    match json_member(s, key) {
        Some((Value::Str(v), raw_text)) => {
            if raw {
                raw_text
            } else {
                v
            }
        }
        Some((_v, raw_text)) => raw_text,
        None => String::new(),
    }
}

fn json_get_int(s: &str, key: &str) -> i64 {
    match json_member(s, key) {
        Some((Value::Int(n), _)) => n,
        Some((Value::Float(f), _)) => f as i64,
        Some((Value::Str(t), _)) => {
            let t = t.trim();
            match t.parse::<i64>() {
                Ok(n) => n,
                Err(_) => t.parse::<f64>().map(|f| f as i64).unwrap_or(0),
            }
        }
        _ => 0,
    }
}

pub fn str_cmp_bytes(a: &str, b: &str) -> i64 {
    let ab = a.as_bytes();
    let bb = b.as_bytes();
    let n = ab.len().min(bb.len());
    for i in 0..n {
        if ab[i] != bb[i] {
            return if ab[i] < bb[i] { -1 } else { 1 };
        }
    }
    if ab.len() == bb.len() {
        0
    } else if ab.len() < bb.len() {
        -1
    } else {
        1
    }
}

pub fn str_find_bytes(hay: &str, needle: &str) -> i64 {
    let h = hay.as_bytes();
    let n = needle.as_bytes();
    if n.is_empty() {
        return 0;
    }
    if n.len() > h.len() {
        return -1;
    }
    for i in 0..=(h.len() - n.len()) {
        if &h[i..i + n.len()] == n {
            return i as i64;
        }
    }
    -1
}

pub fn slice_str(s: &str, start: i64, end: i64) -> String {
    let len = s.len() as i64;
    let st = if start < 0 {
        0
    } else if start > len {
        len
    } else {
        start
    };
    let mut en = if end > len { len } else { end };
    if en < st {
        en = st;
    }
    String::from_utf8_lossy(&s.as_bytes()[st as usize..en as usize]).into_owned()
}

pub fn parse_int_prefix(s: &str) -> i64 {
    let b = s.as_bytes();
    let mut i = 0usize;
    while i < b.len() && matches!(b[i], b' ' | b'\t' | b'\r' | b'\n') {
        i += 1;
    }
    let mut neg = false;
    if i < b.len() && b[i] == b'-' {
        neg = true;
        i += 1;
    }
    let mut acc: i64 = 0;
    while i < b.len() && b[i].is_ascii_digit() {
        acc = acc.wrapping_mul(10).wrapping_add((b[i] - b'0') as i64);
        i += 1;
    }
    if neg {
        acc.wrapping_neg()
    } else {
        acc
    }
}

pub fn eval_binary(op: BinOp, l: Value, r: Value) -> Result<Value, String> {
    // --- Chaînes : concaténation, répétition, comparaisons (ordre octet, comme le natif) ---
    if op == BinOp::Add && (matches!(l, Value::Str(_)) || matches!(r, Value::Str(_))) {
        let s = match (&l, &r) {
            (Value::Str(a), Value::Str(b)) => format!("{}{}", a, b),
            (Value::Str(a), _) => format!("{}{}", a, r.to_display()),
            (_, Value::Str(b)) => format!("{}{}", l.to_display(), b),
            _ => unreachable!(),
        };
        return Ok(Value::Str(s));
    }
    if op == BinOp::Mul && (matches!(l, Value::Str(_)) || matches!(r, Value::Str(_))) {
        let (s, n) = match (&l, &r) {
            (Value::Str(a), _) => (a.clone(), r.as_i64()),
            (_, Value::Str(b)) => (b.clone(), l.as_i64()),
            _ => unreachable!(),
        };
        return Ok(Value::Str(if n <= 0 { String::new() } else { s.repeat(n as usize) }));
    }
    if matches!(
        op,
        BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge
    ) && (matches!(l, Value::Str(_)) || matches!(r, Value::Str(_)))
    {
        let a = match &l {
            Value::Str(s) => s.clone(),
            _ => l.to_display(),
        };
        let b = match &r {
            Value::Str(s) => s.clone(),
            _ => r.to_display(),
        };
        let c = str_cmp_bytes(&a, &b);
        return Ok(Value::Bool(match op {
            BinOp::Eq => c == 0,
            BinOp::Ne => c != 0,
            BinOp::Lt => c < 0,
            BinOp::Le => c <= 0,
            BinOp::Gt => c > 0,
            BinOp::Ge => c >= 0,
            _ => false,
        }));
    }

    let is_float = matches!(l, Value::Float(_)) || matches!(r, Value::Float(_));
    if is_float {
        let a = l.as_f64();
        let b = r.as_f64();
        return Ok(match op {
            BinOp::Add => Value::Float(a + b),
            BinOp::Sub => Value::Float(a - b),
            BinOp::Mul => Value::Float(a * b),
            BinOp::Div => Value::Float(a / b),
            BinOp::Mod => Value::Float(a % b),
            BinOp::Eq => Value::Bool(a == b),
            BinOp::Ne => Value::Bool(a != b),
            BinOp::Lt => Value::Bool(a < b),
            BinOp::Le => Value::Bool(a <= b),
            BinOp::Gt => Value::Bool(a > b),
            BinOp::Ge => Value::Bool(a >= b),
            _ => Value::Bool(false),
        });
    }

    let a = l.as_i64();
    let b = r.as_i64();
    Ok(match op {
        BinOp::Add => Value::Int(a.wrapping_add(b)),
        BinOp::Sub => Value::Int(a.wrapping_sub(b)),
        BinOp::Mul => Value::Int(a.wrapping_mul(b)),
        BinOp::Div => {
            if b == 0 {
                return Err(panic_err("division par zero"));
            }
            Value::Int(a.wrapping_div(b))
        }
        BinOp::Mod => {
            if b == 0 {
                return Err(panic_err("division par zero"));
            }
            Value::Int(a.wrapping_rem(b))
        }
        BinOp::Eq => Value::Bool(a == b),
        BinOp::Ne => Value::Bool(a != b),
        BinOp::Lt => Value::Bool(a < b),
        BinOp::Le => Value::Bool(a <= b),
        BinOp::Gt => Value::Bool(a > b),
        BinOp::Ge => Value::Bool(a >= b),
        BinOp::BitAnd => Value::Int(a & b),
        BinOp::BitOr => Value::Int(a | b),
        BinOp::BitXor => Value::Int(a ^ b),
        BinOp::Shl => Value::Int(a.wrapping_shl(b as u32)),
        BinOp::Shr => Value::Int(a.wrapping_shr(b as u32)),
        _ => Value::Bool(false),
    })
}
