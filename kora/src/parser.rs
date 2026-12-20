use crate::ast::*;
use crate::lexer::{Token, TokenKind};

#[derive(Debug, Clone)]
pub struct ParseError {
    pub message: String,
    pub span: Span,
}

/// Limite d'imbrication des expressions (parenthèses, appels, opérateurs unaires).
/// Protège la pile du parseur contre les entrées hostiles (fuzzing) au lieu
/// de laisser un débordement de pile natif.
const MAX_EXPR_DEPTH: usize = 100;

pub struct Parser {
    tokens: Vec<Token>,
    pos: usize,
    expr_depth: usize,
}

impl Parser {
    pub fn new(tokens: Vec<Token>) -> Self {
        Self {
            tokens,
            pos: 0,
            expr_depth: 0,
        }
    }

    fn peek(&self) -> &Token {
        self.tokens
            .get(self.pos)
            .unwrap_or_else(|| self.tokens.last().unwrap())
    }

    fn peek_kind(&self) -> &TokenKind {
        &self.peek().kind
    }

    fn peek_at(&self, offset: usize) -> &TokenKind {
        self.tokens
            .get(self.pos + offset)
            .map(|t| &t.kind)
            .unwrap_or(&TokenKind::Eof)
    }

    fn advance(&mut self) -> Token {
        let tok = self.peek().clone();
        if self.pos < self.tokens.len() {
            self.pos += 1;
        }
        tok
    }

    fn skip_newlines(&mut self) {
        while matches!(self.peek_kind(), TokenKind::Newline) {
            self.advance();
        }
    }

    fn expect(&mut self, expected: &TokenKind, label: &str) -> Result<Token, ParseError> {
        if self.peek_kind() == expected {
            Ok(self.advance())
        } else {
            Err(ParseError {
                message: format!("Attendu {}, trouvé {:?}", label, self.peek_kind()),
                span: self.peek().span,
            })
        }
    }

    fn expect_ident(&mut self, label: &str) -> Result<(String, Span), ParseError> {
        match self.peek_kind().clone() {
            TokenKind::Ident(s) => {
                let sp = self.advance().span;
                Ok((s, sp))
            }
            other => Err(ParseError {
                message: format!("Attendu {}, trouvé {:?}", label, other),
                span: self.peek().span,
            }),
        }
    }

    pub fn parse_program(&mut self) -> Result<Program, ParseError> {
        let mut imports: Vec<(String, Span)> = Vec::new();
        let mut externs: Vec<ExternFn> = Vec::new();
        let mut consts = Vec::new();
        let mut enums = Vec::new();
        let mut structs = Vec::new();
        let mut functions = Vec::new();

        self.skip_newlines();
        while !matches!(self.peek_kind(), TokenKind::Eof) {
            match self.peek_kind() {
                TokenKind::Import => {
                    self.advance();
                    match self.peek_kind().clone() {
                        TokenKind::Str(path) => {
                            let sp = self.advance().span;
                            imports.push((path, sp));
                        }
                        other => {
                            return Err(ParseError {
                                message: format!("Attendu une chaine apres `import`, trouve {:?}", other),
                                span: self.peek().span,
                            });
                        }
                    }
                }
                TokenKind::Extern => {
                    self.parse_extern(&mut externs)?;
                }
                TokenKind::Const => {
                    let kw = self.advance();
                    let (name, _) = self.expect_ident("nom de constante")?;
                    let ty = if matches!(self.peek_kind(), TokenKind::Colon) {
                        self.advance();
                        Some(self.parse_type()?)
                    } else {
                        None
                    };
                    self.expect(&TokenKind::Eq, "`=`")?;
                    let value = self.parse_expr()?;
                    self.skip_newlines();
                    consts.push(ConstDef {
                        name,
                        ty,
                        value,
                        span: kw.span,
                    });
                }
                TokenKind::Enum
                | TokenKind::Type
                | TokenKind::Fn
                | TokenKind::Pub
                | TokenKind::Mod => {
                    self.parse_module_item("", &mut enums, &mut structs, &mut functions)?;
                }
                other => {
                    return Err(ParseError {
                        message: format!(
                            "Déclaration de premier niveau invalide: {:?} (attendu `fn` ou `type`)",
                            other
                        ),
                        span: self.peek().span,
                    });
                }
            }
            self.skip_newlines();
        }

        Ok(Program { imports, externs, consts, enums, structs, functions })
    }

    /// Bloc `extern "C" ["dll"]` : declarations de fonctions C, un `fn` par ligne.
    fn parse_extern(&mut self, externs: &mut Vec<ExternFn>) -> Result<(), ParseError> {
        let kw = self.expect(&TokenKind::Extern, "`extern`")?;
        match self.peek_kind().clone() {
            TokenKind::Str(abi) if abi == "C" => {
                self.advance();
            }
            other => {
                return Err(ParseError {
                    message: format!(
                        "Attendu \"C\" apres `extern` (trouve {:?}) : seul l'ABI C est supportee",
                        other
                    ),
                    span: self.peek().span,
                });
            }
        }
        let lib = match self.peek_kind().clone() {
            TokenKind::Str(dll) => {
                let sp = self.advance().span;
                if dll.is_empty() || dll.contains('\0') {
                    return Err(ParseError {
                        message: "Nom de bibliotheque invalide apres `extern \"C\"`".to_string(),
                        span: sp,
                    });
                }
                Some(dll)
            }
            _ => None,
        };
        self.skip_newlines();
        self.expect(&TokenKind::Indent, "bloc indent pour `extern`")?;
        self.skip_newlines();
        while !matches!(self.peek_kind(), TokenKind::Dedent | TokenKind::Eof) {
            if !matches!(self.peek_kind(), TokenKind::Fn) {
                return Err(ParseError {
                    message: format!(
                        "Declaration invalide dans `extern \"C\"`: {:?} (attendu `fn`)",
                        self.peek_kind()
                    ),
                    span: self.peek().span,
                });
            }
            self.advance();
            let (name, nspan) = self.expect_ident("nom de fonction externe")?;
            self.expect(&TokenKind::LParen, "`(`")?;
            let mut params = Vec::new();
            while !matches!(self.peek_kind(), TokenKind::RParen | TokenKind::Eof) {
                if matches!(self.peek_kind(), TokenKind::Mut) {
                    return Err(ParseError {
                        message: "`mut` est interdit dans une declaration `extern \"C\"`".to_string(),
                        span: self.peek().span,
                    });
                }
                let (pname, pspan) = self.expect_ident("nom de parametre")?;
                self.expect(&TokenKind::Colon, "`:`")?;
                let ty = self.parse_type()?;
                params.push(Param {
                    is_mut: false,
                    name: pname,
                    ty,
                    span: pspan,
                });
                if matches!(self.peek_kind(), TokenKind::Comma) {
                    self.advance();
                } else {
                    break;
                }
            }
            self.expect(&TokenKind::RParen, "`)`")?;
            let ret_ty = if matches!(self.peek_kind(), TokenKind::Arrow) {
                self.advance();
                self.parse_type()?
            } else {
                Type::Unit
            };
            externs.push(ExternFn {
                name,
                lib: lib.clone(),
                params,
                ret_ty,
                span: nspan,
            });
            self.skip_newlines();
        }
        if matches!(self.peek_kind(), TokenKind::Dedent) {
            self.advance();
        }
        let _ = kw;
        Ok(())
    }

    fn parse_module_item(
        &mut self,
        prefix: &str,
        enums: &mut Vec<EnumDef>,
        structs: &mut Vec<StructDef>,
        functions: &mut Vec<FnDef>,
    ) -> Result<(), ParseError> {
        let is_pub = if matches!(self.peek_kind(), TokenKind::Pub) {
            self.advance();
            true
        } else {
            false
        };
        match self.peek_kind() {
            TokenKind::Fn => {
                let mut f = self.parse_fn()?;
                f.is_pub = is_pub;
                if !prefix.is_empty() {
                    f.name = format!("{}.{}", prefix, f.name);
                }
                functions.push(f);
            }
            TokenKind::Type => {
                let mut st = self.parse_struct()?;
                st.is_pub = is_pub;
                if !prefix.is_empty() {
                    st.name = format!("{}.{}", prefix, st.name);
                }
                structs.push(st);
            }
            TokenKind::Enum => {
                if prefix.is_empty() {
                    enums.push(self.parse_enum()?);
                } else {
                    return Err(ParseError {
                        message: "`enum` dans un `mod` : non supporté (déclarez l'enum au niveau supérieur)".to_string(),
                        span: self.peek().span,
                    });
                }
            }
            TokenKind::Mod => {
                self.parse_mod(prefix, structs, functions)?;
            }
            other => {
                return Err(ParseError {
                    message: format!(
                        "Déclaration invalide: {:?} (attendu `fn`, `type`, `enum` ou `mod`)",
                        other
                    ),
                    span: self.peek().span,
                });
            }
        }
        Ok(())
    }

    fn parse_mod(
        &mut self,
        prefix: &str,
        structs: &mut Vec<StructDef>,
        functions: &mut Vec<FnDef>,
    ) -> Result<(), ParseError> {
        self.expect(&TokenKind::Mod, "`mod`")?;
        let (name, _) = self.expect_ident("nom de module")?;
        self.skip_newlines();
        self.expect(&TokenKind::Indent, "bloc indenté pour `mod`")?;
        let new_prefix = if prefix.is_empty() {
            name
        } else {
            format!("{}.{}", prefix, name)
        };
        let mut local_enums: Vec<EnumDef> = Vec::new();
        self.skip_newlines();
        while !matches!(self.peek_kind(), TokenKind::Dedent | TokenKind::Eof) {
            self.parse_module_item(&new_prefix, &mut local_enums, structs, functions)?;
            self.skip_newlines();
        }
        if matches!(self.peek_kind(), TokenKind::Dedent) {
            self.advance();
        }
        Ok(())
    }

    fn parse_enum(&mut self) -> Result<EnumDef, ParseError> {
        let kw = self.expect(&TokenKind::Enum, "`enum`")?;
        let (name, _) = self.expect_ident("nom d'enum")?;
        self.skip_newlines();
        self.expect(&TokenKind::Indent, "bloc indenté pour `enum`")?;
        let mut variants = Vec::new();
        self.skip_newlines();
        while !matches!(self.peek_kind(), TokenKind::Dedent | TokenKind::Eof) {
            let (vname, vspan) = self.expect_ident("nom de variante")?;
            let mut fields = Vec::new();
            if matches!(self.peek_kind(), TokenKind::LParen) {
                self.advance();
                while !matches!(self.peek_kind(), TokenKind::RParen | TokenKind::Eof) {
                    fields.push(self.parse_type()?);
                    if matches!(self.peek_kind(), TokenKind::Comma) {
                        self.advance();
                    } else {
                        break;
                    }
                }
                self.expect(&TokenKind::RParen, "`)`")?;
            }
            variants.push(EnumVariant { name: vname, fields, span: vspan });
            self.skip_newlines();
        }
        if matches!(self.peek_kind(), TokenKind::Dedent) {
            self.advance();
        }
        Ok(EnumDef { name, variants, span: kw.span })
    }

    fn parse_struct(&mut self) -> Result<StructDef, ParseError> {
        let kw = self.expect(&TokenKind::Type, "`type`")?;
        let (name, _) = self.expect_ident("nom de type")?;
        self.skip_newlines();
        self.expect(&TokenKind::Indent, "bloc indenté pour `type`")?;

        let mut fields = Vec::new();
        self.skip_newlines();
        while !matches!(self.peek_kind(), TokenKind::Dedent | TokenKind::Eof) {
            let (fname, fspan) = self.expect_ident("nom de champ")?;
            self.expect(&TokenKind::Colon, "`:`")?;
            let ty = self.parse_type()?;
            fields.push(FieldDef {
                name: fname,
                ty,
                span: fspan,
            });
            self.skip_newlines();
        }
        if matches!(self.peek_kind(), TokenKind::Dedent) {
            self.advance();
        }

        Ok(StructDef {
            name,
            is_pub: false,
            fields,
            span: kw.span,
        })
    }

    fn parse_type(&mut self) -> Result<Type, ParseError> {
        match self.peek_kind().clone() {
            TokenKind::LParen => {
                self.advance();
                let mut elems = Vec::new();
                while !matches!(self.peek_kind(), TokenKind::RParen | TokenKind::Eof) {
                    elems.push(self.parse_type()?);
                    if matches!(self.peek_kind(), TokenKind::Comma) {
                        self.advance();
                    } else {
                        break;
                    }
                }
                self.expect(&TokenKind::RParen, "`)`")?;
                Ok(Type::Tuple(elems))
            }
            TokenKind::Table => {
                self.advance();
                self.expect(&TokenKind::LBracket, "`[`")?;
                let (name, _) = self.expect_ident("nom de type pour `table[...]`")?;
                self.expect(&TokenKind::RBracket, "`]`")?;
                Ok(Type::Table(name))
            }
            TokenKind::Vec => {
                self.advance();
                self.expect(&TokenKind::LBracket, "`[`")?;
                let inner = self.parse_type()?;
                self.expect(&TokenKind::RBracket, "`]`")?;
                Ok(Type::Array(Box::new(inner)))
            }
            TokenKind::Slice => {
                self.advance();
                self.expect(&TokenKind::LBracket, "`[`")?;
                let inner = self.parse_type()?;
                self.expect(&TokenKind::RBracket, "`]`")?;
                Ok(Type::Slice(Box::new(inner)))
            }
            TokenKind::Fn => {
                self.advance();
                self.expect(&TokenKind::LParen, "`(`")?;
                let mut params = Vec::new();
                while !matches!(self.peek_kind(), TokenKind::RParen | TokenKind::Eof) {
                    params.push(self.parse_type()?);
                    if matches!(self.peek_kind(), TokenKind::Comma) {
                        self.advance();
                    } else {
                        break;
                    }
                }
                self.expect(&TokenKind::RParen, "`)`")?;
                let ret = if matches!(self.peek_kind(), TokenKind::Arrow) {
                    self.advance();
                    Box::new(self.parse_type()?)
                } else {
                    Box::new(Type::Unit)
                };
                Ok(Type::Fn { params, ret })
            }
            TokenKind::Ident(name) => {
                self.advance();
                if matches!(self.peek_kind(), TokenKind::Dot) {
                    self.advance();
                    let (second, _) = self.expect_ident("nom de type")?;
                    return Ok(Type::Named(format!("{}.{}", name, second)));
                }
                Ok(match name.as_str() {
                    "i64" | "int" => Type::I64,
                    "f32" => Type::F32,
                    "f64" | "float" => Type::F64,
                    "bool" => Type::Bool,
                    "str" => Type::Str,
                    "unit" => Type::Unit,
                    _ => Type::Named(name),
                })
            }
            other => Err(ParseError {
                message: format!("Type attendu, trouvé {:?}", other),
                span: self.peek().span,
            }),
        }
    }

    fn parse_fn(&mut self) -> Result<FnDef, ParseError> {
        let kw = self.expect(&TokenKind::Fn, "`fn`")?;
        let (name, _) = self.expect_ident("nom de fonction")?;
        let mut type_params = Vec::new();
        if matches!(self.peek_kind(), TokenKind::LBracket) {
            self.advance();
            while !matches!(self.peek_kind(), TokenKind::RBracket | TokenKind::Eof) {
                let (tp, _) = self.expect_ident("paramètre de type")?;
                type_params.push(tp);
                if matches!(self.peek_kind(), TokenKind::Comma) {
                    self.advance();
                } else {
                    break;
                }
            }
            self.expect(&TokenKind::RBracket, "`]`")?;
        }
        self.expect(&TokenKind::LParen, "`(`")?;

        let mut params = Vec::new();
        while !matches!(self.peek_kind(), TokenKind::RParen | TokenKind::Eof) {
            let is_mut = if matches!(self.peek_kind(), TokenKind::Mut) {
                self.advance();
                true
            } else {
                false
            };
            let (pname, pspan) = self.expect_ident("nom de paramètre")?;
            self.expect(&TokenKind::Colon, "`:`")?;
            let ty = self.parse_type()?;
            params.push(Param {
                is_mut,
                name: pname,
                ty,
                span: pspan,
            });
            if matches!(self.peek_kind(), TokenKind::Comma) {
                self.advance();
            } else {
                break;
            }
        }
        self.expect(&TokenKind::RParen, "`)`")?;

        let ret_ty = if matches!(self.peek_kind(), TokenKind::Arrow) {
            self.advance();
            self.parse_type()?
        } else {
            Type::Unit
        };

        let mut effects = Vec::new();
        while matches!(self.peek_kind(), TokenKind::Bang) {
            self.advance();
            let (eff_name, eff_span) = self.expect_ident("nom d'effet (`io`, `alloc`, `mut`, `ffi`)")?;
            let eff = match eff_name.as_str() {
                "io" => Effect::Io,
                "alloc" => Effect::Alloc,
                "mut" => Effect::Mut,
                "ffi" => Effect::Ffi,
                other => {
                    return Err(ParseError {
                        message: format!(
                            "Effet inconnu: `!{}` (attendu `!io`, `!alloc`, `!mut` ou `!ffi`)",
                            other
                        ),
                        span: eff_span,
                    });
                }
            };
            if !effects.contains(&eff) {
                effects.push(eff);
            }
        }

        self.skip_newlines();
        self.expect(&TokenKind::Indent, "corps de fonction indenté")?;

        let mut requires = Vec::new();
        let mut body = Vec::new();

        self.skip_newlines();
        while !matches!(self.peek_kind(), TokenKind::Dedent | TokenKind::Eof) {
            if matches!(self.peek_kind(), TokenKind::Requires) {
                self.advance();
                let cond = self.parse_expr()?;
                requires.push(cond);
                self.skip_newlines();
            } else {
                body.push(self.parse_stmt()?);
                self.skip_newlines();
            }
        }
        if matches!(self.peek_kind(), TokenKind::Dedent) {
            self.advance();
        }

        Ok(FnDef {
            name,
            is_pub: false,
            type_params,
            params,
            ret_ty,
            effects,
            requires,
            body,
            span: kw.span,
        })
    }

    fn parse_pattern(&mut self) -> Result<(Pattern, Span), ParseError> {
        let (first, sp) = self.expect_ident("motif")?;
        if first == "_" {
            return Ok((Pattern::Wildcard, sp));
        }
        let (enum_name, variant) = if matches!(self.peek_kind(), TokenKind::Dot) {
            self.advance();
            let (v, _) = self.expect_ident("nom de variante")?;
            (Some(first), v)
        } else {
            (None, first)
        };
        let mut bindings = Vec::new();
        if matches!(self.peek_kind(), TokenKind::LParen) {
            self.advance();
            while !matches!(self.peek_kind(), TokenKind::RParen | TokenKind::Eof) {
                let (b, _) = self.expect_ident("liaison de motif")?;
                bindings.push(b);
                if matches!(self.peek_kind(), TokenKind::Comma) {
                    self.advance();
                } else {
                    break;
                }
            }
            self.expect(&TokenKind::RParen, "`)`")?;
        }
        Ok((Pattern::Variant { enum_name, variant, bindings }, sp))
    }

    fn parse_block(&mut self) -> Result<Vec<Stmt>, ParseError> {
        self.skip_newlines();
        self.expect(&TokenKind::Indent, "bloc indenté")?;
        let mut body = Vec::new();
        self.skip_newlines();
        while !matches!(self.peek_kind(), TokenKind::Dedent | TokenKind::Eof) {
            body.push(self.parse_stmt()?);
            self.skip_newlines();
        }
        if matches!(self.peek_kind(), TokenKind::Dedent) {
            self.advance();
        }
        Ok(body)
    }

    fn parse_stmt(&mut self) -> Result<Stmt, ParseError> {
        match self.peek_kind().clone() {
            TokenKind::Let => {
                let kw = self.advance();
                let is_mut = if matches!(self.peek_kind(), TokenKind::Mut) {
                    self.advance();
                    true
                } else {
                    false
                };
                if matches!(self.peek_kind(), TokenKind::LParen) {
                    // Destructuration de tuple : `let (a, b) = valeur`, `let (a, mut b) = valeur`.
                    self.advance();
                    let mut names: Vec<(String, bool)> = Vec::new();
                    while !matches!(self.peek_kind(), TokenKind::RParen | TokenKind::Eof) {
                        let p_mut = if matches!(self.peek_kind(), TokenKind::Mut) {
                            self.advance();
                            true
                        } else {
                            false
                        };
                        let (pname, _) = self.expect_ident("nom de variable")?;
                        names.push((pname, p_mut));
                        if matches!(self.peek_kind(), TokenKind::Comma) {
                            self.advance();
                        } else {
                            break;
                        }
                    }
                    self.expect(&TokenKind::RParen, "`)`")?;
                    if names.is_empty() {
                        return Err(ParseError {
                            message: "Destructuration vide : `let ()` n'est pas autorise".to_string(),
                            span: kw.span,
                        });
                    }
                    self.expect(&TokenKind::Eq, "`=`")?;
                    let value = self.parse_expr()?;
                    self.skip_newlines();
                    return Ok(Stmt::Destructure {
                        names,
                        value,
                        span: kw.span,
                    });
                }
                let (name, _) = self.expect_ident("nom de variable")?;
                let ty = if matches!(self.peek_kind(), TokenKind::Colon) {
                    self.advance();
                    Some(self.parse_type()?)
                } else {
                    None
                };
                self.expect(&TokenKind::Eq, "`=`")?;
                let value = self.parse_expr()?;
                self.skip_newlines();
                Ok(Stmt::Let {
                    is_const: false,
                    is_mut,
                    name,
                    ty,
                    value,
                    span: kw.span,
                })
            }
            TokenKind::Const => {
                let kw = self.advance();
                let (name, _) = self.expect_ident("nom de constante")?;
                let ty = if matches!(self.peek_kind(), TokenKind::Colon) {
                    self.advance();
                    Some(self.parse_type()?)
                } else {
                    None
                };
                self.expect(&TokenKind::Eq, "`=`")?;
                let value = self.parse_expr()?;
                self.skip_newlines();
                Ok(Stmt::Let {
                    is_const: true,
                    is_mut: false,
                    name,
                    ty,
                    value,
                    span: kw.span,
                })
            }
            TokenKind::If | TokenKind::Elif => {
                let kw = self.advance();
                let cond = self.parse_expr()?;
                let then_body = self.parse_block()?;
                self.skip_newlines();
                let else_body = if matches!(self.peek_kind(), TokenKind::Else) {
                    self.advance();
                    if matches!(self.peek_kind(), TokenKind::If | TokenKind::Elif) {
                        vec![self.parse_stmt()?]
                    } else {
                        self.parse_block()?
                    }
                } else if matches!(self.peek_kind(), TokenKind::Elif) {
                    vec![self.parse_stmt()?]
                } else {
                    Vec::new()
                };
                Ok(Stmt::If {
                    cond,
                    then_body,
                    else_body,
                    span: kw.span,
                })
            }
            TokenKind::While => {
                let kw = self.advance();
                let cond = self.parse_expr()?;
                let body = self.parse_block()?;
                Ok(Stmt::While {
                    cond,
                    body,
                    span: kw.span,
                })
            }
            TokenKind::For => {
                let kw = self.advance();
                let (var, _) = self.expect_ident("variable de boucle")?;
                self.expect(&TokenKind::In, "`in`")?;
                let first = self.parse_expr()?;
                if matches!(self.peek_kind(), TokenKind::DotDot) {
                    self.advance();
                    let end = self.parse_expr()?;
                    let body = self.parse_block()?;
                    Ok(Stmt::ForRange {
                        var,
                        start: first,
                        end,
                        body,
                        span: kw.span,
                    })
                } else {
                    let body = self.parse_block()?;
                    Ok(Stmt::ForIn {
                        var,
                        iter: first,
                        body,
                        span: kw.span,
                    })
                }
            }
            TokenKind::Match => {
                let kw = self.advance();
                let scrutinee = self.parse_expr()?;
                self.skip_newlines();
                self.expect(&TokenKind::Indent, "bloc indenté pour `match`")?;
                let mut arms = Vec::new();
                self.skip_newlines();
                while !matches!(self.peek_kind(), TokenKind::Dedent | TokenKind::Eof) {
                    let (pattern, pspan) = self.parse_pattern()?;
                    self.skip_newlines();
                    self.expect(&TokenKind::Indent, "corps d'arm `match` indenté")?;
                    let mut body = Vec::new();
                    self.skip_newlines();
                    while !matches!(self.peek_kind(), TokenKind::Dedent | TokenKind::Eof) {
                        body.push(self.parse_stmt()?);
                        self.skip_newlines();
                    }
                    if matches!(self.peek_kind(), TokenKind::Dedent) {
                        self.advance();
                    }
                    arms.push(MatchArm { pattern, body, span: pspan });
                    self.skip_newlines();
                }
                if matches!(self.peek_kind(), TokenKind::Dedent) {
                    self.advance();
                }
                Ok(Stmt::Match { scrutinee, arms, span: kw.span })
            }
            TokenKind::Defer => {
                let kw = self.advance();
                let body = if matches!(self.peek_kind(), TokenKind::Newline) {
                    self.parse_block()?
                } else {
                    vec![self.parse_stmt()?]
                };
                Ok(Stmt::Defer {
                    body,
                    span: kw.span,
                })
            }
            TokenKind::Region => {
                let kw = self.advance();
                let (name, _) = self.expect_ident("nom de région")?;
                let body = self.parse_block()?;
                Ok(Stmt::Region {
                    name,
                    body,
                    span: kw.span,
                })
            }
            TokenKind::Return => {
                let kw = self.advance();
                let value = if matches!(
                    self.peek_kind(),
                    TokenKind::Newline | TokenKind::Dedent | TokenKind::Eof
                ) {
                    None
                } else {
                    Some(self.parse_expr()?)
                };
                self.skip_newlines();
                Ok(Stmt::Return {
                    value,
                    span: kw.span,
                })
            }
            TokenKind::Break => {
                let kw = self.advance();
                self.skip_newlines();
                Ok(Stmt::Break(kw.span))
            }
            TokenKind::Continue => {
                let kw = self.advance();
                self.skip_newlines();
                Ok(Stmt::Continue(kw.span))
            }
            TokenKind::Ident(_) => {
                // Check assignment forms: `x = ...`, `x.f += ...`, `a[i] = ...`
                if let Some(op) = self.peek_assign_op(1) {
                    let (name, span) = self.expect_ident("variable")?;
                    self.advance();
                    let _ = op;
                    let value = self.parse_expr()?;
                    self.skip_newlines();
                    return Ok(Stmt::Assign {
                        target: AssignTarget::Var(name),
                        op,
                        value,
                        span,
                    });
                }
                let mut chain_len = 0usize;
                loop {
                    if matches!(self.peek_at(1 + chain_len * 2), TokenKind::Dot)
                        && matches!(
                            self.peek_at(2 + chain_len * 2),
                            TokenKind::Ident(_) | TokenKind::Int(_)
                        )
                    {
                        chain_len += 1;
                    } else {
                        break;
                    }
                }
                if chain_len > 0 && self.peek_assign_op(1 + chain_len * 2).is_some() {
                    let (obj, span) = self.expect_ident("objet")?;
                    let mut path = Vec::new();
                    for _ in 0..chain_len {
                        self.advance(); // '.'
                        let field = match self.peek_kind().clone() {
                            TokenKind::Int(n) => {
                                self.advance();
                                n.to_string()
                            }
                            _ => self.expect_ident("champ")?.0,
                        };
                        path.push(field);
                    }
                    let op = self.consume_assign_op()?;
                    let value = self.parse_expr()?;
                    self.skip_newlines();
                    return Ok(Stmt::Assign {
                        target: AssignTarget::Field(obj, path),
                        op,
                        value,
                        span,
                    });
                }
                if matches!(self.peek_at(1), TokenKind::LBracket) {
                    // Save position to try `ident[expr] op value`
                    let saved = self.pos;
                    let (name, span) = self.expect_ident("tableau")?;
                    self.advance(); // '['
                    if let Ok(idx) = self.parse_expr() {
                        if matches!(self.peek_kind(), TokenKind::RBracket) {
                            self.advance();
                            if let Some(op) = self.peek_assign_op(0) {
                                self.advance();
                                let value = self.parse_expr()?;
                                self.skip_newlines();
                                return Ok(Stmt::Assign {
                                    target: AssignTarget::Index(name, idx),
                                    op,
                                    value,
                                    span,
                                });
                            }
                        }
                    }
                    self.pos = saved;
                }

                let expr = self.parse_expr()?;
                let span = expr.span();
                self.skip_newlines();
                Ok(Stmt::Expr { expr, span })
            }
            _ => {
                let expr = self.parse_expr()?;
                let span = expr.span();
                self.skip_newlines();
                Ok(Stmt::Expr { expr, span })
            }
        }
    }

    fn peek_assign_op(&self, offset: usize) -> Option<AssignOp> {
        match self.peek_at(offset) {
            TokenKind::Eq => Some(AssignOp::Assign),
            TokenKind::PlusEq => Some(AssignOp::AddAssign),
            TokenKind::MinusEq => Some(AssignOp::SubAssign),
            TokenKind::StarEq => Some(AssignOp::MulAssign),
            TokenKind::SlashEq => Some(AssignOp::DivAssign),
            _ => None,
        }
    }

    fn consume_assign_op(&mut self) -> Result<AssignOp, ParseError> {
        match self.peek_assign_op(0) {
            Some(op) => {
                self.advance();
                Ok(op)
            }
            None => Err(ParseError {
                message: format!("Opérateur d'affectation attendu, trouvé {:?}", self.peek_kind()),
                span: self.peek().span,
            }),
        }
    }

    /// Chaine litterale ou interpolee : `"a {expr} b"`. Dans une chaine contenant `{` ou `}`,
    /// `{{` et `}}` produisent une accolade litterale. Chaque `{expr}` est tokenise et analyse
    /// comme une expression ordinaire ; les colonnes sont recalees sur la position dans la ligne.
    fn parse_interp_string(&mut self, s: String, span: Span) -> Result<Expr, ParseError> {
        if !s.contains('{') && !s.contains('}') {
            return Ok(Expr::Str(s, span));
        }
        let chars: Vec<char> = s.chars().collect();
        let mut parts: Vec<InterpPart> = Vec::new();
        let mut lit = String::new();
        let mut i = 0usize;
        while i < chars.len() {
            let c = chars[i];
            if c == '{' {
                if i + 1 < chars.len() && chars[i + 1] == '{' {
                    lit.push('{');
                    i += 2;
                    continue;
                }
                let mut depth = 1usize;
                let mut j = i + 1;
                while j < chars.len() {
                    if chars[j] == '{' {
                        depth += 1;
                    } else if chars[j] == '}' {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    j += 1;
                }
                if depth != 0 {
                    return Err(ParseError {
                        message: "Accolade `{` non fermee dans une chaine interpolee".to_string(),
                        span,
                    });
                }
                let inner: String = chars[i + 1..j].iter().collect();
                if inner.trim().is_empty() {
                    return Err(ParseError {
                        message: "Interpolation vide `{}` : ecrivez `{{}}` pour des accolades litterales".to_string(),
                        span,
                    });
                }
                if !lit.is_empty() {
                    parts.push(InterpPart::Lit(std::mem::take(&mut lit)));
                }
                let mut toks = crate::lexer::tokenize(&inner).map_err(|e| ParseError {
                    message: format!("Interpolation invalide `{{{}}}` : {}", inner, e.message),
                    span,
                })?;
                let shift = span.col + i + 1;
                for t in toks.iter_mut() {
                    if t.span.line == 1 {
                        t.span.col += shift;
                        t.span.end_col += shift;
                    } else {
                        t.span.line += span.line - 1;
                    }
                }
                let mut sub = Parser::new(toks);
                sub.skip_newlines();
                let e = sub.parse_expr().map_err(|e| ParseError {
                    message: format!("Interpolation invalide `{{{}}}` : {}", inner, e.message),
                    span,
                })?;
                sub.skip_newlines();
                if !matches!(sub.peek_kind(), TokenKind::Eof) {
                    return Err(ParseError {
                        message: format!(
                            "Interpolation invalide `{{{}}}` : expression mal terminee",
                            inner
                        ),
                        span,
                    });
                }
                parts.push(InterpPart::Expr(e));
                i = j + 1;
            } else if c == '}' {
                if i + 1 < chars.len() && chars[i + 1] == '}' {
                    lit.push('}');
                    i += 2;
                    continue;
                }
                return Err(ParseError {
                    message: "Accolade `}` sans `{` dans une chaine interpolee (ecrivez `}}`)".to_string(),
                    span,
                });
            } else {
                lit.push(c);
                i += 1;
            }
        }
        if !lit.is_empty() {
            parts.push(InterpPart::Lit(lit));
        }
        Ok(Expr::Interp { parts, span })
    }

    fn parse_expr(&mut self) -> Result<Expr, ParseError> {
        if self.expr_depth >= MAX_EXPR_DEPTH {
            return Err(ParseError {
                message: format!(
                    "Expression trop profondément imbriquée (limite {} niveaux)",
                    MAX_EXPR_DEPTH
                ),
                span: self.peek().span,
            });
        }
        self.expr_depth += 1;
        let res = self.parse_or();
        self.expr_depth -= 1;
        res
    }

    fn parse_or(&mut self) -> Result<Expr, ParseError> {
        let mut lhs = self.parse_and()?;
        while matches!(self.peek_kind(), TokenKind::Or) {
            let op_tok = self.advance();
            let rhs = self.parse_and()?;
            lhs = Expr::Binary {
                op: BinOp::Or,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
                span: op_tok.span,
            };
        }
        Ok(lhs)
    }

    fn parse_and(&mut self) -> Result<Expr, ParseError> {
        let mut lhs = self.parse_cmp()?;
        while matches!(self.peek_kind(), TokenKind::And) {
            let op_tok = self.advance();
            let rhs = self.parse_cmp()?;
            lhs = Expr::Binary {
                op: BinOp::And,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
                span: op_tok.span,
            };
        }
        Ok(lhs)
    }

    fn parse_cmp(&mut self) -> Result<Expr, ParseError> {
        let mut lhs = self.parse_bitor()?;
        loop {
            let op = match self.peek_kind() {
                TokenKind::EqEq => BinOp::Eq,
                TokenKind::Ne => BinOp::Ne,
                TokenKind::Lt => BinOp::Lt,
                TokenKind::Le => BinOp::Le,
                TokenKind::Gt => BinOp::Gt,
                TokenKind::Ge => BinOp::Ge,
                _ => break,
            };
            let op_tok = self.advance();
            let rhs = self.parse_bitor()?;
            lhs = Expr::Binary {
                op,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
                span: op_tok.span,
            };
        }
        Ok(lhs)
    }

    fn parse_bitor(&mut self) -> Result<Expr, ParseError> {
        let mut lhs = self.parse_bitxor()?;
        while matches!(self.peek_kind(), TokenKind::Pipe) {
            let op_tok = self.advance();
            let rhs = self.parse_bitxor()?;
            lhs = Expr::Binary {
                op: BinOp::BitOr,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
                span: op_tok.span,
            };
        }
        Ok(lhs)
    }

    fn parse_bitxor(&mut self) -> Result<Expr, ParseError> {
        let mut lhs = self.parse_bitand()?;
        while matches!(self.peek_kind(), TokenKind::Caret) {
            let op_tok = self.advance();
            let rhs = self.parse_bitand()?;
            lhs = Expr::Binary {
                op: BinOp::BitXor,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
                span: op_tok.span,
            };
        }
        Ok(lhs)
    }

    fn parse_bitand(&mut self) -> Result<Expr, ParseError> {
        let mut lhs = self.parse_shift()?;
        while matches!(self.peek_kind(), TokenKind::Amp) {
            let op_tok = self.advance();
            let rhs = self.parse_shift()?;
            lhs = Expr::Binary {
                op: BinOp::BitAnd,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
                span: op_tok.span,
            };
        }
        Ok(lhs)
    }

    fn parse_shift(&mut self) -> Result<Expr, ParseError> {
        let mut lhs = self.parse_add()?;
        loop {
            let op = match self.peek_kind() {
                TokenKind::Shl => BinOp::Shl,
                TokenKind::Shr => BinOp::Shr,
                _ => break,
            };
            let op_tok = self.advance();
            let rhs = self.parse_add()?;
            lhs = Expr::Binary {
                op,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
                span: op_tok.span,
            };
        }
        Ok(lhs)
    }

    fn parse_add(&mut self) -> Result<Expr, ParseError> {
        let mut lhs = self.parse_mul()?;
        loop {
            let op = match self.peek_kind() {
                TokenKind::Plus => BinOp::Add,
                TokenKind::Minus => BinOp::Sub,
                _ => break,
            };
            let op_tok = self.advance();
            let rhs = self.parse_mul()?;
            lhs = Expr::Binary {
                op,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
                span: op_tok.span,
            };
        }
        Ok(lhs)
    }

    fn parse_mul(&mut self) -> Result<Expr, ParseError> {
        let mut lhs = self.parse_cast()?;
        loop {
            let op = match self.peek_kind() {
                TokenKind::Star => BinOp::Mul,
                TokenKind::Slash => BinOp::Div,
                TokenKind::Percent => BinOp::Mod,
                _ => break,
            };
            let op_tok = self.advance();
            let rhs = self.parse_cast()?;
            lhs = Expr::Binary {
                op,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
                span: op_tok.span,
            };
        }
        Ok(lhs)
    }

    fn parse_cast(&mut self) -> Result<Expr, ParseError> {
        let mut expr = self.parse_unary()?;
        while matches!(self.peek_kind(), TokenKind::As) {
            let tok = self.advance();
            let ty = self.parse_type()?;
            expr = Expr::Cast {
                expr: Box::new(expr),
                ty,
                span: tok.span,
            };
        }
        Ok(expr)
    }

    fn parse_unary(&mut self) -> Result<Expr, ParseError> {
        match self.peek_kind() {
            TokenKind::Minus | TokenKind::Not => {
                if self.expr_depth >= MAX_EXPR_DEPTH {
                    return Err(ParseError {
                        message: format!(
                            "Expression trop profondément imbriquée (limite {} niveaux)",
                            MAX_EXPR_DEPTH
                        ),
                        span: self.peek().span,
                    });
                }
                let tok = self.advance();
                let is_not = matches!(tok.kind, TokenKind::Not);
                self.expr_depth += 1;
                let rhs = self.parse_unary();
                self.expr_depth -= 1;
                Ok(Expr::Unary {
                    op: if is_not { UnOp::Not } else { UnOp::Neg },
                    rhs: Box::new(rhs?),
                    span: tok.span,
                })
            }
            _ => self.parse_postfix(),
        }
    }

    fn parse_postfix(&mut self) -> Result<Expr, ParseError> {
        let mut expr = self.parse_primary()?;
        loop {
            match self.peek_kind() {
                TokenKind::Dot => {
                    self.advance();
                    let (field, span, from_ident) = match self.peek_kind().clone() {
                        TokenKind::Int(n) => {
                            let tok = self.advance();
                            (n.to_string(), tok.span, false)
                        }
                        _ => {
                            let (f, sp) = self.expect_ident("nom de champ")?;
                            (f, sp, true)
                        }
                    };
                    let enum_name = if from_ident {
                        match &expr {
                            Expr::Var(n, _)
                                if n.chars().next().map(|c| c.is_ascii_uppercase()).unwrap_or(false) =>
                            {
                                Some(n.clone())
                            }
                            _ => None,
                        }
                    } else {
                        None
                    };
                    if let Some(enum_name) = enum_name {
                        let mut args = Vec::new();
                        if matches!(self.peek_kind(), TokenKind::LParen) {
                            self.advance();
                            while !matches!(self.peek_kind(), TokenKind::RParen | TokenKind::Eof) {
                                args.push(self.parse_expr()?);
                                if matches!(self.peek_kind(), TokenKind::Comma) {
                                    self.advance();
                                } else {
                                    break;
                                }
                            }
                            self.expect(&TokenKind::RParen, "`)`")?;
                        }
                        expr = Expr::EnumCtor { enum_name, variant: field, args, span };
                    } else {
                        expr = Expr::Field {
                            obj: Box::new(expr),
                            field: field.clone(),
                            span,
                        };
                        let mut replaced: Option<Expr> = None;
                        if let Expr::Field { obj, field, .. } = &expr {
                            if let Some(base) = module_path_of(obj.as_ref()) {
                                if matches!(self.peek_kind(), TokenKind::LParen) {
                                    // appel qualifié `module.fonction(args)`
                                    self.advance();
                                    let mut args = Vec::new();
                                    while !matches!(
                                        self.peek_kind(),
                                        TokenKind::RParen | TokenKind::Eof
                                    ) {
                                        args.push(self.parse_expr()?);
                                        if matches!(self.peek_kind(), TokenKind::Comma) {
                                            self.advance();
                                        } else {
                                            break;
                                        }
                                    }
                                    self.expect(&TokenKind::RParen, "`)`")?;
                                    replaced = Some(Expr::Call {
                                        name: format!("{}.{}", base, field),
                                        args,
                                        span,
                                    });
                                } else if matches!(self.peek_kind(), TokenKind::LBrace) {
                                    // littéral de structure qualifié `module.Type { ... }`
                                    self.advance();
                                    let mut fields = Vec::new();
                                    while !matches!(
                                        self.peek_kind(),
                                        TokenKind::RBrace | TokenKind::Eof
                                    ) {
                                        let (fname, fspan) = self.expect_ident("nom de champ")?;
                                        self.expect(&TokenKind::Colon, "`:`")?;
                                        let fval = self.parse_expr()?;
                                        fields.push((fname, fval, fspan));
                                        if matches!(self.peek_kind(), TokenKind::Comma) {
                                            self.advance();
                                        } else {
                                            break;
                                        }
                                    }
                                    self.expect(&TokenKind::RBrace, "`}`")?;
                                    replaced = Some(Expr::StructLit {
                                        struct_name: format!("{}.{}", base, field),
                                        fields,
                                        span,
                                    });
                                }
                            }
                        }
                        if let Some(r) = replaced {
                            expr = r;
                        }
                    }
                }
                TokenKind::LBracket => {
                    let tok = self.advance();
                    let first = self.parse_expr()?;
                    if matches!(self.peek_kind(), TokenKind::DotDot) {
                        self.advance();
                        let end = self.parse_expr()?;
                        self.expect(&TokenKind::RBracket, "`]`")?;
                        expr = Expr::Slice {
                            obj: Box::new(expr),
                            start: Box::new(first),
                            end: Box::new(end),
                            span: tok.span,
                        };
                    } else {
                        self.expect(&TokenKind::RBracket, "`]`")?;
                        expr = Expr::Index {
                            obj: Box::new(expr),
                            index: Box::new(first),
                            span: tok.span,
                        };
                    }
                }
                _ => break,
            }
        }
        Ok(expr)
    }

    fn parse_primary(&mut self) -> Result<Expr, ParseError> {
        match self.peek_kind().clone() {
            TokenKind::Int(v) => {
                let tok = self.advance();
                Ok(Expr::Int(v, tok.span))
            }
            TokenKind::Float(v) => {
                let tok = self.advance();
                Ok(Expr::Float(v, tok.span))
            }
            TokenKind::True => {
                let tok = self.advance();
                Ok(Expr::Bool(true, tok.span))
            }
            TokenKind::False => {
                let tok = self.advance();
                Ok(Expr::Bool(false, tok.span))
            }
            TokenKind::Str(s) => {
                let tok = self.advance();
                self.parse_interp_string(s, tok.span)
            }
            TokenKind::Pipe => {
                let tok = self.advance();
                let mut params = Vec::new();
                while !matches!(self.peek_kind(), TokenKind::Pipe | TokenKind::Eof) {
                    let (p, _) = self.expect_ident("nom de paramètre de closure")?;
                    params.push(p);
                    if matches!(self.peek_kind(), TokenKind::Comma) {
                        self.advance();
                    } else {
                        break;
                    }
                }
                self.expect(&TokenKind::Pipe, "`|`")?;
                let body = self.parse_expr()?;
                Ok(Expr::Lambda {
                    params,
                    body: Box::new(body),
                    span: tok.span,
                })
            }
            TokenKind::LParen => {
                let tok = self.advance();
                let first = self.parse_expr()?;
                if matches!(self.peek_kind(), TokenKind::Comma) {
                    let mut elems = vec![first];
                    while matches!(self.peek_kind(), TokenKind::Comma) {
                        self.advance();
                        if matches!(self.peek_kind(), TokenKind::RParen) {
                            break;
                        }
                        elems.push(self.parse_expr()?);
                    }
                    self.expect(&TokenKind::RParen, "`)`")?;
                    Ok(Expr::Tuple { elems, span: tok.span })
                } else {
                    self.expect(&TokenKind::RParen, "`)`")?;
                    Ok(first)
                }
            }
            TokenKind::Table => {
                let kw = self.advance();
                self.expect(&TokenKind::LBracket, "`[`")?;
                let (struct_name, _) = self.expect_ident("nom de type")?;
                self.expect(&TokenKind::RBracket, "`]`")?;
                self.expect(&TokenKind::LParen, "`(`")?;
                let count = self.parse_expr()?;
                self.expect(&TokenKind::RParen, "`)`")?;
                Ok(Expr::TableNew {
                    struct_name,
                    count: Box::new(count),
                    span: kw.span,
                })
            }
            TokenKind::Vec => {
                let kw = self.advance();
                self.expect(&TokenKind::LBracket, "`[`")?;
                let elem_ty = self.parse_type()?;
                self.expect(&TokenKind::RBracket, "`]`")?;
                self.expect(&TokenKind::LParen, "`(`")?;
                let count = self.parse_expr()?;
                self.expect(&TokenKind::Comma, "`,`")?;
                let init = self.parse_expr()?;
                self.expect(&TokenKind::RParen, "`)`")?;
                Ok(Expr::VecNew {
                    elem_ty,
                    count: Box::new(count),
                    init: Box::new(init),
                    span: kw.span,
                })
            }
            TokenKind::Ident(name) => {
                let tok = self.advance();
                if matches!(self.peek_kind(), TokenKind::LBrace) {
                    self.advance();
                    let mut fields = Vec::new();
                    while !matches!(self.peek_kind(), TokenKind::RBrace | TokenKind::Eof) {
                        let (fname, fspan) = self.expect_ident("nom de champ")?;
                        self.expect(&TokenKind::Colon, "`:`")?;
                        let fval = self.parse_expr()?;
                        fields.push((fname, fval, fspan));
                        if matches!(self.peek_kind(), TokenKind::Comma) {
                            self.advance();
                        } else {
                            break;
                        }
                    }
                    self.expect(&TokenKind::RBrace, "`}`")?;
                    return Ok(Expr::StructLit {
                        struct_name: name,
                        fields,
                        span: tok.span,
                    });
                }
                if matches!(self.peek_kind(), TokenKind::LParen) {
                    self.advance();
                    let mut args = Vec::new();
                    while !matches!(self.peek_kind(), TokenKind::RParen | TokenKind::Eof) {
                        args.push(self.parse_expr()?);
                        if matches!(self.peek_kind(), TokenKind::Comma) {
                            self.advance();
                        } else {
                            break;
                        }
                    }
                    self.expect(&TokenKind::RParen, "`)`")?;
                    Ok(Expr::Call {
                        name,
                        args,
                        span: tok.span,
                    })
                } else {
                    Ok(Expr::Var(name, tok.span))
                }
            }
            other => Err(ParseError {
                message: format!("Expression attendue, trouvé {:?}", other),
                span: self.peek().span,
            }),
        }
    }
}

/// Chemin qualifi? d'un acc?s `a.b.c` enracin? sur une variable (module `a.b`, ?l?ment `c`).
fn module_path_of(e: &Expr) -> Option<String> {
    match e {
        Expr::Var(n, _) => Some(n.clone()),
        Expr::Field { obj, field, .. } => module_path_of(obj).map(|p| format!("{}.{}", p, field)),
        _ => None,
    }
}
