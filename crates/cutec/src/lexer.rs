use crate::ast::Span;

#[derive(Clone, Debug, PartialEq)]
pub enum TokKind {
    Ident(String),
    Int(i64),
    Float(f64),
    Str(String), // raw inner text, escapes not decoded
    Punct(String),
    Newline,
    Eof,
}

#[derive(Clone, Debug)]
pub struct Token {
    pub kind: TokKind,
    pub span: Span,
}

pub struct Lexer<'a> {
    src: &'a [u8],
    pos: usize,
    line: usize,
    col: usize,
    base_offset: usize,
}

impl<'a> Lexer<'a> {
    pub fn new(src: &'a str) -> Lexer<'a> {
        Lexer {
            src: src.as_bytes(),
            pos: 0,
            line: 1,
            col: 1,
            base_offset: 0,
        }
    }

    pub fn new_at(src: &'a str, base_offset: usize, line: usize, col: usize) -> Lexer<'a> {
        Lexer {
            src: src.as_bytes(),
            pos: 0,
            line,
            col,
            base_offset,
        }
    }

    fn peek(&self) -> Option<u8> {
        self.src.get(self.pos).copied()
    }
    fn peek_at(&self, n: usize) -> Option<u8> {
        self.src.get(self.pos + n).copied()
    }
    fn bump(&mut self) -> Option<u8> {
        let c = self.peek()?;
        self.pos += 1;
        if c == b'\n' {
            self.line += 1;
            self.col = 1;
        } else {
            self.col += 1;
        }
        Some(c)
    }

    fn skip_line_comment(&mut self) {
        while let Some(c) = self.peek() {
            if c == b'\n' {
                break;
            }
            self.bump();
        }
    }

    fn skip_block_comment(&mut self) -> bool {
        // caller consumed "/*"; returns true if the comment contained a newline
        let mut depth = 1usize;
        let mut had_newline = false;
        while self.peek().is_some() {
            if self.peek() == Some(b'/') && self.peek_at(1) == Some(b'*') {
                self.bump();
                self.bump();
                depth += 1;
            } else if self.peek() == Some(b'*') && self.peek_at(1) == Some(b'/') {
                self.bump();
                self.bump();
                depth -= 1;
                if depth == 0 {
                    break;
                }
            } else {
                if self.peek() == Some(b'\n') {
                    had_newline = true;
                }
                self.bump();
            }
        }
        had_newline
    }

    pub fn tokenize(&mut self) -> Result<Vec<Token>, (String, Span)> {
        let mut tokens: Vec<Token> = Vec::new();
        let mut paren_depth = 0usize;
        loop {
            // skip spaces and comments
            loop {
                match self.peek() {
                    Some(b' ') | Some(b'\t') | Some(b'\r') => {
                        self.bump();
                    }
                    Some(b'/') if self.peek_at(1) == Some(b'/') => {
                        self.bump();
                        self.bump();
                        self.skip_line_comment();
                    }
                    Some(b'/') if self.peek_at(1) == Some(b'*') => {
                        let line = self.line;
                        let col = self.col;
                        let start = self.pos;
                        self.bump();
                        self.bump();
                        let had_nl = self.skip_block_comment();
                        if had_nl {
                            let span = Span::new(line, col, self.base_offset + start, self.base_offset + self.pos);
                            push_newline(&mut tokens, span, &mut paren_depth);
                        }
                    }
                    _ => break,
                }
            }
            let line = self.line;
            let col = self.col;
            let start = self.pos;
            let c = match self.peek() {
                Some(c) => c,
                None => {
                    tokens.push(Token {
                        kind: TokKind::Eof,
                        span: Span::new(line, col, self.base_offset + start, self.base_offset + start),
                    });
                    break;
                }
            };
            if c == b'\n' {
                self.bump();
                let span = Span::new(line, col, self.base_offset + start, self.base_offset + self.pos);
                if paren_depth == 0 {
                    // skip when previous token continues or next line starts with '.'
                    let prev_cont =
                        matches!(tokens.last().map(|t| &t.kind), Some(TokKind::Punct(p)) if is_cont_punct(p));
                    let next_dot = self.next_nonblank_starts_dot();
                    if !prev_cont && !next_dot {
                        push_newline(&mut tokens, span, &mut paren_depth);
                    }
                }
                continue;
            }
            if c.is_ascii_alphabetic() || c == b'_' {
                self.bump();
                while let Some(n) = self.peek() {
                    if n.is_ascii_alphanumeric() || n == b'_' {
                        self.bump();
                    } else {
                        break;
                    }
                }
                let text = std::str::from_utf8(&self.src[start..self.pos]).unwrap().to_string();
                tokens.push(Token {
                    kind: TokKind::Ident(text),
                    span: Span::new(line, col, self.base_offset + start, self.base_offset + self.pos),
                });
                continue;
            }
            if c.is_ascii_digit() {
                // hex
                if c == b'0' && (self.peek_at(1) == Some(b'x') || self.peek_at(1) == Some(b'X')) {
                    self.bump();
                    self.bump();
                    while let Some(n) = self.peek() {
                        if n.is_ascii_hexdigit() || n == b'_' {
                            self.bump();
                        } else {
                            break;
                        }
                    }
                    let raw: String = std::str::from_utf8(&self.src[start + 2..self.pos])
                        .unwrap()
                        .chars()
                        .filter(|ch| *ch != '_')
                        .collect();
                    let val = i64::from_str_radix(&raw, 16).map_err(|_| {
                        (
                            "invalid hex literal".to_string(),
                            Span::new(line, col, self.base_offset + start, self.base_offset + self.pos),
                        )
                    })?;
                    tokens.push(Token {
                        kind: TokKind::Int(val),
                        span: Span::new(line, col, self.base_offset + start, self.base_offset + self.pos),
                    });
                    continue;
                }
                while let Some(n) = self.peek() {
                    if n.is_ascii_digit() || n == b'_' {
                        self.bump();
                    } else {
                        break;
                    }
                }
                let mut is_float = false;
                if self.peek() == Some(b'.') && self.peek_at(1).map(|n| n.is_ascii_digit()).unwrap_or(false) {
                    is_float = true;
                    self.bump();
                    while let Some(n) = self.peek() {
                        if n.is_ascii_digit() || n == b'_' {
                            self.bump();
                        } else {
                            break;
                        }
                    }
                }
                if matches!(self.peek(), Some(b'e') | Some(b'E')) {
                    is_float = true;
                    self.bump();
                    if matches!(self.peek(), Some(b'+') | Some(b'-')) {
                        self.bump();
                    }
                    while let Some(n) = self.peek() {
                        if n.is_ascii_digit() || n == b'_' {
                            self.bump();
                        } else {
                            break;
                        }
                    }
                }
                let raw: String = std::str::from_utf8(&self.src[start..self.pos])
                    .unwrap()
                    .chars()
                    .filter(|ch| *ch != '_')
                    .collect();
                let span = Span::new(line, col, self.base_offset + start, self.base_offset + self.pos);
                if is_float {
                    let val: f64 = raw
                        .parse()
                        .map_err(|_| ("invalid float literal".to_string(), span.clone()))?;
                    tokens.push(Token {
                        kind: TokKind::Float(val),
                        span,
                    });
                } else {
                    let val: i64 = raw
                        .parse()
                        .map_err(|_| ("invalid integer literal".to_string(), span.clone()))?;
                    tokens.push(Token {
                        kind: TokKind::Int(val),
                        span,
                    });
                }
                continue;
            }
            if c == b'"' {
                self.bump();
                let mut raw = String::new();
                let mut interp_depth = 0usize;
                loop {
                    match self.peek() {
                        None => {
                            return Err((
                                "unterminated string literal".to_string(),
                                Span::new(line, col, self.base_offset + start, self.base_offset + self.pos),
                            ))
                        }
                        Some(b'"') => {
                            if interp_depth == 0 {
                                self.bump();
                                break;
                            }
                            // A string literal inside {interpolation}: copy it whole.
                            raw.push('"');
                            self.bump();
                            loop {
                                match self.peek() {
                                    None => {
                                        return Err((
                                            "unterminated string literal".to_string(),
                                            Span::new(line, col, self.base_offset + start, self.base_offset + self.pos),
                                        ))
                                    }
                                    Some(b'"') => {
                                        raw.push('"');
                                        self.bump();
                                        break;
                                    }
                                    Some(b'\\') => {
                                        raw.push('\\');
                                        self.bump();
                                        if let Some(n) = self.bump() {
                                            raw.push(n as char);
                                        }
                                    }
                                    Some(n) => {
                                        self.bump();
                                        raw.push(n as char);
                                    }
                                }
                            }
                        }
                        Some(b'\\') => {
                            raw.push('\\');
                            self.bump();
                            if let Some(n) = self.bump() {
                                raw.push(n as char);
                            }
                        }
                        Some(b'{') => {
                            interp_depth += 1;
                            raw.push('{');
                            self.bump();
                        }
                        Some(b'}') => {
                            if interp_depth > 0 {
                                interp_depth -= 1;
                            }
                            raw.push('}');
                            self.bump();
                        }
                        Some(n) => {
                            self.bump();
                            raw.push(n as char);
                        }
                    }
                }
                tokens.push(Token {
                    kind: TokKind::Str(raw),
                    span: Span::new(line, col, self.base_offset + start, self.base_offset + self.pos),
                });
                continue;
            }
            // punctuation, multi-character first
            let three: String = std::str::from_utf8(&self.src[self.pos..(self.pos + 3).min(self.src.len())])
                .unwrap_or("")
                .to_string();
            let two: String = std::str::from_utf8(&self.src[self.pos..(self.pos + 2).min(self.src.len())])
                .unwrap_or("")
                .to_string();
            let (punct, len) = if three.starts_with("..=") {
                ("..=".to_string(), 3)
            } else if [
                "=>", "?.", "??", "&&", "||", "==", "!=", "<=", ">=", "+=", "-=", "..", "->",
            ]
            .iter()
            .any(|p| *p == two)
            {
                (two.clone(), 2)
            } else if "+-*/%=<>!.,:;()[]{}|?@".contains(c as char) {
                ((c as char).to_string(), 1)
            } else {
                return Err((
                    format!("unexpected character `{}`", c as char),
                    Span::new(line, col, self.base_offset + start, self.base_offset + start + 1),
                ));
            };
            for _ in 0..len {
                self.bump();
            }
            match punct.as_str() {
                "(" | "[" => paren_depth += 1,
                ")" | "]" => paren_depth = paren_depth.saturating_sub(1),
                _ => {}
            }
            tokens.push(Token {
                kind: TokKind::Punct(punct),
                span: Span::new(line, col, self.base_offset + start, self.base_offset + self.pos),
            });
        }
        Ok(tokens)
    }

    fn next_nonblank_starts_dot(&self) -> bool {
        // look ahead from current pos (just after newline) skipping spaces/tabs/newlines/comments
        let mut i = self.pos;
        loop {
            match self.src.get(i) {
                Some(b' ') | Some(b'\t') | Some(b'\r') | Some(b'\n') => i += 1,
                Some(b'/') if self.src.get(i + 1) == Some(&b'/') => {
                    while let Some(c) = self.src.get(i) {
                        if *c == b'\n' {
                            break;
                        }
                        i += 1;
                    }
                }
                Some(b'.') if self.src.get(i + 1) != Some(&b'.') => return true,
                _ => return false,
            }
        }
    }
}

fn push_newline(tokens: &mut Vec<Token>, span: Span, _paren_depth: &mut usize) {
    if !matches!(tokens.last().map(|t| &t.kind), Some(TokKind::Newline)) {
        tokens.push(Token {
            kind: TokKind::Newline,
            span,
        });
    }
}

fn is_cont_punct(p: &str) -> bool {
    matches!(
        p,
        "+" | "-"
            | "*"
            | "/"
            | "%"
            | "="
            | "+="
            | "-="
            | "=="
            | "!="
            | "<"
            | "<="
            | ">"
            | ">="
            | "&&"
            | "||"
            | "??"
            | "|"
            | ".."
            | "..="
            | "=>"
            | ","
            | "("
            | "["
            | "{"
            | ":"
    )
}
