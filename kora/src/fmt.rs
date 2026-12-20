use crate::ast::*;

pub fn format_program(program: &Program) -> String {
    let mut out = String::new();
    // Fonctions `extern "C"` : blocs regroupes par bibliotheque (ordre d'apparition).
    let mut ei = 0usize;
    while ei < program.externs.len() {
        let lib = program.externs[ei].lib.clone();
        out.push_str("extern \"C\"");
        if let Some(l) = &lib {
            out.push_str(&format!(" \"{}\"", l));
        }
        out.push('\n');
        while ei < program.externs.len() && program.externs[ei].lib == lib {
            let ex = &program.externs[ei];
            let ps: Vec<String> = ex
                .params
                .iter()
                .map(|p| format!("{}: {}", p.name, p.ty.to_kora()))
                .collect();
            if matches!(ex.ret_ty, Type::Unit) {
                out.push_str(&format!("    fn {}({})\n", ex.name, ps.join(", ")));
            } else {
                out.push_str(&format!(
                    "    fn {}({}) -> {}\n",
                    ex.name,
                    ps.join(", "),
                    ex.ret_ty.to_kora()
                ));
            }
            ei += 1;
        }
        out.push('\n');
    }
    for e in &program.enums {
        out.push_str(&format!("enum {}\n", e.name));
        for v in &e.variants {
            if v.fields.is_empty() {
                out.push_str(&format!("    {}\n", v.name));
            } else {
                let fs: Vec<String> = v.fields.iter().map(|t| t.to_kora()).collect();
                out.push_str(&format!("    {}({})\n", v.name, fs.join(", ")));
            }
        }
        out.push('\n');
    }
    for c in &program.consts {
        out.push_str(&format!("const {}", c.name));
        if let Some(t) = &c.ty {
            out.push_str(&format!(": {}", t.to_kora()));
        }
        out.push_str(&format!(" = {}\n", fmt_expr(&c.value)));
    }
    if !program.consts.is_empty() {
        out.push('\n');
    }
    let mut first = true;
    for s in &program.structs {
        if s.name.contains('.') {
            continue;
        }
        if !first {
            out.push('\n');
        }
        first = false;
        fmt_struct_body(&mut out, s, &s.name, 0);
    }
    for f in &program.functions {
        if f.name.contains('.') {
            continue;
        }
        if !first {
            out.push('\n');
        }
        first = false;
        fmt_fn_body(&mut out, f, &f.name, 0);
    }
    // Modules : regrouper les éléments qualifiés `mod.item` par module (ordre d'apparition).
    let mut top_modules: Vec<String> = Vec::new();
    for name in program
        .structs
        .iter()
        .map(|s| &s.name)
        .chain(program.functions.iter().map(|f| &f.name))
    {
        if let Some((m, _)) = name.split_once('.') {
            if !top_modules.iter().any(|x| x == m) {
                top_modules.push(m.to_string());
            }
        }
    }
    let structs_ref: Vec<&StructDef> = program.structs.iter().collect();
    let fns_ref: Vec<&FnDef> = program.functions.iter().collect();
    for m in top_modules {
        if !first {
            out.push('\n');
        }
        first = false;
        out.push_str(&format!("mod {}\n", m));
        fmt_module_items(&mut out, &m, &structs_ref, &fns_ref, 1);
    }
    out
}

fn fmt_struct_body(out: &mut String, s: &StructDef, name: &str, indent: usize) {
    let pad = "    ".repeat(indent);
    out.push_str(&pad);
    if s.is_pub {
        out.push_str("pub ");
    }
    out.push_str(&format!("type {}\n", name));
    for f in &s.fields {
        out.push_str(&format!("{}    {}: {}\n", pad, f.name, f.ty.to_kora()));
    }
}

fn fmt_fn_body(out: &mut String, f: &FnDef, name: &str, indent: usize) {
    let pad = "    ".repeat(indent);
    out.push_str(&pad);
    if f.is_pub {
        out.push_str("pub ");
    }
    out.push_str(&format!("fn {}", name));
    if !f.type_params.is_empty() {
        out.push_str(&format!("[{}]", f.type_params.join(", ")));
    }
    out.push('(');
    for (pi, p) in f.params.iter().enumerate() {
        if pi > 0 {
            out.push_str(", ");
        }
        if p.is_mut {
            out.push_str("mut ");
        }
        out.push_str(&format!("{}: {}", p.name, p.ty.to_kora()));
    }
    out.push(')');
    if f.ret_ty != Type::Unit {
        out.push_str(&format!(" -> {}", f.ret_ty.to_kora()));
    }
    for eff in &f.effects {
        out.push_str(&format!(" !{}", eff.as_str()));
    }
    out.push('\n');
    for req in &f.requires {
        out.push_str(&format!("{}    requires {}\n", pad, fmt_expr(req)));
    }
    for stmt in &f.body {
        fmt_stmt(stmt, indent + 1, out);
    }
}

fn fmt_module_items(
    out: &mut String,
    prefix: &str,
    structs: &[&StructDef],
    fns: &[&FnDef],
    indent: usize,
) {
    let pad = "    ".repeat(indent);
    let head = format!("{}.", prefix);
    for s in structs {
        if let Some(rest) = s.name.strip_prefix(&head) {
            if !rest.contains('.') {
                fmt_struct_body(out, s, rest, indent);
            }
        }
    }
    for f in fns {
        if let Some(rest) = f.name.strip_prefix(&head) {
            if !rest.contains('.') {
                fmt_fn_body(out, f, rest, indent);
            }
        }
    }
    let mut subs: Vec<String> = Vec::new();
    for name in structs
        .iter()
        .map(|s| &s.name)
        .chain(fns.iter().map(|f| &f.name))
    {
        if let Some(rest) = name.strip_prefix(&head) {
            if let Some((sub, _)) = rest.split_once('.') {
                if !subs.iter().any(|x| x == sub) {
                    subs.push(sub.to_string());
                }
            }
        }
    }
    for sub in subs {
        out.push_str(&format!("{}mod {}\n", pad, sub));
        let full = format!("{}.{}", prefix, sub);
        fmt_module_items(out, &full, structs, fns, indent + 1);
    }
}

fn fmt_stmt(stmt: &Stmt, indent: usize, out: &mut String) {
    let pad = "    ".repeat(indent);
    match stmt {
        Stmt::Let {
            is_const,
            is_mut,
            name,
            ty,
            value,
            ..
        } => {
            out.push_str(&pad);
            out.push_str(if *is_const {
                "const "
            } else if *is_mut {
                "let mut "
            } else {
                "let "
            });
            out.push_str(name);
            if let Some(t) = ty {
                out.push_str(&format!(": {}", t.to_kora()));
            }
            out.push_str(&format!(" = {}\n", fmt_expr(value)));
        }
        Stmt::Destructure { names, value, .. } => {
            let ns: Vec<String> = names
                .iter()
                .map(|(n, m)| if *m { format!("mut {}", n) } else { n.clone() })
                .collect();
            out.push_str(&format!("{}let ({}) = {}\n", pad, ns.join(", "), fmt_expr(value)));
        }
        Stmt::Assign {
            target, op, value, ..
        } => {
            let op_s = match op {
                AssignOp::Assign => "=",
                AssignOp::AddAssign => "+=",
                AssignOp::SubAssign => "-=",
                AssignOp::MulAssign => "*=",
                AssignOp::DivAssign => "/=",
            };
            let t = match target {
                AssignTarget::Var(n) => n.clone(),
                AssignTarget::Field(o, path) => format!("{}.{}", o, path.join(".")),
                AssignTarget::Index(a, i) => format!("{}[{}]", a, fmt_expr(i)),
            };
            out.push_str(&format!("{}{} {} {}\n", pad, t, op_s, fmt_expr(value)));
        }
        Stmt::If {
            cond,
            then_body,
            else_body,
            ..
        } => {
            out.push_str(&format!("{}if {}\n", pad, fmt_expr(cond)));
            for s in then_body {
                fmt_stmt(s, indent + 1, out);
            }
            if !else_body.is_empty() {
                out.push_str(&format!("{}else\n", pad));
                for s in else_body {
                    fmt_stmt(s, indent + 1, out);
                }
            }
        }
        Stmt::While { cond, body, .. } => {
            out.push_str(&format!("{}while {}\n", pad, fmt_expr(cond)));
            for s in body {
                fmt_stmt(s, indent + 1, out);
            }
        }
        Stmt::ForRange {
            var,
            start,
            end,
            body,
            ..
        } => {
            out.push_str(&format!(
                "{}for {} in {}..{}\n",
                pad,
                var,
                fmt_expr(start),
                fmt_expr(end)
            ));
            for s in body {
                fmt_stmt(s, indent + 1, out);
            }
        }
        Stmt::ForIn {
            var, iter, body, ..
        } => {
            out.push_str(&format!("{}for {} in {}\n", pad, var, fmt_expr(iter)));
            for s in body {
                fmt_stmt(s, indent + 1, out);
            }
        }
        Stmt::Match { scrutinee, arms, .. } => {
            out.push_str(&format!("{}match {}\n", pad, fmt_expr(scrutinee)));
            for arm in arms {
                let pat = match &arm.pattern {
                    Pattern::Wildcard => "_".to_string(),
                    Pattern::Variant { enum_name, variant, bindings } => {
                        let head = match enum_name {
                            Some(e) => format!("{}.{}", e, variant),
                            None => variant.clone(),
                        };
                        if bindings.is_empty() {
                            head
                        } else {
                            format!("{}({})", head, bindings.join(", "))
                        }
                    }
                };
                out.push_str(&format!("{}{}\n", "    ".repeat(indent + 1), pat));
                for st in &arm.body {
                    fmt_stmt(st, indent + 2, out);
                }
            }
        }
        Stmt::Defer { body, .. } => {
            let simple = body.len() == 1
                && matches!(
                    &body[0],
                    Stmt::Let { .. }
                        | Stmt::Assign { .. }
                        | Stmt::Expr { .. }
                        | Stmt::Return { .. }
                        | Stmt::Break(_)
                        | Stmt::Continue(_)
                );
            if simple {
                let mut one = String::new();
                fmt_stmt(&body[0], 0, &mut one);
                out.push_str(&format!("{}defer {}\n", pad, one.trim_end()));
            } else {
                out.push_str(&format!("{}defer\n", pad));
                for s in body {
                    fmt_stmt(s, indent + 1, out);
                }
            }
        }
        Stmt::Region { name, body, .. } => {
            out.push_str(&format!("{}region {}\n", pad, name));
            for s in body {
                fmt_stmt(s, indent + 1, out);
            }
        }
        Stmt::Return { value, .. } => match value {
            Some(v) => out.push_str(&format!("{}return {}\n", pad, fmt_expr(v))),
            None => out.push_str(&format!("{}return\n", pad)),
        },
        Stmt::Expr { expr, .. } => out.push_str(&format!("{}{}\n", pad, fmt_expr(expr))),
        Stmt::Break(_) => out.push_str(&format!("{}break\n", pad)),
        Stmt::Continue(_) => out.push_str(&format!("{}continue\n", pad)),
    }
}

pub fn fmt_expr(expr: &Expr) -> String {
    match expr {
        Expr::Int(v, _) => v.to_string(),
        Expr::Float(v, _) => {
            let t = format!("{}", v);
            if t.contains('.') || t.contains('e') || t.contains('E') {
                t
            } else {
                format!("{}.0", t)
            }
        }
        Expr::Bool(b, _) => b.to_string(),
        Expr::Str(s, _) => format!("\"{}\"", s),
        Expr::Interp { parts, .. } => {
            let mut out = String::from("\"");
            for p in parts {
                match p {
                    InterpPart::Lit(l) => {
                        for c in l.chars() {
                            match c {
                                '{' => out.push_str("{{"),
                                '}' => out.push_str("}}"),
                                _ => out.push(c),
                            }
                        }
                    }
                    InterpPart::Expr(e) => out.push_str(&format!("{{{}}}", fmt_expr(e))),
                }
            }
            out.push('"');
            out
        }
        Expr::Var(n, _) => n.clone(),
        Expr::Unary { op, rhs, .. } => match op {
            UnOp::Neg => format!("-{}", fmt_expr(rhs)),
            UnOp::Not => format!("not {}", fmt_expr(rhs)),
        },
        Expr::Binary { op, lhs, rhs, .. } => {
            let s = match op {
                BinOp::Add => "+",
                BinOp::Sub => "-",
                BinOp::Mul => "*",
                BinOp::Div => "/",
                BinOp::Mod => "%",
                BinOp::Eq => "==",
                BinOp::Ne => "!=",
                BinOp::Lt => "<",
                BinOp::Le => "<=",
                BinOp::Gt => ">",
                BinOp::Ge => ">=",
                BinOp::And => "and",
                BinOp::Or => "or",
                BinOp::BitAnd => "&",
                BinOp::BitOr => "|",
                BinOp::BitXor => "^",
                BinOp::Shl => "<<",
                BinOp::Shr => ">>",
            };
            format!("{} {} {}", fmt_expr(lhs), s, fmt_expr(rhs))
        }
        Expr::Call { name, args, .. } => {
            let parts: Vec<String> = args.iter().map(fmt_expr).collect();
            format!("{}({})", name, parts.join(", "))
        }
        Expr::EnumCtor { enum_name, variant, args, .. } => {
            if args.is_empty() {
                format!("{}.{}", enum_name, variant)
            } else {
                let parts: Vec<String> = args.iter().map(fmt_expr).collect();
                format!("{}.{}({})", enum_name, variant, parts.join(", "))
            }
        }
        Expr::StructLit { struct_name, fields, .. } => {
            let parts: Vec<String> = fields
                .iter()
                .map(|(n, v, _)| format!("{}: {}", n, fmt_expr(v)))
                .collect();
            format!("{} {{ {} }}", struct_name, parts.join(", "))
        }
        Expr::Tuple { elems, .. } => {
            let parts: Vec<String> = elems.iter().map(fmt_expr).collect();
            if parts.len() == 1 {
                format!("({},)", parts[0])
            } else {
                format!("({})", parts.join(", "))
            }
        }
        Expr::Slice { obj, start, end, .. } => {
            format!("{}[{}..{}]", fmt_expr(obj), fmt_expr(start), fmt_expr(end))
        }
        Expr::Lambda { params, body, .. } => {
            format!("|{}| {}", params.join(", "), fmt_expr(body))
        }
        Expr::Field { obj, field, .. } => format!("{}.{}", fmt_expr(obj), field),
        Expr::Index { obj, index, .. } => format!("{}[{}]", fmt_expr(obj), fmt_expr(index)),
        Expr::Cast { expr, ty, .. } => format!("{} as {}", fmt_expr(expr), ty.to_kora()),
        Expr::TableNew {
            struct_name, count, ..
        } => format!("table[{}]({})", struct_name, fmt_expr(count)),
        Expr::VecNew {
            elem_ty,
            count,
            init,
            ..
        } => format!("vec[{}]({}, {})", elem_ty.to_kora(), fmt_expr(count), fmt_expr(init)),
    }
}
