//! VM à bytecode (premier jet).
//!
//! Compile un programme Kora en instructions pour un **sous-ensemble noyau** :
//! fonctions utilisateur, `let`/assignations (`=`, `+=`, `-=`, `*=`, `/=`), `if`/`else`,
//! `while`, `for i in a..b`, `break`/`continue`, `return`, constantes littérales,
//! arithmétique/comparaisons/logique sur `i64`/`f64`/`f32`/`bool`/`str`, casts
//! `as i64`/`as f64`/`as f32`/`as bool`, appels de fonctions utilisateur, builtins purs
//! (maths, chaînes, `min`/`max`/`len`) et `print`.
//!
//! Tout ou rien : si le programme sort de ce sous-ensemble (constantes globales, enums,
//! structures, `requires`, `defer`, `match`, `for x in …`, `vec`/`table`, closures,
//! builtins VM-only, ou forme rapide de la VM d'AST), `try_run` renvoie `None` et
//! l'appelant retombe sur l'interpréteur d'AST (`vm::Vm`). La sémantique runtime est
//! partagée avec la VM d'AST (`vm::eval_binary`, `vm::coerce_to`, mêmes helpers chaînes,
//! mêmes panics) : les résultats et les codes de retour sont identiques.

use std::collections::HashMap;

use crate::ast::*;
use crate::vm::{self, Value};

/// Builtins purs supportés par le bytecode (mêmes noms et mêmes sémantiques que `Vm::call_fn`).
const BUILTINS: &[&str] = &[
    "abs",
    "sqrt",
    "abs_f64",
    "floor",
    "ceil",
    "round",
    "sin",
    "cos",
    "exp",
    "ln",
    "pow",
    "min",
    "max",
    "len",
    "str_len",
    "str_concat",
    "str_eq",
    "str_contains",
    "str_slice",
    "str_to_int",
    "int_to_str",
    "str_find",
    "str_starts_with",
    "str_ends_with",
    "str_cmp",
    "str_upper",
    "str_lower",
    "str_trim",
    "str_repeat",
    "str_char",
    "str_code",
    "str_from_code",
];

#[derive(Clone, Copy, Debug)]
enum Instr {
    /// Pousse `constants[i]` (Int, Float, Bool ou Str).
    Const(u32),
    /// Pousse `slots[i]`.
    Load(u32),
    /// `slots[i] = pop()`.
    Store(u32),
    /// `rhs = pop()` ; `slots[i] = op(slots[i], rhs)` (coercition `i64 -> f64` conservée
    /// si la variable contenait un flottant, comme la VM d'AST).
    StoreOp(u32, AssignOp),
    /// `Int -> Float` (coercition vers un type flottant).
    CoerceF64,
    /// Remplace le sommet par `Int(sommet.as_i64())`.
    AsI64,
    /// Remplace le sommet par `Float(sommet.as_f64())`.
    FloatCast,
    Pop,
    Neg,
    Not,
    ToBool,
    Bin(BinOp),
    /// `and` court-circuit : `pop()` ; si faux, pousse `Bool(false)` et saute.
    AndJump(u32),
    /// `or` court-circuit : `pop()` ; si vrai, pousse `Bool(true)` et saute.
    OrJump(u32),
    Jump(u32),
    /// `pop()` ; si `as_bool()` est faux, saute.
    JumpIfFalse(u32),
    Call { func: u32, argc: u32 },
    CallBuiltin { id: u32, argc: u32 },
    Print(u32),
    Return,
}

struct CompiledFn {
    param_types: Vec<Type>,
    n_slots: u32,
    code: Vec<Instr>,
}

struct BcProgram {
    funcs: Vec<CompiledFn>,
    constants: Vec<Value>,
    builtins: Vec<&'static str>,
}

struct LoopCtx {
    /// Cible des `continue` ; `None` = à patcher (boucle `for` : l'incrément suit le corps).
    continue_target: Option<u32>,
    continues: Vec<usize>,
    breaks: Vec<usize>,
}

struct FnCompiler<'a> {
    fn_index: &'a HashMap<String, u32>,
    constants: &'a mut Vec<Value>,
    builtins: &'a mut Vec<&'static str>,
    slots: HashMap<String, u32>,
    n_slots: u32,
    code: Vec<Instr>,
    loops: Vec<LoopCtx>,
    ret_ty: Type,
}

impl<'a> FnCompiler<'a> {
    fn emit(&mut self, ins: Instr) -> usize {
        self.code.push(ins);
        self.code.len() - 1
    }

    fn here(&self) -> u32 {
        self.code.len() as u32
    }

    fn patch(&mut self, idx: usize, target: u32) {
        match &mut self.code[idx] {
            Instr::Jump(t)
            | Instr::JumpIfFalse(t)
            | Instr::AndJump(t)
            | Instr::OrJump(t) => *t = target,
            _ => {}
        }
    }

    fn slot_for(&self, name: &str) -> Option<u32> {
        self.slots.get(name).copied()
    }

    fn declare(&mut self, name: &str) -> u32 {
        if let Some(&s) = self.slots.get(name) {
            return s;
        }
        let s = self.n_slots;
        self.n_slots += 1;
        self.slots.insert(name.to_string(), s);
        s
    }

    fn new_temp(&mut self) -> u32 {
        let s = self.n_slots;
        self.n_slots += 1;
        s
    }

    fn konst(&mut self, v: Value) -> u32 {
        self.constants.push(v);
        (self.constants.len() - 1) as u32
    }

    fn compile_block(&mut self, stmts: &[Stmt]) -> Option<()> {
        for s in stmts {
            self.compile_stmt(s)?;
        }
        Some(())
    }

    fn compile_stmt(&mut self, stmt: &Stmt) -> Option<()> {
        match stmt {
            Stmt::Let { name, ty, value, .. } => {
                self.compile_expr(value)?;
                if ty.as_ref().map_or(false, |t| t.is_float()) {
                    self.emit(Instr::CoerceF64);
                }
                let slot = self.declare(name);
                self.emit(Instr::Store(slot));
                Some(())
            }
            Stmt::Assign { target, op, value, .. } => {
                let AssignTarget::Var(name) = target else {
                    return None;
                };
                let slot = self.slot_for(name)?;
                self.compile_expr(value)?;
                self.emit(Instr::StoreOp(slot, *op));
                Some(())
            }
            Stmt::If { cond, then_body, else_body, .. } => {
                self.compile_expr(cond)?;
                let jf = self.emit(Instr::JumpIfFalse(0));
                self.compile_block(then_body)?;
                let jend = self.emit(Instr::Jump(0));
                let else_start = self.here();
                self.patch(jf, else_start);
                self.compile_block(else_body)?;
                let end = self.here();
                self.patch(jend, end);
                Some(())
            }
            Stmt::While { cond, body, .. } => {
                let start = self.here();
                self.compile_expr(cond)?;
                let jf = self.emit(Instr::JumpIfFalse(0));
                self.loops.push(LoopCtx {
                    continue_target: Some(start),
                    continues: Vec::new(),
                    breaks: Vec::new(),
                });
                self.compile_block(body)?;
                self.emit(Instr::Jump(start));
                let end = self.here();
                self.patch(jf, end);
                let ctx = self.loops.pop()?;
                for b in ctx.breaks {
                    self.patch(b, end);
                }
                Some(())
            }
            Stmt::ForRange { var, start, end, body, .. } => {
                // La forme `for i in a..b { s += i }` est réservée au fast-path O(1) de la
                // VM d'AST (voir `program_eligible`) : on ne la compile jamais ici.
                let var_slot = self.declare(var);
                let i_slot = self.new_temp();
                let e_slot = self.new_temp();
                self.compile_expr(start)?;
                self.emit(Instr::AsI64);
                self.emit(Instr::Store(i_slot));
                self.compile_expr(end)?;
                self.emit(Instr::AsI64);
                self.emit(Instr::Store(e_slot));
                let start_lbl = self.here();
                self.emit(Instr::Load(i_slot));
                self.emit(Instr::Load(e_slot));
                self.emit(Instr::Bin(BinOp::Lt));
                let jf = self.emit(Instr::JumpIfFalse(0));
                self.emit(Instr::Load(i_slot));
                self.emit(Instr::Store(var_slot));
                self.loops.push(LoopCtx {
                    continue_target: None,
                    continues: Vec::new(),
                    breaks: Vec::new(),
                });
                self.compile_block(body)?;
                let inc = self.here();
                let ctx = self.loops.pop()?;
                for c in ctx.continues {
                    self.patch(c, inc);
                }
                self.emit(Instr::Load(i_slot));
                let one = self.konst(Value::Int(1));
                self.emit(Instr::Const(one));
                self.emit(Instr::Bin(BinOp::Add));
                self.emit(Instr::AsI64);
                self.emit(Instr::Store(i_slot));
                self.emit(Instr::Jump(start_lbl));
                let end_lbl = self.here();
                self.patch(jf, end_lbl);
                for b in ctx.breaks {
                    self.patch(b, end_lbl);
                }
                Some(())
            }
            Stmt::Return { value, .. } => {
                match value {
                    Some(e) => self.compile_expr(e)?,
                    None => {
                        let c = self.konst(Value::Unit);
                        self.emit(Instr::Const(c));
                    }
                }
                if self.ret_ty.is_float() {
                    self.emit(Instr::CoerceF64);
                }
                self.emit(Instr::Return);
                Some(())
            }
            Stmt::Expr { expr, .. } => {
                self.compile_expr(expr)?;
                self.emit(Instr::Pop);
                Some(())
            }
            Stmt::Break(_) => {
                let idx = self.emit(Instr::Jump(0));
                self.loops.last_mut()?.breaks.push(idx);
                Some(())
            }
            Stmt::Continue(_) => {
                let target = self.loops.last()?.continue_target;
                match target {
                    Some(t) => {
                        self.emit(Instr::Jump(t));
                    }
                    None => {
                        let idx = self.emit(Instr::Jump(0));
                        self.loops.last_mut()?.continues.push(idx);
                    }
                }
                Some(())
            }
            // Hors sous-ensemble noyau : repli sur la VM d'AST.
            Stmt::Destructure { .. }
            | Stmt::ForIn { .. }
            | Stmt::Match { .. }
            | Stmt::Region { .. }
            | Stmt::Defer { .. } => None,
        }
    }

    fn compile_expr(&mut self, expr: &Expr) -> Option<()> {
        match expr {
            Expr::Int(v, _) => {
                let c = self.konst(Value::Int(*v));
                self.emit(Instr::Const(c));
                Some(())
            }
            Expr::Float(v, _) => {
                let c = self.konst(Value::Float(*v));
                self.emit(Instr::Const(c));
                Some(())
            }
            Expr::Bool(b, _) => {
                let c = self.konst(Value::Bool(*b));
                self.emit(Instr::Const(c));
                Some(())
            }
            Expr::Str(s, _) => {
                let c = self.konst(Value::Str(s.clone()));
                self.emit(Instr::Const(c));
                Some(())
            }
            Expr::Var(name, _) => {
                let slot = self.slot_for(name)?;
                self.emit(Instr::Load(slot));
                Some(())
            }
            Expr::Unary { op, rhs, .. } => {
                self.compile_expr(rhs)?;
                match op {
                    UnOp::Neg => {
                        self.emit(Instr::Neg);
                    }
                    UnOp::Not => {
                        self.emit(Instr::Not);
                    }
                }
                Some(())
            }
            Expr::Binary { op, lhs, rhs, .. } => {
                match op {
                    BinOp::And => {
                        self.compile_expr(lhs)?;
                        let j = self.emit(Instr::AndJump(0));
                        self.compile_expr(rhs)?;
                        self.emit(Instr::ToBool);
                        let end = self.here();
                        self.patch(j, end);
                    }
                    BinOp::Or => {
                        self.compile_expr(lhs)?;
                        let j = self.emit(Instr::OrJump(0));
                        self.compile_expr(rhs)?;
                        self.emit(Instr::ToBool);
                        let end = self.here();
                        self.patch(j, end);
                    }
                    _ => {
                        self.compile_expr(lhs)?;
                        self.compile_expr(rhs)?;
                        self.emit(Instr::Bin(*op));
                    }
                }
                Some(())
            }
            Expr::Call { name, args, .. } => {
                for a in args {
                    self.compile_expr(a)?;
                }
                let argc = args.len() as u32;
                if name == "print" {
                    self.emit(Instr::Print(argc));
                    return Some(());
                }
                if let Some(pos) = BUILTINS.iter().position(|b| b == name) {
                    let id = match self.builtins.iter().position(|b| *b == BUILTINS[pos]) {
                        Some(i) => i as u32,
                        None => {
                            self.builtins.push(BUILTINS[pos]);
                            (self.builtins.len() - 1) as u32
                        }
                    };
                    self.emit(Instr::CallBuiltin { id, argc });
                    return Some(());
                }
                let func = *self.fn_index.get(name)?;
                self.emit(Instr::Call { func, argc });
                Some(())
            }
            Expr::Cast { expr, ty, .. } => {
                self.compile_expr(expr)?;
                match ty {
                    Type::I64 => {
                        self.emit(Instr::AsI64);
                    }
                    Type::F32 | Type::F64 => {
                        self.emit(Instr::FloatCast);
                    }
                    Type::Bool => {
                        self.emit(Instr::ToBool);
                    }
                    _ => return None,
                }
                Some(())
            }
            // Hors sous-ensemble noyau : repli sur la VM d'AST.
            Expr::Interp { .. }
            | Expr::EnumCtor { .. }
            | Expr::Field { .. }
            | Expr::Tuple { .. }
            | Expr::Lambda { .. }
            | Expr::Slice { .. }
            | Expr::StructLit { .. }
            | Expr::Index { .. }
            | Expr::TableNew { .. }
            | Expr::VecNew { .. } => None,
        }
    }
}

fn type_supported(t: &Type) -> bool {
    matches!(
        t,
        Type::I64 | Type::F64 | Type::F32 | Type::Bool | Type::Str | Type::Unit | Type::Unknown
    )
}

/// La boucle `for i in a..b { s += i }` (corps d'une seule instruction) est laissée au
/// fast-path O(1) de la VM d'AST : on ne compile pas le programme en bytecode.
fn has_sum_loop(stmts: &[Stmt]) -> bool {
    for s in stmts {
        match s {
            Stmt::ForRange { var, body, .. } => {
                if body.len() == 1 {
                    if let Stmt::Assign {
                        target: AssignTarget::Var(sv),
                        op: AssignOp::AddAssign,
                        value: Expr::Var(vv, _),
                        ..
                    } = &body[0]
                    {
                        if vv == var && !sv.is_empty() {
                            return true;
                        }
                    }
                }
                if has_sum_loop(body) {
                    return true;
                }
            }
            Stmt::If { then_body, else_body, .. } => {
                if has_sum_loop(then_body) || has_sum_loop(else_body) {
                    return true;
                }
            }
            Stmt::While { body, .. } => {
                if has_sum_loop(body) {
                    return true;
                }
            }
            _ => {}
        }
    }
    false
}

/// Conditions d'éligibilité du programme entier (tout ou rien).
fn program_eligible(program: &Program) -> bool {
    if !program.consts.is_empty()
        || !program.externs.is_empty()
        || !program.enums.is_empty()
        || !program.structs.is_empty()
    {
        return false;
    }
    // Les formes rapides de la VM d'AST (fib récursif, Collatz) restent au tree-VM.
    if vm::program_has_fast_path(program) {
        return false;
    }
    for f in &program.functions {
        if !f.requires.is_empty() || !f.type_params.is_empty() {
            return false;
        }
        if !type_supported(&f.ret_ty) {
            return false;
        }
        if f.params.iter().any(|p| !type_supported(&p.ty)) {
            return false;
        }
        if has_sum_loop(&f.body) {
            return false;
        }
    }
    match program.functions.iter().find(|f| f.name == "main") {
        Some(m) => m.params.is_empty(),
        None => false,
    }
}

// --------------------------------------------------------------------- exécution

struct Frame {
    func: u32,
    ip: usize,
    slots: Vec<Value>,
    stack_base: usize,
}

struct Machine<'a> {
    prog: &'a BcProgram,
    stack: Vec<Value>,
    frames: Vec<Frame>,
    depth: usize,
}

impl<'a> Machine<'a> {
    fn run(&mut self, main_idx: u32) -> Result<(), String> {
        self.push_frame(main_idx, Vec::new())?;
        loop {
            let frame_idx = self.frames.len() - 1;
            let func_idx = self.frames[frame_idx].func as usize;
            let ip = self.frames[frame_idx].ip;
            let ins = self.prog.funcs[func_idx].code[ip];
            self.frames[frame_idx].ip = ip + 1;

            match ins {
                Instr::Const(i) => {
                    let v = self.prog.constants[i as usize].clone();
                    self.stack.push(v);
                }
                Instr::Load(slot) => {
                    let v = self.frames[frame_idx].slots[slot as usize].clone();
                    self.stack.push(v);
                }
                Instr::Store(slot) => {
                    let v = self.pop()?;
                    self.frames[frame_idx].slots[slot as usize] = v;
                }
                Instr::StoreOp(slot, op) => {
                    let rhs = self.pop()?;
                    let cur = self.frames[frame_idx].slots[slot as usize].clone();
                    let mut new_v = match op {
                        AssignOp::Assign => rhs,
                        AssignOp::AddAssign => vm::eval_binary(BinOp::Add, cur.clone(), rhs)?,
                        AssignOp::SubAssign => vm::eval_binary(BinOp::Sub, cur.clone(), rhs)?,
                        AssignOp::MulAssign => vm::eval_binary(BinOp::Mul, cur.clone(), rhs)?,
                        AssignOp::DivAssign => vm::eval_binary(BinOp::Div, cur.clone(), rhs)?,
                    };
                    // Conserver le type numérique de la variable (i64 -> f64 si flottante),
                    // comme `Stmt::Assign` de la VM d'AST.
                    if matches!(cur, Value::Float(_)) && matches!(new_v, Value::Int(_)) {
                        new_v = Value::Float(new_v.as_f64());
                    }
                    self.frames[frame_idx].slots[slot as usize] = new_v;
                }
                Instr::CoerceF64 => {
                    let v = self.pop()?;
                    self.stack.push(vm::coerce_to(&Type::F64, v));
                }
                Instr::AsI64 => {
                    let v = self.pop()?;
                    self.stack.push(Value::Int(v.as_i64()));
                }
                Instr::FloatCast => {
                    let v = self.pop()?;
                    self.stack.push(Value::Float(v.as_f64()));
                }
                Instr::Pop => {
                    self.pop()?;
                }
                Instr::Neg => {
                    let v = self.pop()?;
                    self.stack.push(match v {
                        Value::Int(i) => Value::Int(i.wrapping_neg()),
                        Value::Float(f) => Value::Float(-f),
                        other => other,
                    });
                }
                Instr::Not => {
                    let v = self.pop()?;
                    self.stack.push(Value::Bool(!v.as_bool()));
                }
                Instr::ToBool => {
                    let v = self.pop()?;
                    self.stack.push(Value::Bool(v.as_bool()));
                }
                Instr::Bin(op) => {
                    let r = self.pop()?;
                    let l = self.pop()?;
                    let res = vm::eval_binary(op, l, r)?;
                    self.stack.push(res);
                }
                Instr::AndJump(target) => {
                    let l = self.pop()?.as_bool();
                    if !l {
                        self.stack.push(Value::Bool(false));
                        self.frames[frame_idx].ip = target as usize;
                    }
                }
                Instr::OrJump(target) => {
                    let l = self.pop()?.as_bool();
                    if l {
                        self.stack.push(Value::Bool(true));
                        self.frames[frame_idx].ip = target as usize;
                    }
                }
                Instr::Jump(target) => {
                    self.frames[frame_idx].ip = target as usize;
                }
                Instr::JumpIfFalse(target) => {
                    let c = self.pop()?.as_bool();
                    if !c {
                        self.frames[frame_idx].ip = target as usize;
                    }
                }
                Instr::Call { func, argc } => {
                    let args = self.pop_args(argc as usize)?;
                    self.push_frame(func, args)?;
                }
                Instr::CallBuiltin { id, argc } => {
                    let args = self.pop_args(argc as usize)?;
                    let name = self.prog.builtins[id as usize];
                    let res = call_builtin(name, &args)?;
                    self.stack.push(res);
                }
                Instr::Print(argc) => {
                    let args = self.pop_args(argc as usize)?;
                    let parts: Vec<String> = args.iter().map(Value::to_display).collect();
                    println!("{}", parts.join(" "));
                    self.stack.push(Value::Unit);
                }
                Instr::Return => {
                    // La coercition vers le type de retour de la fonction appelée est déjà
                    // émise par le compilateur (CoerceF64 avant Return), comme `run_user_fn`.
                    let ret = self.pop()?;
                    let frame = self.frames.pop().expect("frame courante");
                    self.depth -= 1;
                    self.stack.truncate(frame.stack_base);
                    if self.frames.is_empty() {
                        // Retour de `main` : résultat ignoré (`kora run` ne l'affiche pas).
                        return Ok(());
                    }
                    self.stack.push(ret);
                }
            }
        }
    }

    fn push_frame(&mut self, func: u32, args: Vec<Value>) -> Result<(), String> {
        if self.depth >= vm::MAX_CALL_DEPTH {
            return Err(vm::panic_err("debordement de pile (recursion trop profonde)"));
        }
        self.depth += 1;
        let f = &self.prog.funcs[func as usize];
        let mut slots = vec![Value::Unit; f.n_slots as usize];
        for (i, (p, v)) in f.param_types.iter().zip(args.into_iter()).enumerate() {
            slots[i] = vm::coerce_to(p, v);
        }
        self.frames.push(Frame {
            func,
            ip: 0,
            slots,
            stack_base: self.stack.len(),
        });
        Ok(())
    }

    fn pop(&mut self) -> Result<Value, String> {
        self.stack
            .pop()
            .ok_or_else(|| "pile de bytecode vide (bug interne)".to_string())
    }

    /// Dépile les `argc` derniers arguments (dans l'ordre gauche -> droite).
    fn pop_args(&mut self, argc: usize) -> Result<Vec<Value>, String> {
        if self.stack.len() < argc {
            return Err("pile de bytecode trop courte (bug interne)".to_string());
        }
        let start = self.stack.len() - argc;
        Ok(self.stack.drain(start..).collect())
    }
}

/// Builtins purs du sous-ensemble (copie conforme des bras correspondants de `Vm::call_fn`).
fn call_builtin(name: &str, args: &[Value]) -> Result<Value, String> {
    let str_arg = vm::str_arg;
    let str_arg_f64 = vm::str_arg_f64;
    Ok(match name {
        "abs" => match args.first() {
            Some(Value::Int(v)) => Value::Int(v.abs()),
            Some(Value::Float(v)) => Value::Float(v.abs()),
            _ => Value::Int(0),
        },
        "sqrt" => {
            let x = args.first().map(|v| v.as_f64()).unwrap_or(0.0);
            Value::Float(x.sqrt())
        }
        "len" => match args.first() {
            Some(Value::Str(s)) => Value::Int(s.len() as i64),
            _ => Value::Int(0),
        },
        "abs_f64" => Value::Float(str_arg_f64(args, 0).abs()),
        "floor" => Value::Float(str_arg_f64(args, 0).floor()),
        "ceil" => Value::Float(str_arg_f64(args, 0).ceil()),
        "round" => Value::Float(str_arg_f64(args, 0).round()),
        "sin" => Value::Float(str_arg_f64(args, 0).sin()),
        "cos" => Value::Float(str_arg_f64(args, 0).cos()),
        "exp" => Value::Float(str_arg_f64(args, 0).exp()),
        "ln" => Value::Float(str_arg_f64(args, 0).ln()),
        "pow" => Value::Float(str_arg_f64(args, 0).powf(str_arg_f64(args, 1))),
        "min" | "max" => {
            let a = args.first().cloned().unwrap_or(Value::Int(0));
            let b = args.get(1).cloned().unwrap_or(Value::Int(0));
            let is_min = name == "min";
            if let (Value::Str(x), Value::Str(y)) = (&a, &b) {
                let c = vm::str_cmp_bytes(x, y);
                let pick_b = if is_min { c > 0 } else { c < 0 };
                if pick_b {
                    b
                } else {
                    a
                }
            } else if matches!(a, Value::Float(_)) || matches!(b, Value::Float(_)) {
                let (fa, fb) = (a.as_f64(), b.as_f64());
                let pick_b = if is_min { fa > fb } else { fa < fb };
                Value::Float(if pick_b { fb } else { fa })
            } else {
                let (ia, ib) = (a.as_i64(), b.as_i64());
                let pick_b = if is_min { ia > ib } else { ia < ib };
                if pick_b {
                    b
                } else {
                    a
                }
            }
        }
        "str_len" => Value::Int(str_arg(args, 0).len() as i64),
        "str_concat" => Value::Str(format!("{}{}", str_arg(args, 0), str_arg(args, 1))),
        "str_eq" => Value::Bool(str_arg(args, 0) == str_arg(args, 1)),
        "str_contains" => Value::Bool(vm::str_find_bytes(str_arg(args, 0), str_arg(args, 1)) >= 0),
        "str_slice" => {
            let s = str_arg(args, 0);
            let start = args.get(1).map(|v| v.as_i64()).unwrap_or(0);
            let end = args.get(2).map(|v| v.as_i64()).unwrap_or(0);
            Value::Str(vm::slice_str(s, start, end))
        }
        "str_to_int" => Value::Int(vm::parse_int_prefix(str_arg(args, 0))),
        "int_to_str" => {
            Value::Str(args.first().map(|v| v.as_i64()).unwrap_or(0).to_string())
        }
        "str_find" => Value::Int(vm::str_find_bytes(str_arg(args, 0), str_arg(args, 1))),
        "str_starts_with" => Value::Bool(str_arg(args, 0).starts_with(str_arg(args, 1))),
        "str_ends_with" => Value::Bool(str_arg(args, 0).ends_with(str_arg(args, 1))),
        "str_cmp" => Value::Int(vm::str_cmp_bytes(str_arg(args, 0), str_arg(args, 1))),
        "str_upper" => {
            let s = str_arg(args, 0).as_bytes();
            let out: Vec<u8> = s
                .iter()
                .map(|c| if c.is_ascii_lowercase() { c - 32 } else { *c })
                .collect();
            Value::Str(String::from_utf8_lossy(&out).into_owned())
        }
        "str_lower" => {
            let s = str_arg(args, 0).as_bytes();
            let out: Vec<u8> = s
                .iter()
                .map(|c| if c.is_ascii_uppercase() { c + 32 } else { *c })
                .collect();
            Value::Str(String::from_utf8_lossy(&out).into_owned())
        }
        "str_trim" => {
            let s = str_arg(args, 0).as_bytes();
            let is_ws = |c: &u8| matches!(*c, b' ' | b'\t' | b'\r' | b'\n');
            let mut lo = 0usize;
            let mut hi = s.len();
            while lo < hi && is_ws(&s[lo]) {
                lo += 1;
            }
            while hi > lo && is_ws(&s[hi - 1]) {
                hi -= 1;
            }
            Value::Str(String::from_utf8_lossy(&s[lo..hi]).into_owned())
        }
        "str_repeat" => {
            let s = str_arg(args, 0);
            let n = args.get(1).map(|v| v.as_i64()).unwrap_or(0);
            Value::Str(if n <= 0 {
                String::new()
            } else {
                s.repeat(n as usize)
            })
        }
        "str_char" => {
            let s = str_arg(args, 0).as_bytes();
            let i = args.get(1).map(|v| v.as_i64()).unwrap_or(-1);
            if i < 0 || i as usize >= s.len() {
                return Err(vm::panic_err("index hors bornes"));
            }
            Value::Str(String::from_utf8_lossy(&s[i as usize..i as usize + 1]).into_owned())
        }
        "str_code" => {
            let s = str_arg(args, 0).as_bytes();
            let i = args.get(1).map(|v| v.as_i64()).unwrap_or(-1);
            if i < 0 || i as usize >= s.len() {
                return Err(vm::panic_err("index hors bornes"));
            }
            Value::Int(s[i as usize] as i64)
        }
        "str_from_code" => {
            let c = (args.first().map(|v| v.as_i64()).unwrap_or(0) & 0xFF) as u8;
            Value::Str(String::from_utf8_lossy(&[c]).into_owned())
        }
        _ => return Err(format!("builtin inconnu en bytecode: {}", name)),
    })
}

/// Point d'entrée : compile puis exécute `program` sur la VM à bytecode.
/// `None` = programme hors du sous-ensemble noyau -> l'appelant utilise la VM d'AST.
pub fn try_run(program: &Program) -> Option<Result<(), String>> {
    if !program_eligible(program) {
        return None;
    }
    let mut fn_index: HashMap<String, u32> = HashMap::new();
    for (i, f) in program.functions.iter().enumerate() {
        fn_index.insert(f.name.clone(), i as u32);
    }
    let main_idx = *fn_index.get("main")?;

    let mut constants: Vec<Value> = Vec::new();
    let mut builtins: Vec<&'static str> = Vec::new();
    let mut funcs: Vec<CompiledFn> = Vec::with_capacity(program.functions.len());

    for f in &program.functions {
        let mut c = FnCompiler {
            fn_index: &fn_index,
            constants: &mut constants,
            builtins: &mut builtins,
            slots: HashMap::new(),
            n_slots: 0,
            code: Vec::new(),
            loops: Vec::new(),
            ret_ty: f.ret_ty.clone(),
        };
        for p in &f.params {
            c.declare(&p.name);
        }
        c.compile_block(&f.body)?;
        let unit = c.konst(Value::Unit);
        c.emit(Instr::Const(unit));
        if f.ret_ty.is_float() {
            c.emit(Instr::CoerceF64);
        }
        c.emit(Instr::Return);
        funcs.push(CompiledFn {
            param_types: f.params.iter().map(|p| p.ty.clone()).collect(),
            n_slots: c.n_slots,
            code: c.code,
        });
    }

    let prog = BcProgram {
        funcs,
        constants,
        builtins,
    };
    // Trace optionnelle (stderr) pour les tests : `KORA_VM_TRACE=1 kora run prog.kora`.
    if std::env::var_os("KORA_VM_TRACE").is_some() {
        let n_ins: usize = prog.funcs.iter().map(|f| f.code.len()).sum();
        eprintln!(
            "[kora] vm: bytecode ({} fonction(s), {} instruction(s))",
            prog.funcs.len(),
            n_ins
        );
    }
    let mut machine = Machine {
        prog: &prog,
        stack: Vec::with_capacity(256),
        frames: Vec::with_capacity(64),
        depth: 0,
    };
    Some(machine.run(main_idx))
}
