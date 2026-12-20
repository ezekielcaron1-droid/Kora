use crate::ast::*;

pub fn format_program(program: &Program) -> String {
    let mut out = String::new();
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
    for s in &program.structs {
        out.push_str(&format!("type {}\n", s.name));
        for f in &s.fields {
            out.push_str(&format!("    {}: {}\n", f.name, f.ty.to_kora()));
        }
        out.push('\n');
    }
    for (i, f) in program.functions.iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        out.push_str(&format!("fn {}", f.name));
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
            out.push_str(&format!("    requires {}\n", fmt_expr(req)));
        }
        for stmt in &f.body {
            fmt_stmt(stmt, 1, &mut out);
        }
    }
    out
}

fn fmt_stmt(stmt: &Stmt, indent: usize, out: &mut String) {
    let pad = "    ".repeat(indent);
    match stmt {
        Stmt::Let {
            is_mut,
            name,
            ty,
            value,
            ..
        } => {
            out.push_str(&pad);
            out.push_str(if *is_mut { "let mut " } else { "let " });
            out.push_str(name);
            if let Some(t) = ty {
                out.push_str(&format!(": {}", t.to_kora()));
            }
            out.push_str(&format!(" = {}\n", fmt_expr(value)));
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

fn fmt_expr(expr: &Expr) -> String {
    match expr {
        Expr::Int(v, _) => v.to_string(),
        Expr::Float(v, _) => format!("{}", v),
        Expr::Bool(b, _) => b.to_string(),
        Expr::Str(s, _) => format!("\"{}\"", s),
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
