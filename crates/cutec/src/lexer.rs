use crate::ast::Span;
use crate::diag::{Diagnostic, PResult};

#[derive(Clone, Debug, PartialEq)]
pub enum Tok {
    Ident(String),
    Int(i64),
    Float(f64),
    /// Raw text between the quotes; escapes and interpolation are decoded by
    /// the parser, which needs the source offsets.
    Str(String),
    Punct(&'static str),
    Newline,
    Eof,
}

impl std::fmt::Display for Tok {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Tok::Ident(s) => write!(f, "`{s}`"),
            Tok::Int(v) => write!(f, "`{v}`"),
            Tok::Float(v) => write!(f, "`{v}`"),
            Tok::Str(_) => write!(f, "string literal"),
            Tok::Punct(p) => write!(f, "`{p}`"),
            Tok::Newline => write!(f, "end of line"),
            Tok::Eof => write!(f, "end of file"),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Token {
    pub tok: Tok,
    pub span: Span,
}

/// Longest first, so a prefix never wins over a longer operator.
const PUNCTS: &[&str] = &[
    "..=", "=>", "?.", "??", "&&", "||", "==", "!=", "<=", ">=", "+=", "-=", "*=", "/=", "..", "->", "+", "-", "*",
    "/", "%", "=", "<", ">", "!", ".", ",", ":", ";", "(", ")", "[", "]", "{", "}", "|", "&", "?", "@",
];

/// Tokens after which a newline does not end the statement.
/// A `{` in a string that no `}` closes, or whose text does not lex.
pub const OPEN_BRACE: &str = "`{` in a string starts an interpolation; write `\\{` (and `\\}`) for a brace";

const CONTINUES: &[&str] = &[
    "+", "-", "*", "/", "%", "=", "+=", "-=", "*=", "/=", "==", "!=", "<", "<=", ">=", "&&", "||", "??", "|", "&",
    "..", "..=", "=>", "->", ",", "(", "[", "{", ":", ".", "?.",
];

pub struct Lexer<'a> {
    src: &'a str,
    file: usize,
    pos: usize,
    end: usize,
    /// Source ranges of comments, kept for the formatter.
    pub comments: Vec<Span>,
}

impl<'a> Lexer<'a> {
    pub fn new(src: &'a str, file: usize) -> Lexer<'a> {
        // Some editors start a file with a byte order mark.
        let start = if src.starts_with('\u{feff}') { 3 } else { 0 };
        Lexer::range(src, file, start, src.len())
    }

    /// Lexes `src[start..end]` with offsets relative to the whole file.
    pub fn range(src: &'a str, file: usize, start: usize, end: usize) -> Lexer<'a> {
        Lexer {
            src,
            file,
            pos: start,
            end,
            comments: Vec::new(),
        }
    }

    fn rest(&self) -> &'a str {
        &self.src[self.pos..self.end]
    }

    fn peek(&self) -> Option<char> {
        self.rest().chars().next()
    }

    fn span(&self, start: usize) -> Span {
        Span {
            file: self.file,
            start,
            end: self.pos,
        }
    }

    fn take_while(&mut self, pred: impl Fn(char) -> bool) -> &'a str {
        let start = self.pos;
        while self.peek().is_some_and(&pred) {
            self.pos += self.peek().map_or(0, char::len_utf8);
        }
        &self.src[start..self.pos]
    }

    pub fn tokenize(&mut self) -> PResult<Vec<Token>> {
        let mut out: Vec<Token> = Vec::new();
        // Newlines are separators only directly inside `{}` or at top level.
        let mut brackets: Vec<char> = Vec::new();
        loop {
            self.take_while(|c| c == ' ' || c == '\t' || c == '\r');
            let start = self.pos;
            let Some(c) = self.peek() else {
                out.push(Token {
                    tok: Tok::Eof,
                    span: self.span(start),
                });
                return Ok(out);
            };
            let newline_counts = !matches!(brackets.last(), Some('(' | '['));
            if c == '\n' {
                self.pos += 1;
                if newline_counts && self.newline_ends_statement(out.last()) {
                    out.push(Token {
                        tok: Tok::Newline,
                        span: self.span(start),
                    });
                }
                continue;
            }
            if self.rest().starts_with("//") {
                self.take_while(|c| c != '\n');
                self.comments.push(self.span(start));
                continue;
            }
            if self.rest().starts_with("/*") {
                self.block_comment(start)?;
                self.comments.push(self.span(start));
                if newline_counts && self.src[start..self.pos].contains('\n') && self.newline_ends_statement(out.last())
                {
                    out.push(Token {
                        tok: Tok::Newline,
                        span: self.span(start),
                    });
                }
                continue;
            }
            let tok = if self.rest().starts_with("r\"") {
                self.pos += 1;
                self.quoted(start, true)?
            } else if c.is_ascii_alphabetic() || c == '_' {
                Tok::Ident(self.take_while(|c| c.is_ascii_alphanumeric() || c == '_').to_string())
            } else if c.is_ascii_digit() {
                self.number(start)?
            } else if c == '"' {
                self.quoted(start, false)?
            } else if let Some(p) = PUNCTS.iter().find(|p| self.rest().starts_with(**p)) {
                self.pos += p.len();
                match *p {
                    "(" | "[" | "{" => brackets.push(c),
                    ")" | "]" | "}" => {
                        brackets.pop();
                    }
                    _ => {}
                }
                Tok::Punct(p)
            } else {
                self.pos += c.len_utf8();
                let message = match c {
                    '\'' => "Cute has no character literals: write a string, `\"a\"`, or `QChar(97, 0)` for a `QChar`"
                        .into(),
                    _ => format!("unexpected character `{c}`"),
                };
                return Err(Diagnostic::new(message, self.span(start)));
            };
            out.push(Token {
                tok,
                span: self.span(start),
            });
        }
    }

    fn newline_ends_statement(&self, last: Option<&Token>) -> bool {
        match last.map(|t| &t.tok) {
            None | Some(Tok::Newline) => return false,
            Some(Tok::Punct(p)) if CONTINUES.contains(p) => return false,
            // `a >` continues; the `>` closing `Set<Int>` does not.
            Some(Tok::Punct(">")) if last.is_some_and(|t| self.src[..t.span.start].ends_with(' ')) => return false,
            _ => {}
        }
        // A next line starting with `.` or `?.` continues this one, comments aside.
        let mut rest = self.rest();
        loop {
            rest = rest.trim_start();
            if !rest.starts_with("//") {
                break;
            }
            rest = rest.find('\n').map_or("", |i| &rest[i..]);
        }
        let continues = rest.starts_with("?.")
            || rest.starts_with('.') && !rest.starts_with("..")
            || rest.starts_with("&&")
            || rest.starts_with("??")
            || rest.starts_with("||") && last.is_some_and(|t| self.indented_past(rest, t.span.end));
        !continues
    }

    /// `||` also starts a closure without parameters, which can be the value of
    /// a block. It continues the line before only when it is indented further
    /// than the line that the expression began on.
    fn indented_past(&self, rest: &str, before: usize) -> bool {
        let indent = |line: &str| line.len() - line.trim_start().len();
        let here = self.end - rest.len();
        let own = &self.src[self.src[..here].rfind('\n').map_or(0, |i| i + 1)..];
        let mut lines = self.src[..before].rsplit('\n');
        // Lines that continue it themselves are not where it began.
        let began = lines.find(|l| !(l.trim_start().starts_with("||") || l.trim_start().starts_with("&&")));
        began.is_some_and(|began| indent(own) > indent(began))
    }

    fn block_comment(&mut self, start: usize) -> PResult<()> {
        let mut depth = 0;
        loop {
            if self.rest().starts_with("/*") {
                depth += 1;
                self.pos += 2;
            } else if self.rest().starts_with("*/") {
                depth -= 1;
                self.pos += 2;
                if depth == 0 {
                    return Ok(());
                }
            } else if let Some(c) = self.peek() {
                self.pos += c.len_utf8();
            } else {
                self.pos = start + 2;
                return Err(Diagnostic::new("unterminated block comment", self.span(start)));
            }
        }
    }

    fn number(&mut self, start: usize) -> PResult<Tok> {
        let digits = |c: char| c.is_ascii_digit() || c == '_';
        if self.rest().starts_with("0x") || self.rest().starts_with("0X") {
            self.pos += 2;
            let text = self.take_while(|c| c.is_ascii_hexdigit() || c == '_').replace('_', "");
            return i64::from_str_radix(&text, 16)
                .map(Tok::Int)
                .map_err(|_| Diagnostic::new("hexadecimal literal does not fit in `Int`", self.span(start)));
        }
        self.take_while(digits);
        let mut is_float = false;
        if self.rest().starts_with('.') && self.rest()[1..].starts_with(|c: char| c.is_ascii_digit()) {
            is_float = true;
            self.pos += 1;
            self.take_while(digits);
        }
        let exponent = self.rest().strip_prefix(['e', 'E']);
        if exponent.is_some_and(|r| {
            r.trim_start_matches(['+', '-'])
                .starts_with(|c: char| c.is_ascii_digit())
        }) {
            is_float = true;
            self.pos += 1;
            if self.rest().starts_with(['+', '-']) {
                self.pos += 1;
            }
            self.take_while(digits);
        }
        if self.peek().is_some_and(|c| c.is_ascii_alphabetic()) {
            return Err(Diagnostic::new("invalid number", self.span(start)));
        }
        let text = self.src[start..self.pos].replace('_', "");
        if is_float {
            match text.parse::<f64>() {
                Ok(v) if v.is_finite() => Ok(Tok::Float(v)),
                _ => Err(Diagnostic::new("number does not fit in `Float`", self.span(start))),
            }
        } else {
            // One more than the largest `Int` is only valid after a minus sign;
            // it wraps to the smallest one, which the parser's users check.
            text.parse::<u64>()
                .ok()
                .filter(|v| *v <= 1 << 63)
                .map(|v| Tok::Int(v as i64))
                .ok_or_else(|| Diagnostic::new("number does not fit in `Int`", self.span(start)))
        }
    }

    /// Finds the closing quote, skipping string literals nested in `{...}`.
    /// A string from its first quote; `start` is that of the `r` of a raw one.
    fn quoted(&mut self, start: usize, raw: bool) -> PResult<Tok> {
        if self.rest().starts_with("\"\"\"") {
            self.long_string(start, raw)
        } else if raw {
            self.pos += 1;
            let text = self.take_while(|c| c != '"' && c != '\n');
            let text = text.to_string();
            if self.peek() != Some('"') {
                return Err(Diagnostic::new("unterminated string literal", self.span(start)));
            }
            self.pos += 1;
            Ok(Tok::Str(text))
        } else {
            self.string(start)
        }
    }

    /// `"""..."""`: may contain quotes, and lines when the opening quotes end
    /// theirs. A raw one has no escapes and no interpolation.
    fn long_string(&mut self, start: usize, raw: bool) -> PResult<Tok> {
        self.pos += 3;
        let from = self.pos;
        let lines = self.rest().starts_with('\n') || self.rest().starts_with("\r\n");
        let mut depth = 0usize;
        loop {
            // In `""""` the first quote is text.
            if depth == 0 && self.rest().starts_with("\"\"\"") && !self.rest().starts_with("\"\"\"\"") {
                let text = self.src[from..self.pos].to_string();
                self.pos += 3;
                return Ok(Tok::Str(text));
            }
            let Some(c) = self.peek().filter(|c| lines || *c != '\n') else {
                let message = match (lines, self.peek()) {
                    (false, Some(_)) => "a string over several lines starts a new line after its opening `\"\"\"`",
                    _ if depth > 0 => OPEN_BRACE,
                    _ => "unterminated string literal",
                };
                return Err(Diagnostic::new(message, self.span(start)));
            };
            match c {
                '\\' if !raw => {
                    self.pos += 1;
                    if self.rest().starts_with("u{") {
                        self.take_while(|c| c != '}' && c != '"' && c != '\n');
                    }
                }
                '{' if !raw => depth += 1,
                '}' if !raw => depth = depth.saturating_sub(1),
                '"' if depth > 0 => {
                    self.inner_string()?;
                    continue;
                }
                _ => {}
            }
            self.pos += self.peek().map_or(0, char::len_utf8);
        }
    }

    /// A string inside `{...}` of another, which starts at the quote here.
    fn inner_string(&mut self) -> PResult<()> {
        let quote = self.pos;
        let before = &self.src[..quote];
        let raw = before
            .strip_suffix('r')
            .is_some_and(|b| !b.ends_with(|c: char| c.is_alphanumeric() || c == '_'));
        self.quoted(quote - usize::from(raw), raw).map(|_| ())
    }

    fn string(&mut self, start: usize) -> PResult<Tok> {
        self.pos += 1;
        let mut depth = 0usize;
        loop {
            let Some(c) = self.peek().filter(|c| *c != '\n') else {
                let message = if depth > 0 {
                    OPEN_BRACE
                } else {
                    "unterminated string literal"
                };
                return Err(Diagnostic::new(message, self.span(start)));
            };
            match c {
                '"' if depth == 0 => {
                    let raw = self.src[start + 1..self.pos].to_string();
                    self.pos += 1;
                    return Ok(Tok::Str(raw));
                }
                '"' => {
                    if self.inner_string().is_err() {
                        return Err(Diagnostic::new(OPEN_BRACE, self.span(start)));
                    }
                    continue;
                }
                '\\' => {
                    self.pos += 1;
                    if self.rest().starts_with("u{") {
                        self.take_while(|c| c != '}' && c != '"' && c != '\n');
                    }
                }
                '{' => depth += 1,
                '}' => depth = depth.saturating_sub(1),
                _ => {}
            }
            self.pos += self.peek().map_or(0, char::len_utf8);
        }
    }
}
