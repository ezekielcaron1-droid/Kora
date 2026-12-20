use crate::ast::Span;

#[derive(Debug, Clone, PartialEq)]
pub enum TokenKind {
    // Keywords
    Fn,
    Let,
    Mut,
    Type,
    Table,
    Vec,
    Slice,
    Region,
    Defer,
    Const,
    Extern,
    If,
    Elif,
    Else,
    While,
    For,
    In,
    Return,
    Break,
    Continue,
    Requires,
    Import,
    Enum,
    Match,
    Mod,
    Pub,
    As,
    True,
    False,
    And,
    Or,
    Not,

    // Literals & Identifiers
    Ident(String),
    Int(i64),
    Float(f64),
    Str(String),

    // Punctuation / Operators
    LParen,
    RParen,
    LBracket,
    RBracket,
    LBrace,
    RBrace,
    Comma,
    Colon,
    Dot,
    DotDot,
    Arrow,
    Bang,
    Eq,
    EqEq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    PlusEq,
    MinusEq,
    StarEq,
    SlashEq,
    Amp,
    Pipe,
    Caret,
    Shl,
    Shr,

    // Layout
    Newline,
    Indent,
    Dedent,
    Eof,
}

#[derive(Debug, Clone)]
pub struct Token {
    pub kind: TokenKind,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct LexError {
    pub message: String,
    pub span: Span,
}

/// Vrai si le `Minus` en dernière position des jetons est un signe unaire (début
/// d'expression) et non une soustraction binaire : le jeton précédent ne termine pas
/// une expression (littéral, identifiant, `)` ou `]`).
fn is_unary_minus_context(tokens: &[Token]) -> bool {
    let Some(minus_idx) = tokens.iter().rposition(|t| t.kind == TokenKind::Minus) else {
        return false;
    };
    if minus_idx == 0 {
        return true;
    }
    !matches!(
        tokens[minus_idx - 1].kind,
        TokenKind::Int(_)
            | TokenKind::Float(_)
            | TokenKind::Str(_)
            | TokenKind::Ident(_)
            | TokenKind::RParen
            | TokenKind::RBracket
            | TokenKind::True
            | TokenKind::False
    )
}

pub fn tokenize(src: &str) -> Result<Vec<Token>, LexError> {
    let mut tokens = Vec::new();
    let mut indent_stack: Vec<usize> = vec![0];
    let mut paren_depth: usize = 0;

    for (line_idx, raw_line) in src.lines().enumerate() {
        let line_num = line_idx + 1;
        let line = raw_line.trim_end_matches('\r');

        // Count leading spaces (tabs count as 4 spaces)
        let mut indent = 0usize;
        let mut chars = line.char_indices().peekable();
        while let Some(&(_, ch)) = chars.peek() {
            if ch == ' ' {
                indent += 1;
                chars.next();
            } else if ch == '\t' {
                indent += 4;
                chars.next();
            } else {
                break;
            }
        }

        // Skip empty / comment-only lines
        match chars.peek() {
            None => continue,
            Some(&(_, '#')) => continue,
            Some(_) => {}
        }

        // Emit INDENT / DEDENT only outside parentheses/brackets
        if paren_depth == 0 {
            let current = *indent_stack.last().unwrap();
            if indent > current {
                indent_stack.push(indent);
                tokens.push(Token {
                    kind: TokenKind::Indent,
                    span: Span::new(line_num, 1, indent + 1),
                });
            } else if indent < current {
                while indent < *indent_stack.last().unwrap() {
                    indent_stack.pop();
                    tokens.push(Token {
                        kind: TokenKind::Dedent,
                        span: Span::new(line_num, 1, indent + 1),
                    });
                }
                if indent != *indent_stack.last().unwrap() {
                    return Err(LexError {
                        message: format!("Indentation invalide (colonne {})", indent + 1),
                        span: Span::new(line_num, 1, indent + 1),
                    });
                }
            }
        }

        while let Some(&(byte_idx, ch)) = chars.peek() {
            let col = byte_idx + 1;
            match ch {
                ' ' | '\t' => {
                    chars.next();
                }
                '#' => break, // rest of line is comment
                '(' => {
                    chars.next();
                    paren_depth += 1;
                    tokens.push(Token {
                        kind: TokenKind::LParen,
                        span: Span::new(line_num, col, col + 1),
                    });
                }
                ')' => {
                    chars.next();
                    paren_depth = paren_depth.saturating_sub(1);
                    tokens.push(Token {
                        kind: TokenKind::RParen,
                        span: Span::new(line_num, col, col + 1),
                    });
                }
                '[' => {
                    chars.next();
                    paren_depth += 1;
                    tokens.push(Token {
                        kind: TokenKind::LBracket,
                        span: Span::new(line_num, col, col + 1),
                    });
                }
                ']' => {
                    chars.next();
                    paren_depth = paren_depth.saturating_sub(1);
                    tokens.push(Token {
                        kind: TokenKind::RBracket,
                        span: Span::new(line_num, col, col + 1),
                    });
                }
                '{' => {
                    chars.next();
                    paren_depth += 1;
                    tokens.push(Token {
                        kind: TokenKind::LBrace,
                        span: Span::new(line_num, col, col + 1),
                    });
                }
                '}' => {
                    chars.next();
                    paren_depth = paren_depth.saturating_sub(1);
                    tokens.push(Token {
                        kind: TokenKind::RBrace,
                        span: Span::new(line_num, col, col + 1),
                    });
                }
                ',' => {
                    chars.next();
                    tokens.push(Token {
                        kind: TokenKind::Comma,
                        span: Span::new(line_num, col, col + 1),
                    });
                }
                ':' => {
                    chars.next();
                    tokens.push(Token {
                        kind: TokenKind::Colon,
                        span: Span::new(line_num, col, col + 1),
                    });
                }
                '.' => {
                    chars.next();
                    if let Some(&(_, '.')) = chars.peek() {
                        chars.next();
                        tokens.push(Token {
                            kind: TokenKind::DotDot,
                            span: Span::new(line_num, col, col + 2),
                        });
                    } else {
                        tokens.push(Token {
                            kind: TokenKind::Dot,
                            span: Span::new(line_num, col, col + 1),
                        });
                    }
                }
                '+' => {
                    chars.next();
                    if let Some(&(_, '=')) = chars.peek() {
                        chars.next();
                        tokens.push(Token {
                            kind: TokenKind::PlusEq,
                            span: Span::new(line_num, col, col + 2),
                        });
                    } else {
                        tokens.push(Token {
                            kind: TokenKind::Plus,
                            span: Span::new(line_num, col, col + 1),
                        });
                    }
                }
                '-' => {
                    chars.next();
                    if let Some(&(_, '>')) = chars.peek() {
                        chars.next();
                        tokens.push(Token {
                            kind: TokenKind::Arrow,
                            span: Span::new(line_num, col, col + 2),
                        });
                    } else if let Some(&(_, '=')) = chars.peek() {
                        chars.next();
                        tokens.push(Token {
                            kind: TokenKind::MinusEq,
                            span: Span::new(line_num, col, col + 2),
                        });
                    } else {
                        tokens.push(Token {
                            kind: TokenKind::Minus,
                            span: Span::new(line_num, col, col + 1),
                        });
                    }
                }
                '*' => {
                    chars.next();
                    if let Some(&(_, '=')) = chars.peek() {
                        chars.next();
                        tokens.push(Token {
                            kind: TokenKind::StarEq,
                            span: Span::new(line_num, col, col + 2),
                        });
                    } else {
                        tokens.push(Token {
                            kind: TokenKind::Star,
                            span: Span::new(line_num, col, col + 1),
                        });
                    }
                }
                '/' => {
                    chars.next();
                    if let Some(&(_, '=')) = chars.peek() {
                        chars.next();
                        tokens.push(Token {
                            kind: TokenKind::SlashEq,
                            span: Span::new(line_num, col, col + 2),
                        });
                    } else {
                        tokens.push(Token {
                            kind: TokenKind::Slash,
                            span: Span::new(line_num, col, col + 1),
                        });
                    }
                }
                '%' => {
                    chars.next();
                    tokens.push(Token {
                        kind: TokenKind::Percent,
                        span: Span::new(line_num, col, col + 1),
                    });
                }
                '&' => {
                    chars.next();
                    tokens.push(Token {
                        kind: TokenKind::Amp,
                        span: Span::new(line_num, col, col + 1),
                    });
                }
                '|' => {
                    chars.next();
                    tokens.push(Token {
                        kind: TokenKind::Pipe,
                        span: Span::new(line_num, col, col + 1),
                    });
                }
                '^' => {
                    chars.next();
                    tokens.push(Token {
                        kind: TokenKind::Caret,
                        span: Span::new(line_num, col, col + 1),
                    });
                }
                '=' => {
                    chars.next();
                    if let Some(&(_, '=')) = chars.peek() {
                        chars.next();
                        tokens.push(Token {
                            kind: TokenKind::EqEq,
                            span: Span::new(line_num, col, col + 2),
                        });
                    } else {
                        tokens.push(Token {
                            kind: TokenKind::Eq,
                            span: Span::new(line_num, col, col + 1),
                        });
                    }
                }
                '!' => {
                    chars.next();
                    if let Some(&(_, '=')) = chars.peek() {
                        chars.next();
                        tokens.push(Token {
                            kind: TokenKind::Ne,
                            span: Span::new(line_num, col, col + 2),
                        });
                    } else {
                        tokens.push(Token {
                            kind: TokenKind::Bang,
                            span: Span::new(line_num, col, col + 1),
                        });
                    }
                }
                '<' => {
                    chars.next();
                    if let Some(&(_, '<')) = chars.peek() {
                        chars.next();
                        tokens.push(Token {
                            kind: TokenKind::Shl,
                            span: Span::new(line_num, col, col + 2),
                        });
                    } else if let Some(&(_, '=')) = chars.peek() {
                        chars.next();
                        tokens.push(Token {
                            kind: TokenKind::Le,
                            span: Span::new(line_num, col, col + 2),
                        });
                    } else {
                        tokens.push(Token {
                            kind: TokenKind::Lt,
                            span: Span::new(line_num, col, col + 1),
                        });
                    }
                }
                '>' => {
                    chars.next();
                    if let Some(&(_, '>')) = chars.peek() {
                        chars.next();
                        tokens.push(Token {
                            kind: TokenKind::Shr,
                            span: Span::new(line_num, col, col + 2),
                        });
                    } else if let Some(&(_, '=')) = chars.peek() {
                        chars.next();
                        tokens.push(Token {
                            kind: TokenKind::Ge,
                            span: Span::new(line_num, col, col + 2),
                        });
                    } else {
                        tokens.push(Token {
                            kind: TokenKind::Gt,
                            span: Span::new(line_num, col, col + 1),
                        });
                    }
                }
                '"' => {
                    chars.next();
                    let mut s = String::new();
                    let mut closed = false;
                    let mut end_col = col + 1;
                    while let Some(&(i, c)) = chars.peek() {
                        chars.next();
                        end_col = i + 2;
                        if c == '"' {
                            closed = true;
                            break;
                        } else if c == '\\' {
                            if let Some(&(_, esc)) = chars.peek() {
                                chars.next();
                                match esc {
                                    'n' => s.push('\n'),
                                    'r' => s.push('\r'),
                                    't' => s.push('\t'),
                                    '0' => s.push('\0'),
                                    '"' => s.push('"'),
                                    '\\' => s.push('\\'),
                                    other => s.push(other),
                                }
                            }
                        } else {
                            s.push(c);
                        }
                    }
                    if !closed {
                        return Err(LexError {
                            message: "Chaîne non terminée".to_string(),
                            span: Span::new(line_num, col, end_col),
                        });
                    }
                    tokens.push(Token {
                        kind: TokenKind::Str(s),
                        span: Span::new(line_num, col, end_col),
                    });
                }
                c if c.is_ascii_digit() => {
                    let start = byte_idx;
                    let mut is_float = false;
                    // `t.0.1` (champ de tuple encha?n?) : apr?s un `.`, le point suivant
                    // s?pare deux champs et ne fait pas partie d'un flottant.
                    let after_dot = matches!(tokens.last().map(|t| &t.kind), Some(TokenKind::Dot));
                    // Alternate integer bases: 0x..., 0b..., 0o...
                    let mut radix: u32 = 10;
                    let mut base_prefix = false;
                    if c == '0' {
                        let mut look = chars.clone();
                        look.next();
                        if let Some(&(_, p)) = look.peek() {
                            match p {
                                'x' | 'X' => {
                                    radix = 16;
                                    base_prefix = true;
                                }
                                'b' | 'B' => {
                                    radix = 2;
                                    base_prefix = true;
                                }
                                'o' | 'O' => {
                                    radix = 8;
                                    base_prefix = true;
                                }
                                _ => {}
                            }
                        }
                    }
                    if base_prefix {
                        chars.next(); // '0'
                        chars.next(); // prefix letter
                        while let Some(&(_, d)) = chars.peek() {
                            if d.is_ascii_alphanumeric() || d == '_' {
                                chars.next();
                            } else {
                                break;
                            }
                        }
                    } else {
                        while let Some(&(_, d)) = chars.peek() {
                            if d.is_ascii_digit() || d == '_' {
                                chars.next();
                            } else if d == '.' {
                                // Check that it's not `..` range operator
                                let mut look = chars.clone();
                                look.next();
                                if matches!(look.peek(), Some(&(_, '.'))) {
                                    break;
                                }
                                if is_float || after_dot {
                                    break;
                                }
                                is_float = true;
                                chars.next();
                            } else {
                                break;
                            }
                        }
                        // Scientific notation: 1e5, 1.5e-3, 2E+10
                        if let Some(&(_, e)) = chars.peek() {
                            if e == 'e' || e == 'E' {
                                let mut look = chars.clone();
                                look.next();
                                let mut exp_ok = false;
                                if let Some(&(_, s)) = look.peek() {
                                    if s == '+' || s == '-' {
                                        look.next();
                                    }
                                }
                                if let Some(&(_, d)) = look.peek() {
                                    if d.is_ascii_digit() {
                                        exp_ok = true;
                                    }
                                }
                                if exp_ok {
                                    is_float = true;
                                    chars.next(); // e/E
                                    if let Some(&(_, s)) = chars.peek() {
                                        if s == '+' || s == '-' {
                                            chars.next();
                                        }
                                    }
                                    while let Some(&(_, d)) = chars.peek() {
                                        if d.is_ascii_digit() || d == '_' {
                                            chars.next();
                                        } else {
                                            break;
                                        }
                                    }
                                }
                            }
                        }
                    }
                    let end = chars.peek().map(|&(i, _)| i).unwrap_or(line.len());
                    let raw = line[start..end].replace('_', "");
                    let span = Span::new(line_num, start + 1, end + 1);
                    if is_float {
                        let val = raw.parse::<f64>().map_err(|_| LexError {
                            message: format!("Nombre flottant invalide: {}", raw),
                            span,
                        })?;
                        tokens.push(Token {
                            kind: TokenKind::Float(val),
                            span,
                        });
                    } else if base_prefix {
                        let digits = &raw[2..];
                        let val = i64::from_str_radix(digits, radix).map_err(|_| LexError {
                            message: format!("Entier invalide: {}", raw),
                            span,
                        })?;
                        tokens.push(Token {
                            kind: TokenKind::Int(val),
                            span,
                        });
                    } else {
                        match raw.parse::<i64>() {
                            Ok(val) => {
                                tokens.push(Token {
                                    kind: TokenKind::Int(val),
                                    span,
                                });
                            }
                            // `-9223372036854775808` = i64::MIN : la magnitude dépasse i64::MAX,
                            // on replie donc le signe moins unaire dans le littéral.
                            Err(_)
                                if raw == "9223372036854775808"
                                    && matches!(tokens.last(), Some(t) if t.kind == TokenKind::Minus)
                                    && is_unary_minus_context(&tokens) =>
                            {
                                let minus = tokens.pop().unwrap();
                                tokens.push(Token {
                                    kind: TokenKind::Int(i64::MIN),
                                    span: Span::new(line_num, minus.span.col, end + 1),
                                });
                            }
                            Err(_) => {
                                return Err(LexError {
                                    message: format!("Entier invalide: {}", raw),
                                    span,
                                });
                            }
                        }
                    }
                }
                c if c.is_ascii_alphabetic() || c == '_' => {
                    let start = byte_idx;
                    while let Some(&(_, d)) = chars.peek() {
                        if d.is_ascii_alphanumeric() || d == '_' {
                            chars.next();
                        } else {
                            break;
                        }
                    }
                    let end = chars.peek().map(|&(i, _)| i).unwrap_or(line.len());
                    let ident = &line[start..end];
                    let kind = match ident {
                        "fn" => TokenKind::Fn,
                        "let" => TokenKind::Let,
                        "mut" => TokenKind::Mut,
                        "type" => TokenKind::Type,
                        "table" => TokenKind::Table,
                        "vec" => TokenKind::Vec,
                        "slice" => TokenKind::Slice,
                        "region" => TokenKind::Region,
                        "defer" => TokenKind::Defer,
                        "const" => TokenKind::Const,
                        "extern" => TokenKind::Extern,
                        "if" => TokenKind::If,
                        "elif" => TokenKind::Elif,
                        "else" => TokenKind::Else,
                        "while" => TokenKind::While,
                        "for" => TokenKind::For,
                        "in" => TokenKind::In,
                        "return" => TokenKind::Return,
                        "break" => TokenKind::Break,
                        "continue" => TokenKind::Continue,
                        "requires" => TokenKind::Requires,
        "import" | "use" => TokenKind::Import,
        "enum" => TokenKind::Enum,
        "match" => TokenKind::Match,
                        "mod" => TokenKind::Mod,
                        "pub" => TokenKind::Pub,
                        "as" => TokenKind::As,
                        "true" => TokenKind::True,
                        "false" => TokenKind::False,
                        "and" => TokenKind::And,
                        "or" => TokenKind::Or,
                        "not" => TokenKind::Not,
                        _ => TokenKind::Ident(ident.to_string()),
                    };
                    tokens.push(Token {
                        kind,
                        span: Span::new(line_num, start + 1, end + 1),
                    });
                }
                other => {
                    return Err(LexError {
                        message: format!("Caractère inattendu: '{}'", other),
                        span: Span::new(line_num, col, col + 1),
                    });
                }
            }
        }

        if paren_depth == 0 {
            tokens.push(Token {
                kind: TokenKind::Newline,
                span: Span::new(line_num, line.len() + 1, line.len() + 1),
            });
        }
    }

    let last_line = src.lines().count() + 1;
    while indent_stack.len() > 1 {
        indent_stack.pop();
        tokens.push(Token {
            kind: TokenKind::Dedent,
            span: Span::new(last_line, 1, 1),
        });
    }

    tokens.push(Token {
        kind: TokenKind::Eof,
        span: Span::new(last_line, 1, 1),
    });

    Ok(tokens)
}
