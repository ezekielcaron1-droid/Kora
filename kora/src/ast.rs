#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub line: usize,
    pub col: usize,
    pub end_col: usize,
}

impl Span {
    pub fn new(line: usize, col: usize, end_col: usize) -> Self {
        Self { line, col, end_col }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Type {
    I64,
    F32,
    F64,
    Bool,
    Str,
    Unit,
    Named(String),
    Table(String),
    Array(Box<Type>),
    Tuple(Vec<Type>),
    Slice(Box<Type>),
    Fn {
        params: Vec<Type>,
        ret: Box<Type>,
    },
    Unknown,
}

impl Type {
    pub fn to_kora(&self) -> String {
        match self {
            Type::I64 => "i64".to_string(),
            Type::F32 => "f32".to_string(),
            Type::F64 => "f64".to_string(),
            Type::Bool => "bool".to_string(),
            Type::Str => "str".to_string(),
            Type::Unit => "unit".to_string(),
            Type::Named(n) => n.clone(),
            Type::Table(n) => format!("table[{}]", n),
            Type::Array(inner) => format!("vec[{}]", inner.to_kora()),
            Type::Slice(inner) => format!("slice[{}]", inner.to_kora()),
            Type::Fn { params, ret } => {
                let ps: Vec<String> = params.iter().map(|t| t.to_kora()).collect();
                if matches!(ret.as_ref(), Type::Unit) {
                    format!("fn({})", ps.join(", "))
                } else {
                    format!("fn({}) -> {}", ps.join(", "), ret.to_kora())
                }
            }
            Type::Tuple(elems) => {
                let parts: Vec<String> = elems.iter().map(|t| t.to_kora()).collect();
                if parts.len() == 1 {
                    format!("({},)", parts[0])
                } else {
                    format!("({})", parts.join(", "))
                }
            }
            Type::Unknown => "?".to_string(),
        }
    }

    pub fn is_float(&self) -> bool {
        matches!(self, Type::F32 | Type::F64)
    }

    #[allow(dead_code)]
    pub fn is_numeric(&self) -> bool {
        matches!(self, Type::I64 | Type::F32 | Type::F64)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Effect {
    Io,
    Alloc,
    Mut,
    /// Appels FFI Win32 / accès mémoire brut (`win`, `mem_*`, `fn_addr`, `ptr_str`).
    /// Non sûr par conception : la signature doit le déclarer explicitement.
    Ffi,
}

impl Effect {
    pub fn as_str(&self) -> &'static str {
        match self {
            Effect::Io => "io",
            Effect::Alloc => "alloc",
            Effect::Mut => "mut",
            Effect::Ffi => "ffi",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Program {
    pub imports: Vec<(String, Span)>,
    pub externs: Vec<ExternFn>,
    pub consts: Vec<ConstDef>,
    pub enums: Vec<EnumDef>,
    pub structs: Vec<StructDef>,
    pub functions: Vec<FnDef>,
}

/// Fonction C declaree dans un bloc `extern "C" ["dll"]` (FFI portable, effet `!ffi`).
#[derive(Debug, Clone)]
pub struct ExternFn {
    pub name: String,
    /// Bibliotheque (DLL) cote Windows ; `None` = bibliotheque C par defaut (`ucrtbase.dll`).
    /// Ignoree cote Linux (les symboles sont resolus dans libc.so.6 / libm.so.6).
    pub lib: Option<String>,
    pub params: Vec<Param>,
    pub ret_ty: Type,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct ConstDef {
    pub name: String,
    pub ty: Option<Type>,
    pub value: Expr,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct EnumDef {
    pub name: String,
    pub variants: Vec<EnumVariant>,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct EnumVariant {
    pub name: String,
    pub fields: Vec<Type>,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct MatchArm {
    pub pattern: Pattern,
    pub body: Vec<Stmt>,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub enum Pattern {
    Wildcard,
    Variant {
        enum_name: Option<String>,
        variant: String,
        bindings: Vec<String>,
    },
}

#[derive(Debug, Clone)]
pub struct StructDef {
    pub name: String,
    pub is_pub: bool,
    pub fields: Vec<FieldDef>,
    pub span: Span,
}

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct FieldDef {
    pub name: String,
    pub ty: Type,
    pub span: Span,
}

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct Param {
    pub is_mut: bool,
    pub name: String,
    pub ty: Type,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct FnDef {
    pub name: String,
    pub is_pub: bool,
    pub type_params: Vec<String>,
    pub params: Vec<Param>,
    pub ret_ty: Type,
    pub effects: Vec<Effect>,
    pub requires: Vec<Expr>,
    pub body: Vec<Stmt>,
    pub span: Span,
}

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub enum Stmt {
    Let {
        is_const: bool,
        is_mut: bool,
        name: String,
        ty: Option<Type>,
        value: Expr,
        span: Span,
    },
    Destructure {
        names: Vec<(String, bool)>,
        value: Expr,
        span: Span,
    },
    Assign {
        target: AssignTarget,
        op: AssignOp,
        value: Expr,
        span: Span,
    },
    If {
        cond: Expr,
        then_body: Vec<Stmt>,
        else_body: Vec<Stmt>,
        span: Span,
    },
    While {
        cond: Expr,
        body: Vec<Stmt>,
        span: Span,
    },
    ForRange {
        var: String,
        start: Expr,
        end: Expr,
        body: Vec<Stmt>,
        span: Span,
    },
    ForIn {
        var: String,
        iter: Expr,
        body: Vec<Stmt>,
        span: Span,
    },
    Match {
        scrutinee: Expr,
        arms: Vec<MatchArm>,
        span: Span,
    },
    Region {
        name: String,
        body: Vec<Stmt>,
        span: Span,
    },
    Defer {
        body: Vec<Stmt>,
        span: Span,
    },
    Return {
        value: Option<Expr>,
        span: Span,
    },
    Expr {
        expr: Expr,
        span: Span,
    },
    Break(Span),
    Continue(Span),
}

impl Stmt {
    /// Ligne source de debut du statement (pour les tables de debug DWARF/COFF).
    pub fn span(&self) -> Span {
        match self {
            Stmt::Let { span, .. }
            | Stmt::Destructure { span, .. }
            | Stmt::Assign { span, .. }
            | Stmt::If { span, .. }
            | Stmt::While { span, .. }
            | Stmt::ForRange { span, .. }
            | Stmt::ForIn { span, .. }
            | Stmt::Match { span, .. }
            | Stmt::Region { span, .. }
            | Stmt::Defer { span, .. }
            | Stmt::Return { span, .. }
            | Stmt::Expr { span, .. } => *span,
            Stmt::Break(s) | Stmt::Continue(s) => *s,
        }
    }
}

#[derive(Debug, Clone)]
pub enum AssignTarget {
    Var(String),
    Field(String, Vec<String>),
    Index(String, Expr),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssignOp {
    Assign,
    AddAssign,
    SubAssign,
    MulAssign,
    DivAssign,
}

#[derive(Debug, Clone)]
pub enum InterpPart {
    Lit(String),
    Expr(Expr),
}

#[derive(Debug, Clone)]
pub enum Expr {
    Int(i64, Span),
    Float(f64, Span),
    Bool(bool, Span),
    Str(String, Span),
    Var(String, Span),
    Unary {
        op: UnOp,
        rhs: Box<Expr>,
        span: Span,
    },
    Binary {
        op: BinOp,
        lhs: Box<Expr>,
        rhs: Box<Expr>,
        span: Span,
    },
    Call {
        name: String,
        args: Vec<Expr>,
        span: Span,
    },
    EnumCtor {
        enum_name: String,
        variant: String,
        args: Vec<Expr>,
        span: Span,
    },
    Field {
        obj: Box<Expr>,
        field: String,
        span: Span,
    },
    Tuple {
        elems: Vec<Expr>,
        span: Span,
    },
    Lambda {
        params: Vec<String>,
        body: Box<Expr>,
        span: Span,
    },
    Interp {
        parts: Vec<InterpPart>,
        span: Span,
    },
    Slice {
        obj: Box<Expr>,
        start: Box<Expr>,
        end: Box<Expr>,
        span: Span,
    },
    StructLit {
        struct_name: String,
        fields: Vec<(String, Expr, Span)>,
        span: Span,
    },
    Index {
        obj: Box<Expr>,
        index: Box<Expr>,
        span: Span,
    },
    Cast {
        expr: Box<Expr>,
        ty: Type,
        span: Span,
    },
    TableNew {
        struct_name: String,
        count: Box<Expr>,
        span: Span,
    },
    VecNew {
        elem_ty: Type,
        count: Box<Expr>,
        init: Box<Expr>,
        span: Span,
    },
}

impl Expr {
    pub fn span(&self) -> Span {
        match self {
            Expr::Int(_, s)
            | Expr::Float(_, s)
            | Expr::Bool(_, s)
            | Expr::Str(_, s)
            | Expr::Var(_, s)
            | Expr::Unary { span: s, .. }
            | Expr::Binary { span: s, .. }
            | Expr::Call { span: s, .. }
            | Expr::EnumCtor { span: s, .. }
            | Expr::Field { span: s, .. }
            | Expr::StructLit { span: s, .. }
            | Expr::Tuple { span: s, .. }
            | Expr::Slice { span: s, .. }
            | Expr::Lambda { span: s, .. }
            | Expr::Interp { span: s, .. }
            | Expr::Index { span: s, .. }
            | Expr::Cast { span: s, .. }
            | Expr::TableNew { span: s, .. }
            | Expr::VecNew { span: s, .. } => *s,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnOp {
    Neg,
    Not,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
    BitAnd,
    BitOr,
    BitXor,
    Shl,
    Shr,
}
