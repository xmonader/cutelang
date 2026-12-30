//! Recursive-descent parser. Errors stop the file: one syntax error per run.

use crate::ast::*;
use crate::diag::{Diagnostic, PResult};
use crate::lexer::{self, Lexer, Tok, Token};

/// Words that cannot name anything. `init`, `on`, `tree`, `prop` and the other
/// member introducers stay usable as names because Qt has `on`-like members.
const RESERVED: &[&str] = &[
    "fn", "let", "var", "if", "else", "for", "in", "while", "break", "continue", "return", "match", "struct", "enum",
    "class", "object", "import", "extern", "async", "await", "true", "false", "null", "self", "super",
];

pub struct Parser<'a> {
    src: &'a str,
    file: usize,
    tokens: Vec<Token>,
    pos: usize,
    /// Open expressions, blocks, types and patterns.
    depth: usize,
    mode: Mode,
    /// Inside a member of an interface.
    in_interface: bool,
}

/// Where `assert` is a statement. In a program it is one only where the same
/// words are a syntax error otherwise, so a function or variable called
/// `assert` keeps working.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// An app or library file, and a test file of a module that declares a
    /// function called `assert`.
    Program,
    /// A test file: `assert (a) == b` and `assert !done` are assertions.
    Test,
}

/// Deeper nesting is refused: every later pass is recursive, in `cutec` and in
/// the C++ compiler.
const MAX_DEPTH: usize = 200;
/// Longest chain such as `a + b + ...` or `a.b().c()...`, for the same reason.
const MAX_CHAIN: usize = 2000;

pub fn parse(src: &str, file: usize) -> PResult<Program> {
    parse_in(src, file, Mode::Program)
}

pub fn parse_in(src: &str, file: usize, mode: Mode) -> PResult<Program> {
    let tokens = Lexer::new(src, file).tokenize()?;
    let mut parser = Parser {
        src,
        file,
        tokens,
        pos: 0,
        depth: 0,
        mode,
        in_interface: false,
    };
    parser.program()
}

#[derive(Default)]
struct Modifiers {
    attrs: Vec<Attr>,
    is_extern: bool,
    is_private: bool,
    is_async: bool,
    is_override: bool,
    is_slot: bool,
}

impl<'a> Parser<'a> {
    // ----- token access -----

    fn tok(&self) -> &Tok {
        &self.tokens[self.pos].tok
    }

    fn peek(&self, n: usize) -> &Tok {
        &self.tokens[(self.pos + n).min(self.tokens.len() - 1)].tok
    }

    fn span(&self) -> Span {
        self.tokens[self.pos].span
    }

    fn prev_span(&self) -> Span {
        self.tokens[self.pos.saturating_sub(1)].span
    }

    fn bump(&mut self) -> Token {
        let t = self.tokens[self.pos].clone();
        if self.pos + 1 < self.tokens.len() {
            self.pos += 1;
        }
        t
    }

    fn at(&self, p: &str) -> bool {
        matches!(self.tok(), Tok::Punct(q) if *q == p)
    }

    fn at_word(&self, w: &str) -> bool {
        matches!(self.tok(), Tok::Ident(s) if s == w)
    }

    fn eat(&mut self, p: &str) -> bool {
        let hit = self.at(p);
        if hit {
            self.bump();
        }
        hit
    }

    fn eat_word(&mut self, w: &str) -> bool {
        let hit = self.at_word(w);
        if hit {
            self.bump();
        }
        hit
    }

    fn fail<T>(&self, wanted: &str) -> PResult<T> {
        Err(Diagnostic::new(
            format!("expected {wanted}, found {}", self.tok()),
            self.span(),
        ))
    }

    fn expect(&mut self, p: &str) -> PResult<Span> {
        if self.at(p) {
            Ok(self.bump().span)
        } else {
            self.fail(&format!("`{p}`"))
        }
    }

    fn name(&mut self, what: &str) -> PResult<Name> {
        match self.tok() {
            Tok::Ident(s) if s.starts_with("cute_") => Err(Diagnostic::new(
                "names starting with `cute_` are used by the generated C++",
                self.span(),
            )),
            Tok::Ident(s) if !RESERVED.contains(&s.as_str()) => {
                let text = s.clone();
                Ok(Name {
                    text,
                    span: self.bump().span,
                })
            }
            _ => self.fail(what),
        }
    }

    /// After `.` any word is a member name, `QDate.match` included.
    fn member_name(&mut self) -> PResult<Name> {
        match self.tok() {
            Tok::Ident(s) => {
                let text = s.clone();
                Ok(Name {
                    text,
                    span: self.bump().span,
                })
            }
            _ => self.fail("a member name"),
        }
    }

    fn dotted_name(&mut self, what: &str) -> PResult<Name> {
        let mut name = self.name(what)?;
        while self.eat(".") {
            let part = self.member_name()?;
            name.text = format!("{}.{}", name.text, part.text);
            name.span = name.span.to(part.span);
        }
        Ok(name)
    }

    fn skip_separators(&mut self) {
        while matches!(self.tok(), Tok::Newline) || self.at(";") {
            self.bump();
        }
    }

    fn end_of_statement(&mut self) -> PResult<()> {
        if matches!(self.tok(), Tok::Newline | Tok::Eof) || self.at(";") || self.at("}") {
            Ok(())
        } else {
            self.fail("end of statement")
        }
    }

    /// Comma-separated items up to `close`; a trailing comma is allowed.
    fn list<T>(&mut self, close: &str, mut item: impl FnMut(&mut Self) -> PResult<T>) -> PResult<Vec<T>> {
        let mut out = Vec::new();
        while !self.at(close) {
            out.push(item(self)?);
            if !self.eat(",") {
                break;
            }
        }
        self.expect(close)?;
        Ok(out)
    }

    // ----- declarations -----

    fn program(&mut self) -> PResult<Program> {
        let mut program = Program::default();
        self.skip_separators();
        while !matches!(self.tok(), Tok::Eof) {
            if self.eat_word("import") {
                program.imports.push(self.dotted_name("a module name")?);
                self.end_of_statement()?;
            } else {
                program.items.push(self.item()?);
            }
            self.skip_separators();
        }
        Ok(program)
    }

    fn attrs(&mut self) -> PResult<Vec<Attr>> {
        let mut attrs = Vec::new();
        while self.eat("@") {
            let name = self.member_name()?.text;
            let args = if self.eat("(") {
                self.list(")", |p| {
                    let label = if matches!(p.tok(), Tok::Ident(_)) && matches!(p.peek(1), Tok::Punct(":")) {
                        let label = p.member_name()?.text;
                        p.bump();
                        label
                    } else {
                        String::new()
                    };
                    match p.bump().tok {
                        Tok::Ident(s) | Tok::Str(s) => Ok((label, s)),
                        Tok::Int(v) => Ok((label, v.to_string())),
                        _ => {
                            p.pos -= 1;
                            p.fail("an attribute value")
                        }
                    }
                })?
            } else {
                Vec::new()
            };
            attrs.push(Attr { name, args });
            if matches!(self.tok(), Tok::Newline) {
                self.bump();
            }
        }
        Ok(attrs)
    }

    fn modifiers(&mut self) -> PResult<Modifiers> {
        let mut m = Modifiers {
            attrs: self.attrs()?,
            ..Modifiers::default()
        };
        loop {
            // `slot: Int` in a struct is a field named `slot`.
            if matches!(self.peek(1), Tok::Punct(_)) {
                return Ok(m);
            }
            let flag = match self.tok() {
                Tok::Ident(s) => match s.as_str() {
                    "extern" => &mut m.is_extern,
                    "private" => &mut m.is_private,
                    "async" => &mut m.is_async,
                    "override" => &mut m.is_override,
                    "slot" => &mut m.is_slot,
                    _ => return Ok(m),
                },
                _ => return Ok(m),
            };
            *flag = true;
            self.bump();
        }
    }

    fn item(&mut self) -> PResult<Item> {
        let m = self.modifiers()?;
        let kind = match self.tok() {
            Tok::Ident(s) => s.clone(),
            _ => return self.fail("a declaration"),
        };
        match kind.as_str() {
            "let" => self.constant(m),
            "var" => Err(Diagnostic::new(
                "a variable cannot be declared outside a function; a constant is `let name: T = value`",
                self.span(),
            )),
            "const" => Err(Diagnostic::new(
                "a constant is written `let name: T = value`",
                self.span(),
            )),
            "test" | "setup" | "cleanup" => self.test_item(&kind, m),
            "fn" => {
                if m.is_override || m.is_slot {
                    return self.fail("a declaration without `override` or `slot`");
                }
                self.bump();
                Ok(Item::Fn(self.function(m)?))
            }
            "struct" => self.type_decl(TypeKind::Struct, m).map(|t| Item::Type(Box::new(t))),
            "class" => self.type_decl(TypeKind::Class, m).map(|t| Item::Type(Box::new(t))),
            "object" => self.type_decl(TypeKind::Object, m).map(|t| Item::Type(Box::new(t))),
            "enum" => self.enum_decl(m).map(Item::Enum),
            "interface" => self.type_decl(TypeKind::Interface, m).map(|t| Item::Type(Box::new(t))),
            _ => self.fail("`fn`, `let`, `struct`, `class`, `object`, `interface`, `enum` or `import`"),
        }
    }

    /// `let name: T = value`.
    fn constant(&mut self, m: Modifiers) -> PResult<Item> {
        let start = self.bump().span;
        if m.is_extern || m.is_override || m.is_slot || m.is_async || !m.attrs.is_empty() {
            return Err(Diagnostic::new("a constant takes `private` and nothing else", start));
        }
        let name = self.name("a name")?;
        if !self.at(":") {
            let message = format!("a constant is declared with its type: `let {}: T = value`", name.text);
            return Err(Diagnostic::new(message, self.span()));
        }
        self.bump();
        let ty = self.type_ref()?;
        self.expect("=")?;
        let value = self.expr()?;
        self.end_of_statement()?;
        Ok(Item::Const(Box::new(ConstDecl {
            name,
            is_private: m.is_private,
            ty,
            value,
        })))
    }

    /// `test "name" { }`, `test fn`, `test async fn`, `setup { }`, `cleanup { }`.
    fn test_item(&mut self, word: &str, mut m: Modifiers) -> PResult<Item> {
        let start = self.bump().span;
        if m.is_extern || m.is_override || m.is_slot || m.is_private {
            return Err(Diagnostic::new(
                format!("`{word}` takes no `extern`, `override`, `slot` or `private`"),
                start,
            ));
        }
        if word == "test" && (self.at_word("fn") || self.at_word("async")) {
            m.is_async |= self.eat_word("async");
            if !self.eat_word("fn") {
                return self.fail("`fn`");
            }
            let mut f = self.function(m)?;
            f.is_test = true;
            return Ok(Item::Fn(f));
        }
        let kind = match word {
            "setup" => TestKind::Setup,
            "cleanup" => TestKind::Cleanup,
            _ => TestKind::Test,
        };
        let (name, span) = if kind == TestKind::Test {
            let at = self.span();
            if !matches!(self.tok(), Tok::Str(_)) {
                return self.fail("the name of the test in quotes, or `fn`");
            }
            self.bump();
            let mut name = String::new();
            for part in self.string_parts(at)? {
                match part {
                    StringPart::Lit(text) => name.push_str(&text),
                    StringPart::Expr(e) => {
                        return Err(Diagnostic::new("the name of a test cannot contain `{...}`", e.span))
                    }
                }
            }
            (name, start.to(at))
        } else {
            (word.to_string(), start)
        };
        if !self.at("{") {
            return self.fail("`{`");
        }
        Ok(Item::Test(Box::new(TestDecl {
            kind,
            name,
            is_async: m.is_async,
            attrs: m.attrs,
            body: self.block()?,
            span,
        })))
    }

    /// Whether the `assert` here is followed by a condition.
    fn starts_assertion(&self) -> bool {
        let next = &self.tokens[(self.pos + 1).min(self.tokens.len() - 1)];
        let apart = self.tokens[self.pos].span.end < next.span.start;
        match &next.tok {
            Tok::Ident(w) => w != "else",
            Tok::Int(_) | Tok::Float(_) | Tok::Str(_) => true,
            Tok::Punct("!") => apart,
            Tok::Punct("(" | "[" | "-" | "|" | "||") => self.mode == Mode::Test,
            _ => false,
        }
    }

    fn assertion(&mut self) -> PResult<StmtKind> {
        self.bump();
        let cond = self.expr()?;
        if let ExprKind::Call(callee, args) = &cond.kind {
            let is_stops = matches!(&callee.kind, ExprKind::Ident(n, _) if n == "stops");
            if is_stops && self.at("{") {
                let [Arg { name: None, value }] = args.as_slice() else {
                    return Err(Diagnostic::new("`stops` takes the text the program prints", cond.span));
                };
                let text = value.clone();
                return Ok(StmtKind::AssertStops {
                    text,
                    body: self.block()?,
                });
            }
        }
        let note = if self.eat(",") { Some(self.expr()?) } else { None };
        Ok(StmtKind::Assert { cond, note })
    }

    fn function(&mut self, m: Modifiers) -> PResult<FnDecl> {
        let name = self.member_name()?;
        let type_params = if self.eat("<") {
            self.list(">", Self::type_param)?
        } else {
            Vec::new()
        };
        let params = self.params()?;
        let ret = if self.eat("->") { Some(self.type_ref()?) } else { None };
        let body = if self.at("{") { Some(self.block()?) } else { None };
        let next = self.in_interface && ["fn", "signal", "prop"].iter().any(|w| self.at_word(w));
        if body.is_none() && !matches!(self.tok(), Tok::Newline | Tok::Eof) && !self.at("}") && !next {
            return self.fail("`{`");
        }
        Ok(FnDecl {
            name,
            is_async: m.is_async,
            is_override: m.is_override,
            is_slot: m.is_slot,
            is_private: m.is_private,
            is_test: false,
            attrs: m.attrs,
            type_params,
            params,
            ret,
            body,
        })
    }

    /// `Named`, or `Module.Named`.
    fn constraint(&mut self) -> PResult<Name> {
        let mut name = self.name("a constraint")?;
        if self.eat(".") {
            let rest = self.name("a constraint")?;
            name.text = format!("{}.{}", name.text, rest.text);
            name.span.end = rest.span.end;
        }
        Ok(name)
    }

    fn type_param(&mut self) -> PResult<TypeParam> {
        let name = self.name("a type parameter")?;
        let mut constraints = Vec::new();
        if self.eat(":") {
            constraints.push(self.constraint()?);
            while self.eat("+") {
                constraints.push(self.constraint()?);
            }
        }
        Ok(TypeParam { name, constraints })
    }

    fn params(&mut self) -> PResult<Vec<Param>> {
        self.expect("(")?;
        self.list(")", |p| {
            let attrs = p.attrs()?;
            let name = p.member_name()?;
            p.expect(":")?;
            let ty = p.type_ref()?;
            let default = if p.eat("=") { Some(p.expr()?) } else { None };
            Ok(Param {
                attrs,
                name,
                ty,
                default,
            })
        })
    }

    pub fn type_ref(&mut self) -> PResult<TypeRef> {
        let start = self.span();
        let kind = if self.eat_word("owned") {
            RefKind::Owned
        } else if self.eat_word("child") {
            RefKind::Child
        } else if self.eat_word("weak") {
            RefKind::Weak
        } else {
            RefKind::Plain
        };
        if self.at_word("async") && matches!(self.peek(1), Tok::Ident(w) if w == "fn") || self.at_word("fn") {
            return self.fn_type(kind, start);
        }
        let base = if self.eat("(") {
            let inner = self.nested(Self::type_ref)?;
            self.expect(")")?;
            if inner.kind != RefKind::Plain {
                return Err(Diagnostic::new(
                    "`owned`, `child` and `weak` go before the parentheses",
                    inner.span,
                ));
            }
            inner.base
        } else if self.eat("[") {
            let key = self.nested(Self::type_ref)?;
            if self.eat(":") {
                let value = self.nested(Self::type_ref)?;
                self.expect("]")?;
                TypeBase::Map(Box::new(key), Box::new(value))
            } else {
                self.expect("]")?;
                TypeBase::List(Box::new(key))
            }
        } else {
            let name = self.dotted_name("a type")?;
            let args = if self.eat("<") {
                self.list(">", |p| p.nested(Self::type_ref))?
            } else {
                Vec::new()
            };
            TypeBase::Named(name.text, args)
        };
        let mut ty = TypeRef {
            kind: RefKind::Plain,
            base,
            span: start.to(self.prev_span()),
        };
        if self.at("?") && matches!(ty.base, TypeBase::Optional(_)) {
            return Err(Diagnostic::new("a type can be nullable only once", self.span()));
        }
        if self.eat("?") {
            ty = TypeRef {
                kind: RefKind::Plain,
                base: TypeBase::Optional(Box::new(ty)),
                span: start.to(self.prev_span()),
            };
        }
        if self.at("??") || self.at("?") {
            return Err(Diagnostic::new("a type can be nullable only once", self.span()));
        }
        ty.kind = kind;
        Ok(ty)
    }

    /// `fn(A, B) -> R`. A `?` after the result belongs to the result, so a
    /// nullable function is written `(fn() -> R)?`.
    fn fn_type(&mut self, kind: RefKind, start: Span) -> PResult<TypeRef> {
        let is_async = self.eat_word("async");
        self.bump();
        self.expect("(")?;
        let params = self.list(")", |p| p.nested(Self::type_ref))?;
        let ret = if self.eat("->") {
            Some(Box::new(self.nested(Self::type_ref)?))
        } else {
            None
        };
        if self.at("??") {
            return Err(Diagnostic::new("a type can be nullable only once", self.span()));
        }
        if self.at("?") {
            return Err(Diagnostic::new(
                "put a function type in parentheses to make it nullable: `(fn())?`",
                self.span(),
            ));
        }
        Ok(TypeRef {
            kind,
            base: TypeBase::Fn { is_async, params, ret },
            span: start.to(self.prev_span()),
        })
    }

    fn enum_decl(&mut self, m: Modifiers) -> PResult<EnumDecl> {
        self.bump();
        let name = self.dotted_name("an enum name")?;
        self.expect("{")?;
        let mut cases = Vec::new();
        self.skip_separators();
        while !self.at("}") {
            if self.at_word("fn") && matches!(self.peek(1), Tok::Ident(_)) {
                return Err(Diagnostic::new(
                    "an `enum` has no methods: write a function that takes it, `fn name(value: E)`",
                    self.span(),
                ));
            }
            let name = self.member_name()?;
            let fields = if self.eat("(") {
                let mut index = 0;
                self.list(")", |p| {
                    index += 1;
                    // `Open(String)` leaves the field unnamed.
                    if matches!(p.peek(1), Tok::Punct(":")) {
                        let name = p.member_name()?;
                        p.bump();
                        Ok((name, p.type_ref()?))
                    } else {
                        let span = p.span();
                        let text = if index == 1 {
                            "value".to_string()
                        } else {
                            format!("value{index}")
                        };
                        Ok((Name { text, span }, p.type_ref()?))
                    }
                })?
            } else {
                Vec::new()
            };
            cases.push(EnumCase { name, fields });
            if !self.eat(",") && !matches!(self.tok(), Tok::Newline) && !self.at("}") {
                return self.fail("`,` or `}`");
            }
            self.skip_separators();
        }
        self.expect("}")?;
        Ok(EnumDecl {
            name,
            attrs: m.attrs,
            is_extern: m.is_extern,
            is_private: m.is_private,
            cases,
        })
    }

    fn type_decl(&mut self, kind: TypeKind, m: Modifiers) -> PResult<TypeDecl> {
        self.bump();
        let name = if m.is_extern {
            self.dotted_name("a type name")?
        } else {
            self.name("a type name")?
        };
        let interface = kind == TypeKind::Interface;
        if interface && m.is_extern {
            return Err(Diagnostic::new("an interface cannot be `extern`", name.span));
        }
        if interface && (self.at("<") || self.at(":")) {
            let message = if self.at("<") {
                "an interface cannot be generic"
            } else {
                "an interface cannot extend another"
            };
            return Err(Diagnostic::new(message, self.span()));
        }
        let type_params = if self.eat("<") {
            self.list(">", |p| {
                let name = p.name("a type parameter")?;
                if p.at(":") {
                    let message = "a class parameter cannot have a constraint: what its members do with it is \
                                   checked where an instance is made";
                    return Err(Diagnostic::new(message, p.span()));
                }
                Ok(name)
            })?
        } else {
            Vec::new()
        };
        let base = if self.eat(":") {
            Some(self.dotted_name("a base type")?)
        } else {
            None
        };
        let mut more = Vec::new();
        while base.is_some() && self.eat(",") {
            more.push(self.dotted_name("an interface")?);
        }
        let mut decl = TypeDecl {
            kind,
            name,
            attrs: m.attrs,
            is_extern: m.is_extern,
            is_private: m.is_private,
            type_params,
            base,
            more,
            fields: Vec::new(),
            methods: Vec::new(),
            signals: Vec::new(),
            inits: Vec::new(),
            deinit: None,
            handlers: Vec::new(),
            tree: None,
        };
        self.expect("{")?;
        self.skip_separators();
        while !self.at("}") {
            self.member(&mut decl)?;
            // Struct fields may share a line: `struct P { x: Int, y: Int }`, and
            // so may the members of an interface, which mostly have no body.
            let next = interface && ["fn", "signal", "prop"].iter().any(|w| self.at_word(w));
            if !(kind == TypeKind::Struct && self.eat(",") || next) {
                self.end_of_statement()?;
            }
            self.skip_separators();
        }
        self.expect("}")?;
        Ok(decl)
    }

    fn member(&mut self, decl: &mut TypeDecl) -> PResult<()> {
        let m = self.modifiers()?;
        let start = self.span();
        let is_object = decl.kind == TypeKind::Object;
        if decl.kind == TypeKind::Interface {
            return self.requirement(decl, m);
        }
        if self.at_word("fn") {
            self.bump();
            let f = self.function(m)?;
            if !is_object && (f.is_override || f.is_slot) {
                return Err(Diagnostic::new("only an `object` has overrides and slots", f.name.span));
            }
            decl.methods.push(f);
            return Ok(());
        }
        if m.is_async || m.is_override || m.is_slot || m.is_extern {
            return self.fail("`fn`");
        }
        if self.at_word("init") && matches!(self.peek(1), Tok::Punct("(")) {
            if decl.kind == TypeKind::Struct && !decl.is_extern {
                return Err(Diagnostic::new(
                    "a `struct` is built from its fields and has no `init`",
                    start,
                ));
            }
            self.bump();
            let params = self.params()?;
            let body = if self.at("{") { Some(self.block()?) } else { None };
            decl.inits.push(InitDecl {
                attrs: m.attrs,
                params,
                body,
                span: start,
            });
            return Ok(());
        }
        if self.at_word("deinit") && matches!(self.peek(1), Tok::Punct("{")) {
            self.bump();
            if decl.kind == TypeKind::Struct {
                return Err(Diagnostic::new("a `struct` has no `deinit`", start));
            }
            if decl.deinit.is_some() {
                return Err(Diagnostic::new("duplicate `deinit`", start));
            }
            decl.deinit = Some(self.block()?);
            return Ok(());
        }
        if is_object && self.at_word("signal") && matches!(self.peek(1), Tok::Ident(_)) {
            self.bump();
            let name = self.member_name()?;
            let params = self.params()?;
            decl.signals.push(SignalDecl {
                attrs: m.attrs,
                name,
                params,
            });
            return Ok(());
        }
        if is_object && self.at_word("on") {
            decl.handlers.push(self.handler()?);
            return Ok(());
        }
        if is_object && self.at_word("tree") && matches!(self.peek(1), Tok::Punct("{")) {
            self.bump();
            if decl.tree.is_some() {
                return Err(Diagnostic::new("an object can have only one `tree`", start));
            }
            let ty = Name {
                text: "self".into(),
                span: start,
            };
            decl.tree = Some(self.tree_body(ty, None)?);
            return Ok(());
        }
        decl.fields.push(self.field(decl.kind, m, decl.is_extern)?);
        Ok(())
    }

    /// A member of an interface: `fn`, `prop` or `signal`.
    fn requirement(&mut self, decl: &mut TypeDecl, m: Modifiers) -> PResult<()> {
        if m.is_override || m.is_slot || m.is_extern || m.is_private {
            return self.fail("a member of an interface, which takes no `override`, `slot`, `extern` or `private`");
        }
        if self.at_word("fn") {
            self.bump();
            let outer = std::mem::replace(&mut self.in_interface, true);
            let f = self.function(m);
            self.in_interface = outer;
            decl.methods.push(f?);
            return Ok(());
        }
        if m.is_async {
            return self.fail("`fn`");
        }
        if self.at_word("signal") {
            self.bump();
            let name = self.member_name()?;
            let params = self.params()?;
            decl.signals.push(SignalDecl {
                attrs: m.attrs,
                name,
                params,
            });
            return Ok(());
        }
        if self.at_word("prop") {
            self.bump();
            let name = self.member_name()?;
            self.expect(":")?;
            let ty = self.type_ref()?;
            if self.at("=") {
                return Err(Diagnostic::new("a `prop` of an interface has no value", self.span()));
            }
            decl.fields.push(FieldDecl {
                attrs: m.attrs,
                is_private: false,
                kind: FieldKind::Prop,
                name,
                ty,
                default: None,
            });
            return Ok(());
        }
        self.fail("`fn`, `prop` or `signal`")
    }

    fn field(&mut self, owner: TypeKind, m: Modifiers, is_extern: bool) -> PResult<FieldDecl> {
        // `owned var x: T` and `var x: owned T` mean the same.
        let mut ref_kind = RefKind::Plain;
        for (word, kind) in [
            ("owned", RefKind::Owned),
            ("child", RefKind::Child),
            ("weak", RefKind::Weak),
        ] {
            if ref_kind == RefKind::Plain && self.at_word(word) && matches!(self.peek(1), Tok::Ident(_)) {
                self.bump();
                ref_kind = kind;
            }
        }
        let kind = if (owner == TypeKind::Object || is_extern)
            && self.at_word("prop")
            && matches!(self.peek(1), Tok::Ident(_))
        {
            self.bump();
            FieldKind::Prop
        } else if self.eat_word("var") {
            FieldKind::Var
        } else if self.eat_word("let") {
            FieldKind::Let
        } else if owner == TypeKind::Struct {
            FieldKind::Var
        } else {
            return self.fail("a member declaration");
        };
        let name = if owner == TypeKind::Object || is_extern {
            self.member_name()?
        } else {
            self.name("a field name")?
        };
        if self.at("=") {
            let ty = match self.peek(1) {
                Tok::Int(_) => "Int",
                Tok::Float(_) => "Float",
                Tok::Str(_) => "String",
                Tok::Ident(w) if w == "true" || w == "false" => "Bool",
                _ => "Type",
            };
            let message = format!("a field is declared with its type: `{}: {ty} = ..`", name.text);
            return Err(Diagnostic::new(message, self.span()));
        }
        self.expect(":")?;
        let mut ty = self.type_ref()?;
        if ref_kind != RefKind::Plain {
            if ty.kind != RefKind::Plain {
                return Err(Diagnostic::new("ownership is written twice", ty.span));
            }
            ty.kind = ref_kind;
        }
        let default = if self.eat("=") { Some(self.expr()?) } else { None };
        Ok(FieldDecl {
            kind,
            is_private: m.is_private,
            attrs: m.attrs,
            name,
            ty,
            default,
        })
    }

    /// Whether `.` or `!` follows the parenthesis that closes the one here.
    fn group_is_followed_by_member(&self) -> bool {
        let mut depth = 0;
        for (n, token) in self.tokens[self.pos..].iter().enumerate() {
            match token.tok {
                Tok::Punct("(") => depth += 1,
                Tok::Punct(")") => {
                    depth -= 1;
                    if depth == 0 {
                        return matches!(self.peek(n + 1), Tok::Punct("." | "!"));
                    }
                }
                Tok::Eof => break,
                _ => {}
            }
        }
        false
    }

    fn handler(&mut self) -> PResult<Handler> {
        let start = self.bump().span;
        let mut sender: Option<Expr> = None;
        // `self.` before the path says that its first name is a field or a
        // method, also where a local has the same name.
        let own = if self.at_word("self") {
            let at = self.bump().span;
            self.expect(".")?;
            Some(at)
        } else {
            None
        };
        let mut part = self.member_name()?;
        loop {
            // `on view.selectionModel()!.currentRowChanged(a, b)`: parentheses
            // that a `.` or `!` follows are a call, not the parameters.
            let call = self.at("(") && self.group_is_followed_by_member();
            if !call && !self.at("!") && !self.at(".") {
                break;
            }
            let mut span = sender.as_ref().map_or(part.span, |s| s.span.to(part.span));
            let first = sender.is_none();
            let receiver = match sender.take() {
                Some(obj) => Some(obj),
                None => own.filter(|_| first).map(|at| {
                    span = at.to(span);
                    Expr {
                        kind: ExprKind::SelfExpr,
                        span: at,
                    }
                }),
            };
            let kind = match receiver {
                None => ExprKind::Ident(part.text.clone(), Vec::new()),
                Some(obj) => ExprKind::Member {
                    obj: Box::new(obj),
                    name: part,
                    optional: false,
                },
            };
            let mut object = Expr { kind, span };
            if call {
                self.expect("(")?;
                let args = self.list(")", Self::argument)?;
                span = span.to(self.prev_span());
                object = Expr {
                    kind: ExprKind::Call(Box::new(object), args),
                    span,
                };
            }
            let forced = self.eat("!");
            self.expect(".")?;
            if forced {
                object = Expr {
                    kind: ExprKind::Force(Box::new(object)),
                    span,
                };
            }
            sender = Some(object);
            part = self.member_name()?;
        }
        if self.at("[") {
            let name = &part.text;
            let message = format!(
                "`on` takes a path of names, as in `on button.clicked`; for a signal of an element, \
                 write `{name}[i].signal.connect(|| ...)` with the signal's name"
            );
            return Err(Diagnostic::new(message, self.span()));
        }
        let args = if self.eat("(") {
            self.list(")", |p| p.name("a parameter name"))?
        } else {
            Vec::new()
        };
        let context = if self.eat_word("in") {
            Some(self.postfix()?)
        } else {
            None
        };
        let span = start.to(self.prev_span());
        Ok(Handler {
            sender,
            signal: part,
            args,
            context,
            body: self.block()?,
            span,
        })
    }

    fn tree_body(&mut self, ty: Name, name: Option<Name>) -> PResult<TreeNode> {
        let mut node = TreeNode {
            ty,
            name,
            bindings: Vec::new(),
            handlers: Vec::new(),
            children: Vec::new(),
        };
        self.expect("{")?;
        self.skip_separators();
        while !self.at("}") {
            if matches!(self.peek(1), Tok::Punct(":")) {
                let prop = self.member_name()?;
                self.bump();
                node.bindings.push((prop, self.expr()?));
            } else if self.at_word("on") {
                node.handlers.push(self.handler()?);
            } else {
                let ty = self.dotted_name("a property, a handler or a child object")?;
                let name = if self.eat_word("as") {
                    Some(self.name("a name for the child")?)
                } else {
                    None
                };
                node.children.push(self.nested(|p| p.tree_body(ty, name))?);
            }
            self.end_of_statement()?;
            self.skip_separators();
        }
        self.expect("}")?;
        Ok(node)
    }

    // ----- statements -----

    fn block(&mut self) -> PResult<Block> {
        let open = self.expect("{")?;
        let mut stmts = Vec::new();
        self.skip_separators();
        while !self.at("}") {
            stmts.push(self.nested(Self::stmt)?);
            self.end_of_statement()?;
            self.skip_separators();
        }
        let close = self.expect("}")?;
        Ok(Block {
            stmts,
            span: open.to(close),
        })
    }

    /// `while c { }`, or `while let x = e { }`, which is
    /// `while true { if let x = e { } else { break } }`.
    fn while_loop(&mut self) -> PResult<StmtKind> {
        self.bump();
        if !self.eat_word("let") {
            return Ok(StmtKind::While {
                cond: self.expr()?,
                body: self.block()?,
            });
        }
        let name = self.let_name("while let")?;
        self.expect("=")?;
        let value = self.binary(0)?;
        let span = value.span;
        let then = self.block()?;
        let block = |kind, span| Block {
            stmts: vec![Stmt { kind, span }],
            span,
        };
        let step = Expr {
            span: span.to(then.span),
            kind: ExprKind::If {
                cond: Box::new(Cond::Let(name, value)),
                then,
                otherwise: Some(Box::new(Expr {
                    kind: ExprKind::Block(block(StmtKind::Break, span)),
                    span,
                })),
            },
        };
        Ok(StmtKind::While {
            cond: Expr {
                kind: ExprKind::Bool(true),
                span,
            },
            body: block(StmtKind::Expr(step), span),
        })
    }

    fn stmt(&mut self) -> PResult<Stmt> {
        let start = self.span();
        let word = match self.tok() {
            Tok::Ident(s) => s.clone(),
            _ => String::new(),
        };
        let kind = match word.as_str() {
            "let" | "var" => {
                self.bump();
                let name = self.name("a variable name")?;
                let ty = if self.eat(":") { Some(self.type_ref()?) } else { None };
                self.expect("=")?;
                StmtKind::Let {
                    mutable: word == "var",
                    name,
                    ty,
                    init: self.expr()?,
                }
            }
            "return" => {
                self.bump();
                let done = matches!(self.tok(), Tok::Newline | Tok::Eof) || self.at("}") || self.at(";");
                StmtKind::Return(if done { None } else { Some(self.expr()?) })
            }
            "break" => {
                self.bump();
                StmtKind::Break
            }
            "continue" => {
                self.bump();
                StmtKind::Continue
            }
            "for" => {
                self.bump();
                let var = self.name("a loop variable")?;
                if !self.eat_word("in") {
                    return self.fail("`in`");
                }
                StmtKind::For {
                    var,
                    iter: self.expr()?,
                    body: self.block()?,
                }
            }
            "while" => self.while_loop()?,
            "on" if matches!(self.peek(1), Tok::Ident(_)) => StmtKind::On(self.handler()?),
            "assert" if self.starts_assertion() => self.assertion()?,
            _ => {
                let expr = self.expr()?;
                match self.tok() {
                    Tok::Punct(op @ ("=" | "+=" | "-=" | "*=" | "/=")) => {
                        let op = *op;
                        self.bump();
                        StmtKind::Assign {
                            target: expr,
                            op,
                            value: self.expr()?,
                        }
                    }
                    _ => StmtKind::Expr(expr),
                }
            }
        };
        Ok(Stmt {
            kind,
            span: start.to(self.prev_span()),
        })
    }

    // ----- expressions -----

    fn nested<T>(&mut self, parse: impl FnOnce(&mut Self) -> PResult<T>) -> PResult<T> {
        if self.depth >= MAX_DEPTH {
            return Err(Diagnostic::new("this is nested too deeply", self.span()));
        }
        self.depth += 1;
        let result = parse(self);
        self.depth -= 1;
        result
    }

    fn check_chain(&self, length: usize) -> PResult<()> {
        if length > MAX_CHAIN {
            return Err(Diagnostic::new("this expression is too long; split it", self.span()));
        }
        Ok(())
    }

    pub fn expr(&mut self) -> PResult<Expr> {
        let expr = self.nested(|p| p.binary(0))?;
        if self.eat_word("else") {
            let block = self.block()?;
            let span = expr.span.to(block.span);
            return Ok(Expr {
                kind: ExprKind::Else(Box::new(expr), block),
                span,
            });
        }
        Ok(expr)
    }

    fn binary_op(&self) -> Option<(u8, &'static str)> {
        let Tok::Punct(p) = self.tok() else { return None };
        let level = match *p {
            "|" | "&" => 0,
            "??" => 1,
            "||" => 2,
            "&&" => 3,
            "==" | "!=" => 4,
            "<" | "<=" | ">" | ">=" => 5,
            ".." | "..=" => 6,
            "+" | "-" => 7,
            "*" | "/" | "%" => 8,
            _ => return None,
        };
        Some((level, p))
    }

    fn binary(&mut self, min: u8) -> PResult<Expr> {
        let mut lhs = self.unary()?;
        let mut length = 0;
        while let Some((level, op)) = self.binary_op().filter(|(level, _)| *level >= min) {
            self.bump();
            length += 1;
            self.check_chain(length)?;
            let rhs = self.binary(level + 1)?;
            let span = lhs.span.to(rhs.span);
            let (l, r) = (Box::new(lhs), Box::new(rhs));
            let kind = match op {
                ".." | "..=" => ExprKind::Range {
                    lo: l,
                    hi: r,
                    inclusive: op == "..=",
                },
                "??" => ExprKind::Coalesce(l, r),
                _ => ExprKind::Binary(op, l, r),
            };
            lhs = Expr { kind, span };
        }
        Ok(lhs)
    }

    /// `background` starts a job when what follows on the line is what a call
    /// starts with. Anywhere else it is an ordinary name.
    fn at_background(&self) -> bool {
        if !self.at_word("background") || !matches!(self.peek(1), Tok::Ident(_)) {
            return false;
        }
        let next = &self.tokens[self.pos + 1].span;
        !self.src[self.span().end..next.start].contains('\n')
    }

    fn unary(&mut self) -> PResult<Expr> {
        let start = self.span();
        let wrap: fn(Box<Expr>) -> ExprKind = if self.eat_word("await") {
            ExprKind::Await
        } else if self.at_background() {
            self.bump();
            ExprKind::Background
        } else if self.eat("-") {
            ExprKind::Neg
        } else if self.eat("!") {
            ExprKind::Not
        } else {
            return self.postfix();
        };
        let inner = self.nested(Self::unary)?;
        let span = start.to(inner.span);
        Ok(Expr {
            kind: wrap(Box::new(inner)),
            span,
        })
    }

    /// One argument of a call: `value` or `name: value`.
    fn argument(&mut self) -> PResult<Arg> {
        let name = if matches!(self.tok(), Tok::Ident(_)) && matches!(self.peek(1), Tok::Punct(":")) {
            let name = self.member_name()?;
            self.bump();
            Some(name)
        } else {
            None
        };
        Ok(Arg {
            name,
            value: self.expr()?,
        })
    }

    fn postfix(&mut self) -> PResult<Expr> {
        let mut expr = self.primary()?;
        for length in 0.. {
            self.check_chain(length)?;
            let start = expr.span;
            let kind = if self.at(".") || self.at("?.") {
                let optional = self.at("?.");
                self.bump();
                let name = self.member_name()?;
                // `Models.Box<Int>()`: a generic class named with its module.
                let module = match &expr.kind {
                    ExprKind::Ident(m, targs)
                        if targs.is_empty() && m.starts_with(|c: char| c.is_ascii_uppercase()) =>
                    {
                        Some(m.clone())
                    }
                    _ => None,
                };
                // `w.findChild<QPushButton>("ok")` is the call, cast to the class.
                if name.text == "findChild" {
                    let types = self.call_type_args(&name.text);
                    if !types.is_empty() {
                        expr = self.find_child(expr, name, optional, types, start)?;
                        continue;
                    }
                }
                let type_args = module
                    .as_ref()
                    .filter(|_| !optional)
                    .map(|_| self.call_type_args(&name.text));
                match (module, type_args) {
                    (Some(module), Some(args)) if !args.is_empty() => {
                        ExprKind::Ident(format!("{module}.{}", name.text), args)
                    }
                    _ => ExprKind::Member {
                        obj: Box::new(expr),
                        name,
                        optional,
                    },
                }
            } else if self.eat("(") {
                let args = self.list(")", Self::argument)?;
                ExprKind::Call(Box::new(expr), args)
            } else if self.eat("[") {
                let index = self.expr()?;
                self.expect("]")?;
                ExprKind::Index(Box::new(expr), Box::new(index))
            } else if self.eat("?") {
                ExprKind::Try(Box::new(expr))
            } else if self.eat("!") {
                ExprKind::Force(Box::new(expr))
            } else if self.at_word("as") && matches!(self.peek(1), Tok::Punct("?")) {
                self.bump();
                self.bump();
                let ty = self.type_ref()?;
                if matches!(ty.base, TypeBase::Optional(_)) || ty.kind != RefKind::Plain {
                    return Err(Diagnostic::new("`as?` takes the class alone, and gives `T?`", ty.span));
                }
                // What follows the class is not part of it: `(x as? T)?.f()`.
                let span = start.to(self.prev_span());
                return Ok(Expr {
                    kind: ExprKind::Cast(Box::new(expr), ty),
                    span,
                });
            } else {
                return Ok(expr);
            };
            expr = Expr {
                kind,
                span: start.to(self.prev_span()),
            };
        }
        Ok(expr)
    }

    fn find_child(
        &mut self,
        parent: Expr,
        name: Name,
        optional: bool,
        mut types: Vec<TypeRef>,
        start: Span,
    ) -> PResult<Expr> {
        let ty = types.remove(0);
        if !types.is_empty() || matches!(ty.base, TypeBase::Optional(_)) || ty.kind != RefKind::Plain {
            let message = "`findChild` takes the class alone, and gives `T?`";
            return Err(Diagnostic::new(message, ty.span));
        }
        let at = name.span;
        self.expect("(")?;
        let args = self.list(")", Self::argument)?;
        let callee = Expr {
            kind: ExprKind::Member {
                obj: Box::new(parent),
                name: Name {
                    text: FIND_CHILD.into(),
                    span: at,
                },
                optional,
            },
            span: start.to(at),
        };
        let call = Expr {
            kind: ExprKind::Call(Box::new(callee), args),
            span: start.to(self.prev_span()),
        };
        Ok(Expr {
            kind: ExprKind::Cast(Box::new(call), ty),
            span: start.to(self.prev_span()),
        })
    }

    /// `Stack<Int>(...)`: only a type argument list directly followed by `(`.
    /// Before the name of a function, `<` must also sit on the name, so that
    /// `a < b` stays a comparison.
    fn call_type_args(&mut self, name: &str) -> Vec<TypeRef> {
        let joined = self.prev_span().end == self.span().start;
        if !self.at("<") || !joined && !name.starts_with(|c: char| c.is_ascii_uppercase()) {
            return Vec::new();
        }
        let start = self.pos;
        self.bump();
        if let Ok(args) = self.list(">", Self::type_ref) {
            if self.at("(") {
                return args;
            }
        }
        self.pos = start;
        Vec::new()
    }

    fn primary(&mut self) -> PResult<Expr> {
        let start = self.span();
        let kind = match self.tok().clone() {
            Tok::Int(v) => {
                self.bump();
                ExprKind::Int(v)
            }
            Tok::Float(v) => {
                self.bump();
                ExprKind::Float(v)
            }
            Tok::Str(_) => {
                self.bump();
                ExprKind::Str(self.string_parts(start)?)
            }
            Tok::Ident(word) => match word.as_str() {
                "true" | "false" => {
                    self.bump();
                    ExprKind::Bool(word == "true")
                }
                "null" => {
                    self.bump();
                    ExprKind::Null
                }
                "self" => {
                    self.bump();
                    ExprKind::SelfExpr
                }
                "super" => {
                    self.bump();
                    if !self.at(".") {
                        return self.fail("`.` after `super`");
                    }
                    ExprKind::Super
                }
                "if" => self.if_expr()?,
                "match" => self.match_expr()?,
                _ => {
                    let name = self.name("an expression")?;
                    let args = self.call_type_args(&name.text);
                    ExprKind::Ident(name.text, args)
                }
            },
            Tok::Punct("(") => {
                self.bump();
                let mut inner = self.expr()?;
                self.expect(")")?;
                inner.span = start.to(self.prev_span());
                return Ok(inner);
            }
            Tok::Punct("[") => self.array_or_map()?,
            Tok::Punct("|" | "||") => self.closure()?,
            Tok::Punct("{") => ExprKind::Block(self.block()?),
            _ => return self.fail("an expression"),
        };
        Ok(Expr {
            kind,
            span: start.to(self.prev_span()),
        })
    }

    /// The name after `if let`, which is not a pattern.
    fn let_name(&mut self, form: &str) -> PResult<Name> {
        let name = self.name("a variable name")?;
        if self.at("(") || self.at(".") {
            return Err(Diagnostic::new(
                format!("`{form}` takes a name for a value that is not null, as in `{form} x = maybe`; use `match` to take a `Result` or an `enum` apart"),
                name.span,
            ));
        }
        Ok(name)
    }

    fn if_expr(&mut self) -> PResult<ExprKind> {
        self.bump();
        let cond = if self.eat_word("let") {
            let name = self.let_name("if let")?;
            self.expect("=")?;
            Cond::Let(name, self.binary(0)?)
        } else {
            Cond::Expr(self.binary(0)?)
        };
        let then = self.block()?;
        // `else` may start the line after the closing brace.
        if matches!(self.tok(), Tok::Newline) && matches!(self.peek(1), Tok::Ident(w) if w == "else") {
            self.bump();
        }
        let otherwise = if self.eat_word("else") {
            let start = self.span();
            let kind = if self.at_word("if") {
                self.if_expr()?
            } else {
                ExprKind::Block(self.block()?)
            };
            Some(Box::new(Expr {
                kind,
                span: start.to(self.prev_span()),
            }))
        } else {
            None
        };
        Ok(ExprKind::If {
            cond: Box::new(cond),
            then,
            otherwise,
        })
    }

    fn match_expr(&mut self) -> PResult<ExprKind> {
        self.bump();
        let scrutinee = self.binary(0)?;
        self.expect("{")?;
        let mut arms = Vec::new();
        self.skip_separators();
        while !self.at("}") {
            let pattern = self.pattern()?;
            self.expect("=>")?;
            // `return`, `break` and assignments are allowed as arm bodies.
            let stmt = self.stmt()?;
            let span = stmt.span;
            let body = match stmt.kind {
                StmtKind::Expr(e) => e,
                _ => Expr {
                    kind: ExprKind::Block(Block {
                        stmts: vec![stmt],
                        span,
                    }),
                    span,
                },
            };
            arms.push(MatchArm { pattern, body });
            if !self.eat(",") {
                self.end_of_statement()?;
            }
            self.skip_separators();
        }
        self.expect("}")?;
        Ok(ExprKind::Match(Box::new(scrutinee), arms))
    }

    fn pattern(&mut self) -> PResult<Pattern> {
        let start = self.span();
        let negative = self.eat("-");
        let sign = if negative { -1 } else { 1 };
        let kind = match self.tok().clone() {
            Tok::Int(v) => {
                self.bump();
                PatternKind::Int(v.wrapping_mul(sign))
            }
            Tok::Float(v) => {
                self.bump();
                PatternKind::Float(sign as f64 * v)
            }
            _ if negative => return self.fail("a number"),
            Tok::Str(_) => {
                self.bump();
                match self.string_parts(start)?.as_slice() {
                    [] => PatternKind::Str(String::new()),
                    [StringPart::Lit(s)] => PatternKind::Str(s.clone()),
                    _ => return Err(Diagnostic::new("a pattern cannot interpolate", start)),
                }
            }
            Tok::Ident(w) if w == "_" => {
                self.bump();
                PatternKind::Wildcard
            }
            Tok::Ident(w) if w == "null" => {
                self.bump();
                PatternKind::Null
            }
            Tok::Ident(w) if w == "true" || w == "false" => {
                self.bump();
                PatternKind::Bool(w == "true")
            }
            Tok::Ident(_) => {
                let name = self.dotted_name("a pattern")?;
                let args = if self.eat("(") {
                    Some(self.list(")", |p| p.nested(Self::pattern))?)
                } else {
                    None
                };
                PatternKind::Path(name.text.split('.').map(str::to_string).collect(), args)
            }
            _ => return self.fail("a pattern"),
        };
        Ok(Pattern {
            kind,
            span: start.to(self.prev_span()),
        })
    }

    fn array_or_map(&mut self) -> PResult<ExprKind> {
        self.bump();
        if self.eat(":") {
            self.expect("]")?;
            return Ok(ExprKind::Map(Vec::new()));
        }
        if self.eat("]") {
            return Ok(ExprKind::Array(Vec::new()));
        }
        let first = self.expr()?;
        if self.eat(":") {
            let mut entries = vec![(first, self.expr()?)];
            if self.eat(",") {
                entries.extend(self.list("]", |p| {
                    let key = p.expr()?;
                    p.expect(":")?;
                    Ok((key, p.expr()?))
                })?);
            } else {
                self.expect("]")?;
            }
            return Ok(ExprKind::Map(entries));
        }
        let mut items = vec![first];
        if self.eat(",") {
            items.extend(self.list("]", Self::expr)?);
        } else {
            self.expect("]")?;
        }
        Ok(ExprKind::Array(items))
    }

    fn closure(&mut self) -> PResult<ExprKind> {
        let params = if self.eat("||") {
            Vec::new()
        } else {
            self.bump();
            self.list("|", |p| {
                let name = p.name("a parameter name")?;
                let ty = if p.eat(":") { Some(p.type_ref()?) } else { None };
                Ok((name, ty))
            })?
        };
        // A body that is an assignment, as in `|x| total += x`, is a statement.
        let start = self.span();
        let stmt = self.stmt()?;
        let body = match stmt.kind {
            StmtKind::Expr(e) => e,
            _ => Expr {
                span: stmt.span,
                kind: ExprKind::Block(Block {
                    span: start.to(stmt.span),
                    stmts: vec![stmt],
                }),
            },
        };
        Ok(ExprKind::Closure(params, Box::new(body)))
    }

    // ----- strings -----

    /// Decodes the literal whose token covers `span`, quotes included.
    fn string_parts(&self, span: Span) -> PResult<Vec<StringPart>> {
        let text = &self.src[span.start..span.end];
        let raw = text.starts_with('r');
        let body = &text[usize::from(raw)..];
        let long = body.len() >= 6 && body.starts_with("\"\"\"");
        let quotes = if long { 3 } else { 1 };
        let (from, to) = (span.start + usize::from(raw) + quotes, span.end - quotes);
        let inside = &self.src[from..to];
        let lines = if long && (inside.starts_with('\n') || inside.starts_with("\r\n")) {
            self.indented_lines(from, to)?
        } else {
            vec![(from, to)]
        };
        let mut parts = Vec::new();
        let mut lit = String::new();
        for (i, (from, to)) in lines.into_iter().enumerate() {
            if i > 0 {
                lit.push('\n');
            }
            if raw {
                lit.push_str(&self.src[from..to]);
            } else {
                self.escaped(from, to, &mut parts, &mut lit)?;
            }
        }
        if !lit.is_empty() {
            parts.push(StringPart::Lit(lit));
        }
        Ok(parts)
    }

    /// The text of each line of a string between `"""` that are on lines of
    /// their own, without the indentation of the closing one.
    fn indented_lines(&self, from: usize, to: usize) -> PResult<Vec<(usize, usize)>> {
        let blank = |c: char| c == ' ' || c == '\t';
        let inside = &self.src[from..to];
        let last = inside.rfind('\n').unwrap_or(0) + 1;
        let indent = &inside[last..];
        let at = |start: usize, len: usize| Span {
            file: self.file,
            start,
            end: start + len,
        };
        if !indent.chars().all(blank) {
            let message = "the closing `\"\"\"` of a string over several lines starts its own line";
            return Err(Diagnostic::new(message, at(to, 3)));
        }
        let mut lines = Vec::new();
        let mut start = from;
        // The first piece is the rest of the opening line, the last the indentation.
        for (i, line) in inside[..last - 1].split('\n').enumerate() {
            let next = start + line.len() + 1;
            let line = line.strip_suffix('\r').unwrap_or(line);
            if i > 0 {
                match line.strip_prefix(indent) {
                    Some(rest) => {
                        let begin = start + line.len() - rest.len();
                        lines.push((begin, begin + rest.len()));
                    }
                    None if line.chars().all(blank) => lines.push((start, start)),
                    None => {
                        let message = "this line is indented less than the closing `\"\"\"`";
                        return Err(Diagnostic::new(message, at(start, line.len())));
                    }
                }
            }
            start = next;
        }
        Ok(lines)
    }

    /// Escapes and interpolations of the text from `pos` to `end`.
    fn escaped(&self, mut pos: usize, end: usize, parts: &mut Vec<StringPart>, lit: &mut String) -> PResult<()> {
        while pos < end {
            let c = self.src[pos..].chars().next().unwrap_or('\0');
            let at = |len: usize| Span {
                file: self.file,
                start: pos,
                end: pos + len,
            };
            if c == '{' {
                if !lit.is_empty() {
                    parts.push(StringPart::Lit(std::mem::take(lit)));
                }
                let (expr, next) = self.interpolation(pos, end)?;
                parts.push(StringPart::Expr(expr));
                pos = next;
                continue;
            }
            if c == '}' {
                return Err(Diagnostic::new("write a literal `}` as `\\}`", at(1)));
            }
            if c != '\\' {
                lit.push(c);
                pos += c.len_utf8();
                continue;
            }
            let escape = self.src[pos + 1..].chars().next().unwrap_or('\0');
            if escape == 'u' {
                let digits = self.src[pos + 2..end].strip_prefix('{').and_then(|r| r.split_once('}'));
                let decoded = digits.and_then(|(hex, _)| Some((u32::from_str_radix(hex, 16).ok()?, hex.len())));
                match decoded.and_then(|(code, len)| Some((char::from_u32(code)?, len))) {
                    Some((ch, len)) => {
                        lit.push(ch);
                        pos += len + 4;
                    }
                    None => return Err(Diagnostic::new("invalid `\\u{...}` escape", at(2))),
                }
                continue;
            }
            lit.push(match escape {
                'n' => '\n',
                't' => '\t',
                'r' => '\r',
                '0' => '\0',
                '\\' | '"' | '{' | '}' => escape,
                _ => return Err(Diagnostic::new(format!("unknown escape `\\{escape}`"), at(2))),
            });
            pos += 2;
        }
        Ok(())
    }

    /// Parses `{expr}` starting at `open`; returns the offset after `}`.
    fn interpolation(&self, open: usize, end: usize) -> PResult<(Expr, usize)> {
        let whole = Span {
            file: self.file,
            start: open,
            end,
        };
        let mut depth = 0;
        let mut in_string = false;
        let mut close = None;
        let mut chars = self.src[open..end].char_indices();
        while let Some((i, c)) = chars.next() {
            match c {
                '\\' => {
                    chars.next();
                }
                '"' => in_string = !in_string,
                '{' if !in_string => depth += 1,
                '}' if !in_string => {
                    depth -= 1;
                    if depth == 0 {
                        close = Some(open + i);
                        break;
                    }
                }
                _ => {}
            }
        }
        let Some(close) = close else {
            return Err(Diagnostic::new(lexer::OPEN_BRACE, whole));
        };
        // `"{\"x\"}"` is meant as text, and does not lex as an expression.
        let tokens = Lexer::range(self.src, self.file, open + 1, close)
            .tokenize()
            .map_err(|d| match d.message.ends_with("`\\`") {
                true => Diagnostic::new(lexer::OPEN_BRACE, d.span),
                false => d,
            })?;
        let mut sub = Parser {
            src: self.src,
            file: self.file,
            tokens,
            pos: 0,
            mode: self.mode,
            depth: self.depth + 1,
            in_interface: false,
        };
        // `"{}"` and `"{x: 1}"` are meant as text too.
        let expr = sub.expr().and_then(|expr| match sub.tok() {
            Tok::Eof => Ok(expr),
            _ => sub.fail("`}`"),
        });
        let expr = expr.map_err(|d| {
            let message = format!("{}; `{{` starts an interpolation, write `\\{{` for a brace", d.message);
            Diagnostic::new(message, d.span)
        })?;
        Ok((expr, close + 1))
    }
}
