use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Instant;

use crate::ast::*;

#[derive(Debug, Clone)]
pub enum Value {
    Int(i64),
    Float(f64),
    Bool(bool),
    Str(String),
    Unit,
    Table(Rc<RefCell<SoaTable>>),
    VecInt(Rc<RefCell<Vec<i64>>>),
    VecFloat(Rc<RefCell<Vec<f64>>>),
    RowRef {
        table: Rc<RefCell<SoaTable>>,
        index: usize,
    },
}

#[derive(Debug, Clone)]
pub struct SoaTable {
    pub struct_name: String,
    pub len: usize,
    pub columns: HashMap<String, Vec<f64>>,
}

impl Value {
    fn as_i64(&self) -> i64 {
        match self {
            Value::Int(v) => *v,
            Value::Float(v) => *v as i64,
            Value::Bool(b) => if *b { 1 } else { 0 },
            _ => 0,
        }
    }

    fn as_f64(&self) -> f64 {
        match self {
            Value::Float(v) => *v,
            Value::Int(v) => *v as f64,
            Value::Bool(b) => if *b { 1.0 } else { 0.0 },
            _ => 0.0,
        }
    }

    fn as_bool(&self) -> bool {
        match self {
            Value::Bool(b) => *b,
            Value::Int(v) => *v != 0,
            Value::Float(v) => *v != 0.0,
            _ => false,
        }
    }

    fn to_display(&self) -> String {
        match self {
            Value::Int(v) => v.to_string(),
            Value::Float(v) => format!("{:.6}", v),
            Value::Bool(b) => if *b { "1".to_string() } else { "0".to_string() },
            Value::Str(s) => s.clone(),
            Value::Unit => "unit".to_string(),
            Value::Table(t) => format!("table[{}](len={})", t.borrow().struct_name, t.borrow().len),
            Value::VecInt(v) => format!("vec[i64](len={})", v.borrow().len()),
            Value::VecFloat(v) => format!("vec[f64](len={})", v.borrow().len()),
            Value::RowRef { table, index } => {
                format!("{}[{}]", table.borrow().struct_name, index)
            }
        }
    }
}

enum Flow {
    None,
    Return(Value),
    Break,
    Continue,
}

pub struct Vm<'a> {
    structs: HashMap<String, &'a StructDef>,
    functions: HashMap<String, &'a FnDef>,
    start_time: Instant,
}

impl<'a> Vm<'a> {
    pub fn new(program: &'a Program) -> Self {
        let mut structs = HashMap::new();
        for s in &program.structs {
            structs.insert(s.name.clone(), s);
        }
        let mut functions = HashMap::new();
        for f in &program.functions {
            functions.insert(f.name.clone(), f);
        }
        Self {
            structs,
            functions,
            start_time: Instant::now(),
        }
    }

    pub fn run(&mut self) -> Result<Value, String> {
        self.call_fn("main", vec![])
    }

    fn call_fn(&mut self, name: &str, args: Vec<Value>) -> Result<Value, String> {
        match name {
            "print" => {
                let parts: Vec<String> = args.iter().map(Value::to_display).collect();
                println!("{}", parts.join(" "));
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
                    return Err("index hors bornes".to_string());
                }
                return Ok(Value::Str(
                    String::from_utf8_lossy(&s[i as usize..i as usize + 1]).into_owned(),
                ));
            }
            "str_code" => {
                let s = str_arg(&args, 0).as_bytes();
                let i = args.get(1).map(|v| v.as_i64()).unwrap_or(-1);
                if i < 0 || i as usize >= s.len() {
                    return Err("index hors bornes".to_string());
                }
                return Ok(Value::Int(s[i as usize] as i64));
            }
            "str_from_code" => {
                let c = (args.first().map(|v| v.as_i64()).unwrap_or(0) & 0xFF) as u8;
                return Ok(Value::Str(String::from_utf8_lossy(&[c]).into_owned()));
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

        let func = *self
            .functions
            .get(name)
            .ok_or_else(|| format!("Fonction inconnue: {}", name))?;

        let mut env = HashMap::new();
        for (p, v) in func.params.iter().zip(args.into_iter()) {
            env.insert(p.name.clone(), v);
        }

        match self.exec_block(&func.body, &mut env)? {
            Flow::Return(v) => Ok(v),
            _ => Ok(Value::Unit),
        }
    }

    fn exec_block(&mut self, stmts: &[Stmt], env: &mut HashMap<String, Value>) -> Result<Flow, String> {
        for s in stmts {
            match self.exec_stmt(s, env)? {
                Flow::None => {}
                other => return Ok(other),
            }
        }
        Ok(Flow::None)
    }

    fn exec_stmt(&mut self, stmt: &Stmt, env: &mut HashMap<String, Value>) -> Result<Flow, String> {
        match stmt {
            Stmt::Let { name, value, .. } => {
                let v = self.eval_expr(value, env)?;
                env.insert(name.clone(), v);
                Ok(Flow::None)
            }
            Stmt::Assign {
                target, op, value, ..
            } => {
                let rhs = self.eval_expr(value, env)?;
                match target {
                    AssignTarget::Var(name) => {
                        let cur = env.get(name).cloned().unwrap_or(Value::Unit);
                        let new_v = apply_assign_op(cur, *op, rhs);
                        env.insert(name.clone(), new_v);
                    }
                    AssignTarget::Field(obj, field) => {
                        if let Some(Value::RowRef { table, index }) = env.get(obj).cloned() {
                            let mut tbl = table.borrow_mut();
                            if let Some(col) = tbl.columns.get_mut(field) {
                                let cur = Value::Float(col[index]);
                                let new_v = apply_assign_op(cur, *op, rhs);
                                col[index] = new_v.as_f64();
                            }
                        }
                    }
                    AssignTarget::Index(arr, idx_expr) => {
                        let idx = self.eval_expr(idx_expr, env)?.as_i64() as usize;
                        match env.get(arr).cloned() {
                            Some(Value::VecInt(v)) => {
                                let mut b = v.borrow_mut();
                                if idx < b.len() {
                                    let cur = Value::Int(b[idx]);
                                    b[idx] = apply_assign_op(cur, *op, rhs).as_i64();
                                }
                            }
                            Some(Value::VecFloat(v)) => {
                                let mut b = v.borrow_mut();
                                if idx < b.len() {
                                    let cur = Value::Float(b[idx]);
                                    b[idx] = apply_assign_op(cur, *op, rhs).as_f64();
                                }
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
                    _ => {}
                }
                Ok(Flow::None)
            }
            Stmt::Region { body, .. } => self.exec_block(body, env),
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
            Expr::Var(name, _) => Ok(env
                .get(name)
                .cloned()
                .ok_or_else(|| format!("Variable inconnue à l'exécution: {}", name))?),
            Expr::Unary { op, rhs, .. } => {
                let v = self.eval_expr(rhs, env)?;
                Ok(match op {
                    UnOp::Neg => match v {
                        Value::Int(i) => Value::Int(-i),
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
                Ok(eval_binary(*op, l, r))
            }
            Expr::Call { name, args, .. } => {
                let mut eval_args = Vec::with_capacity(args.len());
                for a in args {
                    eval_args.push(self.eval_expr(a, env)?);
                }
                self.call_fn(name, eval_args)
            }
            Expr::Field { obj, field, .. } => {
                let o = self.eval_expr(obj, env)?;
                match o {
                    Value::Table(t) if field == "len" => Ok(Value::Int(t.borrow().len as i64)),
                    Value::VecInt(v) if field == "len" => Ok(Value::Int(v.borrow().len() as i64)),
                    Value::VecFloat(v) if field == "len" => Ok(Value::Int(v.borrow().len() as i64)),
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
                let i = self.eval_expr(index, env)?.as_i64() as usize;
                match o {
                    Value::VecInt(v) => Ok(Value::Int(v.borrow().get(i).copied().unwrap_or(0))),
                    Value::VecFloat(v) => Ok(Value::Float(v.borrow().get(i).copied().unwrap_or(0.0))),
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
                let n = self.eval_expr(count, env)?.as_i64().max(0) as usize;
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
                let n = self.eval_expr(count, env)?.as_i64().max(0) as usize;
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

fn apply_assign_op(cur: Value, op: AssignOp, rhs: Value) -> Value {
    match op {
        AssignOp::Assign => rhs,
        AssignOp::AddAssign => eval_binary(BinOp::Add, cur, rhs),
        AssignOp::SubAssign => eval_binary(BinOp::Sub, cur, rhs),
        AssignOp::MulAssign => eval_binary(BinOp::Mul, cur, rhs),
        AssignOp::DivAssign => eval_binary(BinOp::Div, cur, rhs),
    }
}

fn str_arg(args: &[Value], i: usize) -> &str {
    match args.get(i) {
        Some(Value::Str(s)) => s.as_str(),
        _ => "",
    }
}

fn str_arg_f64(args: &[Value], i: usize) -> f64 {
    args.get(i).map(|v| v.as_f64()).unwrap_or(0.0)
}

fn str_cmp_bytes(a: &str, b: &str) -> i64 {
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

fn str_find_bytes(hay: &str, needle: &str) -> i64 {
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

fn slice_str(s: &str, start: i64, end: i64) -> String {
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

fn parse_int_prefix(s: &str) -> i64 {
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

fn eval_binary(op: BinOp, l: Value, r: Value) -> Value {
    // --- Chaînes : concaténation, répétition, comparaisons (ordre octet, comme le natif) ---
    if op == BinOp::Add && (matches!(l, Value::Str(_)) || matches!(r, Value::Str(_))) {
        let s = match (&l, &r) {
            (Value::Str(a), Value::Str(b)) => format!("{}{}", a, b),
            (Value::Str(a), _) => format!("{}{}", a, r.to_display()),
            (_, Value::Str(b)) => format!("{}{}", l.to_display(), b),
            _ => unreachable!(),
        };
        return Value::Str(s);
    }
    if op == BinOp::Mul && (matches!(l, Value::Str(_)) || matches!(r, Value::Str(_))) {
        let (s, n) = match (&l, &r) {
            (Value::Str(a), _) => (a.clone(), r.as_i64()),
            (_, Value::Str(b)) => (b.clone(), l.as_i64()),
            _ => unreachable!(),
        };
        return Value::Str(if n <= 0 { String::new() } else { s.repeat(n as usize) });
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
        return Value::Bool(match op {
            BinOp::Eq => c == 0,
            BinOp::Ne => c != 0,
            BinOp::Lt => c < 0,
            BinOp::Le => c <= 0,
            BinOp::Gt => c > 0,
            BinOp::Ge => c >= 0,
            _ => false,
        });
    }

    let is_float = matches!(l, Value::Float(_)) || matches!(r, Value::Float(_));
    if is_float {
        let a = l.as_f64();
        let b = r.as_f64();
        return match op {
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
        };
    }

    let a = l.as_i64();
    let b = r.as_i64();
    match op {
        BinOp::Add => Value::Int(a.wrapping_add(b)),
        BinOp::Sub => Value::Int(a.wrapping_sub(b)),
        BinOp::Mul => Value::Int(a.wrapping_mul(b)),
        BinOp::Div => Value::Int(if b != 0 { a / b } else { 0 }),
        BinOp::Mod => Value::Int(if b != 0 { a % b } else { 0 }),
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
    }
}
