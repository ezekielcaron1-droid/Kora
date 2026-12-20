//! Serveur LSP minimal pour Kora (`kora lsp`), sans dépendance externe.
//!
//! Transport : JSON-RPC 2.0 sur stdin/stdout, trames `Content-Length: N\r\n\r\n<json>`.
//! Fonctionnalités : synchronisation de documents (synchro complète), diagnostics
//! (lexer, parseur, vérificateur de types/effets ; E0001, E0002, E0xxx), survol (`hover`),
//! complétion (mots-clés, builtins, fonctions du document), formatage (`kora fmt`),
//! `initialize` / `shutdown` / `exit`.
//!
//! Les erreurs sont notifiées par `textDocument/publishDiagnostics` ; les positions LSP
//! (UTF-16) sont converties depuis les positions Kora (1-based, en caractères).

use crate::{fmt, json, lexer, load_imports, parser, sema};
use std::collections::{HashMap, HashSet};
use std::io::{self, BufRead, BufReader, Read, Write};

const KEYWORDS: &[&str] = &[
    "fn", "let", "mut", "if", "elif", "else", "while", "for", "in", "return", "break",
    "continue", "type", "table", "vec", "region", "and", "or", "not", "true", "false",
    "requires", "import", "use", "enum", "match", "mod", "pub", "defer", "const", "extern",
];

const BUILTINS: &[(&str, &str)] = &[
    ("print", "print(valeur) : affiche une valeur (effet !io)"),
    ("len", "len(x) : longueur d'une chaine ou d'un vec"),
    ("min", "min(a, b) : minimum de deux i64"),
    ("max", "max(a, b) : maximum de deux i64"),
    ("abs", "abs(x) : valeur absolue"),
    ("sqrt", "sqrt(x: f64) -> f64"),
    ("sin", "sin(x: f64) -> f64"),
    ("cos", "cos(x: f64) -> f64"),
    ("exp", "exp(x: f64) -> f64"),
    ("ln", "ln(x: f64) -> f64"),
    ("pow", "pow(x: f64, y: f64) -> f64"),
    ("str_find", "str_find(s, motif) : position ou -1"),
    ("str_starts_with", "str_starts_with(s, prefixe) -> bool"),
    ("str_ends_with", "str_ends_with(s, suffixe) -> bool"),
    ("str_cmp", "str_cmp(a, b) -> i64 (-1, 0, 1)"),
    ("str_upper", "str_upper(s) -> str"),
    ("str_lower", "str_lower(s) -> str"),
    ("str_trim", "str_trim(s) -> str"),
    ("str_repeat", "str_repeat(s, n) -> str"),
    ("str_char", "str_char(s, i) -> str"),
    ("str_code", "str_code(s, i) -> i64"),
    ("str_from_code", "str_from_code(c) -> str"),
    ("env_get", "env_get(nom) -> str (variable d'environnement)"),
    ("input", "input() -> str (lit une ligne sur l'entree standard)"),
    ("read_file", "read_file(chemin) -> str"),
    ("write_file", "write_file(chemin, contenu) -> unit"),
    ("file_exists", "file_exists(chemin) -> bool"),
    ("delete_file", "delete_file(chemin) -> unit"),
    ("arg_count", "arg_count() -> i64"),
    ("arg_str", "arg_str(i) -> str"),
    ("arg_int", "arg_int(i) -> i64"),
    ("now_ms", "now_ms() -> i64 (horloge epoch)"),
    ("clock_ms", "clock_ms() -> i64 (ms depuis le demarrage)"),
    ("sleep_ms", "sleep_ms(n) -> unit"),
    ("win", "win(\"Nom\", args...) : appelle une fonction Win32 (cible Windows)"),
    ("mem_alloc", "mem_alloc(n) -> i64 (memoire brute zero-remplie)"),
    ("mem_load64", "mem_load64(ptr, offset) -> i64"),
    ("mem_load32", "mem_load32(ptr, offset) -> i64"),
    ("mem_load8", "mem_load8(ptr, offset) -> i64"),
    ("mem_store64", "mem_store64(ptr, offset, valeur) -> unit"),
    ("mem_store32", "mem_store32(ptr, offset, valeur) -> unit"),
    ("mem_store8", "mem_store8(ptr, offset, valeur) -> unit"),
    ("fn_addr", "fn_addr(\"nom\") -> i64 : adresse d'une fonction Kora (callbacks)"),
    ("ptr_str", "ptr_str(ptr) -> str : retype un pointeur en chaine"),
];

// --------------------------------------------------------------------------- JSON minimal

#[derive(Debug, Clone)]
enum J {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<J>),
    Obj(Vec<(String, J)>),
}

impl J {
    fn get(&self, k: &str) -> Option<&J> {
        if let J::Obj(m) = self {
            for (kk, v) in m {
                if kk == k {
                    return Some(v);
                }
            }
        }
        None
    }
    fn str(&self) -> Option<&str> {
        if let J::Str(s) = self {
            Some(s)
        } else {
            None
        }
    }
    fn arr(&self) -> Option<&Vec<J>> {
        if let J::Arr(a) = self {
            Some(a)
        } else {
            None
        }
    }
    fn num(&self) -> Option<f64> {
        if let J::Num(n) = self {
            Some(*n)
        } else {
            None
        }
    }
}

struct JParser<'a> {
    b: &'a [u8],
    i: usize,
}

impl<'a> JParser<'a> {
    fn new(s: &'a str) -> Self {
        Self { b: s.as_bytes(), i: 0 }
    }
    fn ws(&mut self) {
        while self.i < self.b.len() && (self.b[self.i] as char).is_whitespace() {
            self.i += 1;
        }
    }
    fn peek(&self) -> Option<u8> {
        self.b.get(self.i).copied()
    }
    fn value(&mut self) -> Result<J, String> {
        self.ws();
        let c = self.peek().ok_or("fin de JSON inattendue")?;
        match c {
            b'{' => {
                self.i += 1;
                let mut m = Vec::new();
                self.ws();
                if self.peek() == Some(b'}') {
                    self.i += 1;
                    return Ok(J::Obj(m));
                }
                loop {
                    self.ws();
                    let k = self.string()?;
                    self.ws();
                    self.expect(b':')?;
                    let v = self.value()?;
                    m.push((k, v));
                    self.ws();
                    match self.peek() {
                        Some(b',') => self.i += 1,
                        Some(b'}') => {
                            self.i += 1;
                            break;
                        }
                        _ => return Err("objet JSON : ',' ou '}' attendu".to_string()),
                    }
                }
                Ok(J::Obj(m))
            }
            b'[' => {
                self.i += 1;
                let mut a = Vec::new();
                self.ws();
                if self.peek() == Some(b']') {
                    self.i += 1;
                    return Ok(J::Arr(a));
                }
                loop {
                    a.push(self.value()?);
                    self.ws();
                    match self.peek() {
                        Some(b',') => self.i += 1,
                        Some(b']') => {
                            self.i += 1;
                            break;
                        }
                        _ => return Err("tableau JSON : ',' ou ']' attendu".to_string()),
                    }
                }
                Ok(J::Arr(a))
            }
            b'"' => Ok(J::Str(self.string()?)),
            b't' => {
                self.lit("true")?;
                Ok(J::Bool(true))
            }
            b'f' => {
                self.lit("false")?;
                Ok(J::Bool(false))
            }
            b'n' => {
                self.lit("null")?;
                Ok(J::Null)
            }
            _ => {
                let st = self.i;
                while self.i < self.b.len()
                    && matches!(self.b[self.i], b'0'..=b'9' | b'-' | b'+' | b'.' | b'e' | b'E')
                {
                    self.i += 1;
                }
                let t = std::str::from_utf8(&self.b[st..self.i]).map_err(|_| "nombre invalide".to_string())?;
                t.parse::<f64>().map(J::Num).map_err(|_| format!("JSON : valeur inattendue '{}'", t))
            }
        }
    }
    fn expect(&mut self, c: u8) -> Result<(), String> {
        if self.peek() == Some(c) {
            self.i += 1;
            Ok(())
        } else {
            Err(format!("JSON : '{}' attendu", c as char))
        }
    }
    fn lit(&mut self, s: &str) -> Result<(), String> {
        if self.b[self.i..].starts_with(s.as_bytes()) {
            self.i += s.len();
            Ok(())
        } else {
            Err(format!("JSON : '{}' attendu", s))
        }
    }
    fn hex4(&mut self) -> Result<u32, String> {
        let mut v = 0u32;
        for _ in 0..4 {
            let c = self.peek().ok_or("echappement \\u incomplet")?;
            self.i += 1;
            let d = match c {
                b'0'..=b'9' => (c - b'0') as u32,
                b'a'..=b'f' => (c - b'a' + 10) as u32,
                b'A'..=b'F' => (c - b'A' + 10) as u32,
                _ => return Err("echappement \\u invalide".to_string()),
            };
            v = v * 16 + d;
        }
        Ok(v)
    }
    fn string(&mut self) -> Result<String, String> {
        self.expect(b'"')?;
        let mut out = String::new();
        loop {
            let c = self.peek().ok_or("chaine JSON non terminee")?;
            self.i += 1;
            match c {
                b'"' => break,
                b'\\' => {
                    let e = self.peek().ok_or("echappement non termine")?;
                    self.i += 1;
                    match e {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'b' => out.push('\u{0008}'),
                        b'f' => out.push('\u{000C}'),
                        b'u' => {
                            let mut cp = self.hex4()?;
                            if (0xD800..0xDC00).contains(&cp)
                                && self.peek() == Some(b'\\')
                                && self.b.get(self.i + 1) == Some(&b'u')
                            {
                                self.i += 2;
                                let lo = self.hex4()?;
                                cp = 0x10000 + ((cp - 0xD800) << 10) + (lo.wrapping_sub(0xDC00) & 0x3FF);
                            }
                            out.push(char::from_u32(cp).unwrap_or('\u{FFFD}'));
                        }
                        _ => return Err("echappement JSON invalide".to_string()),
                    }
                }
                _ => {
                    // Copie du caractere UTF-8 complet (1 a 4 octets).
                    let st = self.i - 1;
                    let len = if c < 0x80 {
                        1
                    } else if c >> 5 == 0b110 {
                        2
                    } else if c >> 4 == 0b1110 {
                        3
                    } else {
                        4
                    };
                    let end = st + len;
                    if end > self.b.len() {
                        return Err("UTF-8 tronque".to_string());
                    }
                    let s = std::str::from_utf8(&self.b[st..end]).map_err(|_| "UTF-8 invalide".to_string())?;
                    out.push_str(s);
                    self.i = end;
                }
            }
        }
        Ok(out)
    }
}

fn parse_json(s: &str) -> Result<J, String> {
    let mut p = JParser::new(s);
    let v = p.value()?;
    p.ws();
    Ok(v)
}

// --------------------------------------------------------------------------- trames LSP

fn read_message(r: &mut BufReader<io::Stdin>) -> Option<String> {
    let mut len: Option<usize> = None;
    loop {
        let mut line = String::new();
        let n = r.read_line(&mut line).ok()?;
        if n == 0 {
            return None;
        }
        let t = line.trim_end_matches(['\r', '\n']);
        if t.is_empty() {
            break;
        }
        if let Some(rest) = t.strip_prefix("Content-Length:") {
            len = rest.trim().parse::<usize>().ok();
        }
    }
    let len = len?;
    let mut buf = vec![0u8; len];
    r.read_exact(&mut buf).ok()?;
    String::from_utf8(buf).ok()
}

fn send(out: &mut io::StdoutLock, body: &str) {
    let _ = write!(out, "Content-Length: {}\r\n\r\n{}", body.len(), body);
    let _ = out.flush();
}

fn response(id: &str, result: &str) -> String {
    format!("{{\"jsonrpc\": \"2.0\", \"id\": {}, \"result\": {}}}", id, result)
}

fn error_response(id: &str, code: i64, message: &str) -> String {
    format!(
        "{{\"jsonrpc\": \"2.0\", \"id\": {}, \"error\": {{\"code\": {}, \"message\": {}}}}}",
        id,
        code,
        json::escape_json(message)
    )
}

fn notification(method: &str, params: &str) -> String {
    format!("{{\"jsonrpc\": \"2.0\", \"method\": {}, \"params\": {}}}", json::escape_json(method), params)
}

/// L'identifiant JSON-RPC est recopie tel quel (nombre ou chaine).
fn id_text(id: &J) -> String {
    match id {
        J::Num(n) => {
            if n.fract() == 0.0 && n.abs() < 9.0e15 {
                format!("{}", *n as i64)
            } else {
                format!("{}", n)
            }
        }
        J::Str(s) => json::escape_json(s),
        J::Null => "null".to_string(),
        other => format!("{:?}", other),
    }
}

// --------------------------------------------------------------------------- positions

fn utf16_len(s: &str) -> usize {
    s.chars().map(|c| c.len_utf16()).sum()
}

fn line_body(text: &str, line1: usize) -> &str {
    text.split('\n').nth(line1.saturating_sub(1)).unwrap_or("").trim_end_matches('\r')
}

/// Convertit (ligne, col 1-based en caracteres) en position LSP 0-based (ligne, UTF-16).
fn pos_of(text: &str, line1: usize, col1: usize) -> (usize, usize) {
    let body = line_body(text, line1.max(1));
    let prefix: String = body.chars().take(col1.saturating_sub(1)).collect();
    (line1.saturating_sub(1), utf16_len(&prefix))
}

fn range_from_span(text: &str, line: usize, col: usize, end_col: usize) -> (usize, usize, usize, usize) {
    let (l, sc) = pos_of(text, line, col);
    let max_c = utf16_len(line_body(text, line.max(1)));
    let (_, mut ec) = pos_of(text, line, end_col.max(col + 1));
    if ec <= sc {
        ec = (sc + 1).min(max_c);
    }
    (l, sc.min(max_c), l, ec)
}

/// Position LSP (0-based, UTF-16) -> offset en octets dans le texte.
fn offset_of(text: &str, line0: usize, utf16_col: usize) -> usize {
    let mut off = 0usize;
    let mut line = 0usize;
    for l in text.split_inclusive('\n') {
        if line == line0 {
            let mut units = 0usize;
            for (i, ch) in l.char_indices() {
                if ch == '\n' || ch == '\r' {
                    break;
                }
                if units >= utf16_col {
                    return off + i;
                }
                units += ch.len_utf16();
            }
            return off + l.trim_end_matches(['\r', '\n']).len();
        }
        off += l.len();
        line += 1;
    }
    text.len()
}

fn ident_at(text: &str, off: usize) -> String {
    let b = text.as_bytes();
    let mut s = off.min(b.len());
    while s > 0 && (b[s - 1].is_ascii_alphanumeric() || b[s - 1] == b'_') {
        s -= 1;
    }
    let mut e = off.min(b.len());
    while e < b.len() && (b[e].is_ascii_alphanumeric() || b[e] == b'_') {
        e += 1;
    }
    String::from_utf8_lossy(&b[s..e]).to_string()
}

fn position_of(params: &J) -> (usize, usize) {
    let p = params.get("position");
    let line = p.and_then(|p| p.get("line")).and_then(|v| v.num()).unwrap_or(0.0) as usize;
    let ch = p.and_then(|p| p.get("character")).and_then(|v| v.num()).unwrap_or(0.0) as usize;
    (line, ch)
}

fn uri_to_path(uri: &str) -> String {
    let u = uri.strip_prefix("file://").unwrap_or(uri);
    let bytes = u.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("");
            if let Ok(v) = u8::from_str_radix(hex, 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    let mut s = String::from_utf8_lossy(&out).to_string();
    // Windows : "/C:/chemin" -> "C:/chemin"
    if cfg!(windows) {
        let b = s.as_bytes();
        if b.len() >= 3 && b[0] == b'/' && b[1].is_ascii_alphabetic() && b[2] == b':' {
            s.remove(0);
        }
    }
    s
}

// --------------------------------------------------------------------------- diagnostics

fn diagnostics_json(path: &str, text: &str) -> String {
    let mut items: Vec<String> = Vec::new();
    {
        let mut push = |code: &str, severity: u8, line: usize, col: usize, end_col: usize, msg: &str| {
            let (sl, sc, el, ec) = range_from_span(text, line, col, end_col);
            items.push(format!(
                "{{\"range\": {{\"start\": {{\"line\": {}, \"character\": {}}}, \"end\": {{\"line\": {}, \"character\": {}}}}}, \"severity\": {}, \"code\": {}, \"source\": \"kora\", \"message\": {}}}",
                sl,
                sc,
                el,
                ec,
                severity,
                json::escape_json(code),
                json::escape_json(msg)
            ));
        };
        match lexer::tokenize(text) {
            Err(e) => push("E0001", 1, e.span.line, e.span.col, e.span.end_col, &e.message),
            Ok(tokens) => {
                let mut p = parser::Parser::new(tokens);
                match p.parse_program() {
                    Err(e) => push("E0002", 1, e.span.line, e.span.col, e.span.end_col, &e.message),
                    Ok(mut program) => {
                        if std::path::Path::new(path).is_file() {
                            let mut visited = HashSet::new();
                            let key = std::fs::canonicalize(path)
                                .unwrap_or_else(|_| std::path::PathBuf::from(path))
                                .to_string_lossy()
                                .to_string();
                            visited.insert(key);
                            let _ = load_imports(&mut program, path, &mut visited);
                        }
                        let report = sema::check(&program);
                        for d in &report.diagnostics {
                            let sev = match d.severity {
                                "error" => 1,
                                "warning" => 2,
                                "info" => 3,
                                _ => 4,
                            };
                            let mut msg = d.message.clone();
                            if let Some(ref hint) = d.hint {
                                msg.push_str("\n aide: ");
                                msg.push_str(hint);
                            }
                            push(d.code, sev, d.span.line, d.span.col, d.span.end_col, &msg);
                        }
                    }
                }
            }
        }
    }
    format!("[{}]", items.join(", "))
}

// --------------------------------------------------------------------------- survol / completion

fn hover_json(text: &str, line0: usize, ch0: usize) -> String {
    let off = offset_of(text, line0, ch0);
    let word = ident_at(text, off);
    if word.is_empty() {
        return "null".to_string();
    }
    let mut doc: Option<String> = None;
    if KEYWORDS.contains(&word.as_str()) {
        doc = Some(format!("`{}` — mot-clé Kora", word));
    } else if let Some((_, d)) = BUILTINS.iter().find(|(n, _)| *n == word) {
        doc = Some(format!("```kora\n{}\n```\nBuiltin Kora", d));
    }
    if doc.is_none() {
        // Declaration `fn word(` ou `type word` dans le document courant.
        for l in text.lines() {
            let t = l.trim();
            let is_fn = t.starts_with("fn ") && (t.starts_with(&format!("fn {}(", word)) || t.starts_with(&format!("fn {}[", word)));
            let is_ty = t.starts_with("type ") && t[5..].trim_start().starts_with(&word) && t[5..].trim_start()[word.len()..].trim_start().starts_with(|c: char| c.is_whitespace() || c == '{');
            if is_fn || is_ty {
                doc = Some(format!("```kora\n{}\n```\n{}", t, if is_fn { "Fonction Kora" } else { "Type Kora" }));
                break;
            }
        }
    }
    match doc {
        Some(d) => format!(
            "{{\"contents\": {{\"kind\": \"markdown\", \"value\": {}}}}}",
            json::escape_json(&d)
        ),
        None => "null".to_string(),
    }
}

fn complete_json(text: &str) -> String {
    let mut items: Vec<String> = Vec::new();
    for k in KEYWORDS {
        items.push(format!(
            "{{\"label\": {}, \"kind\": 14, \"detail\": \"mot-cle Kora\"}}",
            json::escape_json(k)
        ));
    }
    for (n, d) in BUILTINS {
        items.push(format!(
            "{{\"label\": {}, \"kind\": 3, \"detail\": {}}}",
            json::escape_json(n),
            json::escape_json(d)
        ));
    }
    // Fonctions declarees dans le document : lignes `fn nom(` (indentation quelconque).
    let mut seen: HashSet<String> = HashSet::new();
    for l in text.lines() {
        let t = l.trim_start();
        if let Some(rest) = t.strip_prefix("fn ") {
            let name: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
            if !name.is_empty() && seen.insert(name.clone()) {
                items.push(format!(
                    "{{\"label\": {}, \"kind\": 2, \"detail\": {}}}",
                    json::escape_json(&name),
                    json::escape_json(t.trim_end())
                ));
            }
        }
    }
    format!(
        "{{\"isIncomplete\": false, \"items\": [{}]}}",
        items.join(", ")
    )
}

fn formatting_json(text: &str) -> String {
    let formatted = match lexer::tokenize(text) {
        Ok(tokens) => {
            let mut p = parser::Parser::new(tokens);
            match p.parse_program() {
                Ok(prog) => fmt::format_program(&prog),
                Err(_) => return "null".to_string(),
            }
        }
        Err(_) => return "null".to_string(),
    };
    if formatted == text {
        return "[]".to_string();
    }
    let end_line = text.matches('\n').count();
    let last = text.rsplit('\n').next().unwrap_or("");
    let end_char = utf16_len(last.trim_end_matches('\r'));
    format!(
        "[{{\"range\": {{\"start\": {{\"line\": 0, \"character\": 0}}, \"end\": {{\"line\": {}, \"character\": {}}}}}, \"newText\": {}}}]",
        end_line,
        end_char,
        json::escape_json(&formatted)
    )
}

// --------------------------------------------------------------------------- boucle serveur

struct Server {
    docs: HashMap<String, String>,
    shutdown: bool,
}

impl Server {
    fn publish(&self, out: &mut io::StdoutLock, uri: &str) {
        let empty = String::new();
        let text = self.docs.get(uri).unwrap_or(&empty);
        let diags = diagnostics_json(&uri_to_path(uri), text);
        let params = format!(
            "{{\"uri\": {}, \"diagnostics\": {}}}",
            json::escape_json(uri),
            diags
        );
        send(out, &notification("textDocument/publishDiagnostics", &params));
    }

    fn doc_and_pos(&self, params: &J) -> Option<(String, &str, usize, usize)> {
        let td = params.get("textDocument")?;
        let uri = td.get("uri")?.str()?.to_string();
        let (l, c) = position_of(params);
        let text = self.docs.get(&uri)?.as_str();
        Some((uri, text, l, c))
    }

    fn handle(&mut self, msg: &J, out: &mut io::StdoutLock) -> bool {
        let method = match msg.get("method").and_then(|m| m.str()) {
            Some(m) => m.to_string(),
            None => {
                // Reponse a une requete serveur (nous n'en emettons pas) : ignorer.
                return true;
            }
        };
        let params = msg.get("params").cloned().unwrap_or(J::Null);
        let id = msg.get("id");
        match method.as_str() {
            "initialize" => {
                if let Some(id) = id {
                    let result = "{\"capabilities\": {\"textDocumentSync\": {\"openClose\": true, \"change\": 1, \"save\": {\"includeText\": true}}, \"hoverProvider\": true, \"completionProvider\": {\"triggerCharacters\": [\".\", \" \"]}, \"documentFormattingProvider\": true}, \"serverInfo\": {\"name\": \"kora-lsp\", \"version\": \"0.4.0\"}}";
                    send(out, &response(&id_text(id), result));
                }
            }
            "initialized" => {}
            "shutdown" => {
                self.shutdown = true;
                if let Some(id) = id {
                    send(out, &response(&id_text(id), "null"));
                }
            }
            "exit" => return false,
            "textDocument/didOpen" => {
                if let Some(td) = params.get("textDocument") {
                    if let (Some(uri), Some(text)) = (
                        td.get("uri").and_then(|u| u.str()),
                        td.get("text").and_then(|t| t.str()),
                    ) {
                        self.docs.insert(uri.to_string(), text.to_string());
                        self.publish(out, uri);
                    }
                }
            }
            "textDocument/didChange" => {
                if let Some(td) = params.get("textDocument") {
                    if let Some(uri) = td.get("uri").and_then(|u| u.str()) {
                        if let Some(changes) = params.get("contentChanges").and_then(|c| c.arr()) {
                            if let Some(last) = changes.last() {
                                if let Some(text) = last.get("text").and_then(|t| t.str()) {
                                    self.docs.insert(uri.to_string(), text.to_string());
                                }
                            }
                        }
                        self.publish(out, uri);
                    }
                }
            }
            "textDocument/didSave" => {
                if let Some(td) = params.get("textDocument") {
                    if let Some(uri) = td.get("uri").and_then(|u| u.str()) {
                        if let Some(text) = params.get("text").and_then(|t| t.str()) {
                            self.docs.insert(uri.to_string(), text.to_string());
                        }
                        self.publish(out, uri);
                    }
                }
            }
            "textDocument/didClose" => {
                if let Some(uri) = params.get("textDocument").and_then(|t| t.get("uri")).and_then(|u| u.str()) {
                    self.docs.remove(uri);
                    let params = format!("{{\"uri\": {}, \"diagnostics\": []}}", json::escape_json(uri));
                    send(out, &notification("textDocument/publishDiagnostics", &params));
                }
            }
            "textDocument/hover" => {
                let result = match self.doc_and_pos(&params) {
                    Some((_, text, l, c)) => hover_json(text, l, c),
                    None => "null".to_string(),
                };
                if let Some(id) = id {
                    send(out, &response(&id_text(id), &result));
                }
            }
            "textDocument/completion" => {
                let result = match params.get("textDocument").and_then(|t| t.get("uri")).and_then(|u| u.str()) {
                    Some(uri) => match self.docs.get(uri) {
                        Some(text) => complete_json(text),
                        None => "{\"isIncomplete\": false, \"items\": []}".to_string(),
                    },
                    None => "{\"isIncomplete\": false, \"items\": []}".to_string(),
                };
                if let Some(id) = id {
                    send(out, &response(&id_text(id), &result));
                }
            }
            "textDocument/formatting" => {
                let result = match params.get("textDocument").and_then(|t| t.get("uri")).and_then(|u| u.str()) {
                    Some(uri) => match self.docs.get(uri) {
                        Some(text) => formatting_json(text),
                        None => "null".to_string(),
                    },
                    None => "null".to_string(),
                };
                if let Some(id) = id {
                    send(out, &response(&id_text(id), &result));
                }
            }
            _ => {
                if let Some(id) = id {
                    send(
                        out,
                        &error_response(&id_text(id), -32601, &format!("methode inconnue: {}", method)),
                    );
                }
                // Notification inconnue ($/cancelRequest, $/setTrace...) : ignoree.
            }
        }
        true
    }
}

/// Point d'entree `kora lsp` : boucle JSON-RPC jusqu'a `exit` ou fermeture de stdin.
pub fn run() -> i32 {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut reader = BufReader::new(stdin);
    let mut out = stdout.lock();
    let mut server = Server {
        docs: HashMap::new(),
        shutdown: false,
    };
    loop {
        let raw = match read_message(&mut reader) {
            Some(r) => r,
            None => break,
        };
        let msg = match parse_json(&raw) {
            Ok(m) => m,
            Err(e) => {
                send(&mut out, &error_response("null", -32700, &format!("JSON invalide: {}", e)));
                continue;
            }
        };
        if !server.handle(&msg, &mut out) {
            break;
        }
    }
    // Convention LSP : code 0 si `shutdown` a ete recu avant `exit`, 1 sinon.
    if server.shutdown {
        0
    } else {
        1
    }
}
