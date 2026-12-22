use crate::ast::*;
use crate::lexer::{Lexer, TokKind, Token};

pub type PResult<T> = Result<T, (String, Span)>;

pub struct Parser {
    tokens: Vec<Token>,
    pos: usize,
}

impl Parser {
    pub fn new(src: &str) -> PResult<Parser> {
        let mut lex = Lexer::new(src);
        let tokens = lex.tokenize()?;
        Ok(Parser { tokens, pos: 0 })
    }

    fn new_tokens(tokens: Vec<Token>) -> Parser {
        Parser { tokens, pos: 0 }
    }

    fn cur(&self) -> &Token {
        &self.tokens[self.pos.min(self.tokens.len() - 1)]
    }
    fn peek_at(&self, n: usize) -> &Token {
        &self.tokens[(self.pos + n).min(self.tokens.len() - 1)]
    }
    fn advance(&mut self) -> Token {
        let t = self.cur().clone();
        if self.pos < self.tokens.len() - 1 {
            self.pos += 1;
        }
        t
    }
    fn at_eof(&self) -> bool {
        matches!(self.cur().kind, TokKind::Eof)
    }
    fn at_newline(&self) -> bool {
        matches!(self.cur().kind, TokKind::Newline)
    }
    fn at_punct(&self, s: &str) -> bool {
        matches!(&self.cur().kind, TokKind::Punct(p) if p == s)
    }
    fn at_ident(&self, s: &str) -> bool {
        matches!(&self.cur().kind, TokKind::Ident(name) if name == s)
    }
    fn peek_ident(&self, n: usize, s: &str) -> bool {
        matches!(&self.peek_at(n).kind, TokKind::Ident(name) if name == s)
    }
    fn peek_punct(&self, n: usize, s: &str) -> bool {
        matches!(&self.peek_at(n).kind, TokKind::Punct(p) if p == s)
    }
    fn eat_punct(&mut self, s: &str) -> bool {
        if self.at_punct(s) {
            self.advance();
            true
        } else {
            false
        }
    }
    fn eat_ident(&mut self, s: &str) -> bool {
        if self.at_ident(s) {
            self.advance();
            true
        } else {
            false
        }
    }
    fn expect_punct(&mut self, s: &str) -> PResult<Token> {
        if self.at_punct(s) {
            Ok(self.advance())
        } else {
            Err((
                format!("expected `{}`, found {:?}", s, self.cur().kind),
                self.cur().span.clone(),
            ))
        }
    }
    fn expect_ident(&mut self) -> PResult<(String, Span)> {
        match self.cur().kind.clone() {
            TokKind::Ident(name) => {
                let span = self.advance().span;
                Ok((name, span))
            }
            _ => Err((
                format!("expected identifier, found {:?}", self.cur().kind),
                self.cur().span.clone(),
            )),
        }
    }
    fn expect_ident_word(&mut self, s: &str) -> PResult<Token> {
        if self.at_ident(s) {
            Ok(self.advance())
        } else {
            Err((
                format!("expected `{}`, found {:?}", s, self.cur().kind),
                self.cur().span.clone(),
            ))
        }
    }
    fn skip_newlines(&mut self) {
        while self.at_newline() {
            self.advance();
        }
    }
    fn skip_seps(&mut self) {
        while self.at_newline() || self.at_punct(";") || self.at_punct(",") {
            self.advance();
        }
    }
    fn check_terminator(&mut self) -> PResult<()> {
        if self.at_newline() || self.at_punct(";") || self.at_punct("}") || self.at_eof() {
            Ok(())
        } else {
            Err((
                format!("unexpected token {:?}", self.cur().kind),
                self.cur().span.clone(),
            ))
        }
    }

    pub fn parse_program(&mut self) -> PResult<Program> {
        let mut imports = Vec::new();
        let mut items = Vec::new();
        self.skip_newlines();
        while !self.at_eof() {
            if self.eat_ident("import") {
                let mut path = String::new();
                let (first, _) = self.expect_ident()?;
                path.push_str(&first);
                while self.eat_punct(".") {
                    let (seg, _) = self.expect_ident()?;
                    path.push('.');
                    path.push_str(&seg);
                }
                imports.push(path);
                self.skip_newlines();
                continue;
            }
            let attrs = self.parse_attrs()?;
            self.skip_newlines();
            let is_extern = self.eat_ident("extern");
            let is_async = self.eat_ident("async");
            let mut is_override = false;
            let mut is_slot = false;
            if self.eat_ident("private") {
                // visibility marker accepted
            }
            loop {
                if self.eat_ident("override") {
                    is_override = true;
                } else if self.eat_ident("slot") {
                    is_slot = true;
                } else {
                    break;
                }
            }
            if self.eat_ident("fn") {
                let f = self.parse_fn_rest(attrs, is_async, is_override, is_slot)?;
                items.push(Item::Fn(f));
            } else if self.eat_ident("struct") {
                let s = self.parse_struct(attrs, is_extern)?;
                items.push(Item::Struct(s));
            } else if self.eat_ident("class") {
                let s = self.parse_struct(attrs, is_extern)?;
                items.push(Item::Struct(s));
            } else if self.eat_ident("enum") {
                let e = self.parse_enum(attrs, is_extern)?;
                items.push(Item::Enum(e));
            } else if self.eat_ident("object") {
                let o = self.parse_object(attrs, is_extern)?;
                items.push(Item::Object(o));
            } else {
                return Err((
                    format!("unexpected top-level token {:?}", self.cur().kind),
                    self.cur().span.clone(),
                ));
            }
            self.skip_newlines();
        }
        Ok(Program { imports, items })
    }

    fn parse_attrs(&mut self) -> PResult<Vec<Attr>> {
        let mut attrs = Vec::new();
        while self.at_punct("@") {
            let at = self.advance();
            let (name, _) = self.expect_ident()?;
            let mut args = Vec::new();
            if self.eat_punct("(") {
                while !self.at_punct(")") {
                    if self.at_eof() {
                        return Err(("unterminated attribute".to_string(), at.span.clone()));
                    }
                    if let TokKind::Ident(n) = self.cur().kind.clone() {
                        if self.peek_punct(1, ":") {
                            self.advance();
                            self.advance();
                            let v = self.parse_attr_value()?;
                            args.push(AttrArg {
                                name: Some(n),
                                value: v,
                            });
                            if !self.eat_punct(",") {
                                break;
                            }
                            continue;
                        }
                    }
                    let v = self.parse_attr_value()?;
                    args.push(AttrArg { name: None, value: v });
                    if !self.eat_punct(",") {
                        break;
                    }
                }
                self.expect_punct(")")?;
            }
            attrs.push(Attr {
                name,
                args,
                span: at.span,
            });
        }
        Ok(attrs)
    }

    fn parse_attr_value(&mut self) -> PResult<String> {
        match self.cur().kind.clone() {
            TokKind::Ident(s) => {
                self.advance();
                Ok(s)
            }
            TokKind::Str(s) => {
                self.advance();
                Ok(s)
            }
            TokKind::Int(v) => {
                self.advance();
                Ok(v.to_string())
            }
            TokKind::Punct(p) if p == "-" => {
                self.advance();
                if let TokKind::Int(v) = self.cur().kind.clone() {
                    self.advance();
                    Ok(format!("-{}", v))
                } else {
                    Err(("expected value after `-`".to_string(), self.cur().span.clone()))
                }
            }
            _ => Err((
                format!("invalid attribute value {:?}", self.cur().kind),
                self.cur().span.clone(),
            )),
        }
    }

    fn parse_type_params(&mut self) -> PResult<Vec<String>> {
        let mut params = Vec::new();
        if self.eat_punct("<") {
            loop {
                if self.eat_punct(">") {
                    break;
                }
                let (name, _) = self.expect_ident()?;
                params.push(name);
                if self.eat_punct(",") {
                    continue;
                }
                self.expect_punct(">")?;
                break;
            }
        }
        Ok(params)
    }

    fn parse_fn_rest(&mut self, attrs: Vec<Attr>, is_async: bool, is_override: bool, is_slot: bool) -> PResult<FnDecl> {
        let (name, span) = self.expect_ident()?;
        let _ = self.parse_type_params()?;
        let params = self.parse_params()?;
        let ret = if self.eat_punct("->") {
            Some(self.parse_type()?)
        } else {
            None
        };
        let body = if self.at_punct("{") {
            Some(self.parse_block()?)
        } else {
            None
        };
        Ok(FnDecl {
            name,
            is_async,
            is_override,
            is_slot,
            attrs,
            params,
            ret,
            body,
            span,
        })
    }

    fn parse_params(&mut self) -> PResult<Vec<Param>> {
        self.expect_punct("(")?;
        let mut params = Vec::new();
        while !self.at_punct(")") {
            if self.at_eof() {
                return Err(("unterminated parameter list".to_string(), self.cur().span.clone()));
            }
            let attrs = self.parse_attrs()?;
            let (name, span) = self.expect_ident()?;
            self.expect_punct(":")?;
            let ty = self.parse_type()?;
            let default = if self.eat_punct("=") {
                Some(self.parse_expr()?)
            } else {
                None
            };
            params.push(Param {
                attrs,
                name,
                ty,
                default,
                span,
            });
            if !self.eat_punct(",") {
                break;
            }
        }
        self.expect_punct(")")?;
        Ok(params)
    }

    pub fn parse_type(&mut self) -> PResult<TypeRef> {
        let span = self.cur().span.clone();
        let mut kind = RefKind::Plain;
        if self.eat_ident("owned") {
            kind = RefKind::Owned;
        } else if self.eat_ident("child") {
            kind = RefKind::Child;
        } else if self.eat_ident("weak") {
            kind = RefKind::Weak;
        }
        let mut base = self.parse_type_base()?;
        while self.eat_punct("?") {
            base = TypeBase::Optional(Box::new(TypeRef {
                kind: RefKind::Plain,
                base,
                span: span.clone(),
            }));
        }
        Ok(TypeRef { kind, base, span })
    }

    fn parse_type_base(&mut self) -> PResult<TypeBase> {
        if self.at_punct("[") {
            self.advance();
            let inner = self.parse_type()?;
            if self.eat_punct(":") {
                let val = self.parse_type()?;
                self.expect_punct("]")?;
                return Ok(TypeBase::Map(Box::new(inner), Box::new(val)));
            }
            self.expect_punct("]")?;
            return Ok(TypeBase::List(Box::new(inner)));
        }
        let (mut name, _) = self.expect_ident()?;
        while self.eat_punct(".") {
            let (seg, _) = self.expect_ident()?;
            name.push('.');
            name.push_str(&seg);
        }
        if self.at_punct("<") {
            self.advance();
            let mut args = Vec::new();
            while !self.at_punct(">") {
                args.push(self.parse_type()?);
                if !self.eat_punct(",") {
                    break;
                }
            }
            self.expect_punct(">")?;
            if name == "Set" && args.len() == 1 {
                return Ok(TypeBase::Set(Box::new(args.remove(0))));
            }
            if name == "Result" && args.len() == 2 {
                let first = args.remove(0);
                let second = args.remove(0);
                return Ok(TypeBase::Result(Box::new(first), Box::new(second)));
            }
            return Ok(TypeBase::Named { name, args });
        }
        Ok(TypeBase::Named { name, args: Vec::new() })
    }

    fn parse_struct(&mut self, attrs: Vec<Attr>, is_extern: bool) -> PResult<StructDecl> {
        let (name, span) = self.expect_ident()?;
        let type_params = self.parse_type_params()?;
        self.expect_punct("{")?;
        let mut fields = Vec::new();
        let mut methods = Vec::new();
        self.skip_newlines();
        while !self.at_punct("}") {
            if self.at_eof() {
                return Err(("unterminated struct".to_string(), span.clone()));
            }
            let member_attrs = self.parse_attrs()?;
            if self.eat_ident("private") {}
            if self.at_ident("init") {
                let span = self.advance().span;
                let params = self.parse_params()?;
                if self.at_punct("{") {
                    let _ = self.parse_block()?;
                }
                methods.push(FnDecl {
                    name: "__init__".to_string(),
                    is_async: false,
                    is_override: false,
                    is_slot: false,
                    attrs: member_attrs,
                    params,
                    ret: None,
                    body: None,
                    span,
                });
            } else if self.eat_ident("fn") {
                methods.push(self.parse_fn_rest(member_attrs, false, false, false)?);
            } else {
                let (fname, fspan) = self.expect_ident()?;
                self.expect_punct(":")?;
                let ty = self.parse_type()?;
                let default = if self.eat_punct("=") {
                    Some(self.parse_expr()?)
                } else {
                    None
                };
                fields.push(FieldDecl {
                    attrs: member_attrs,
                    kind: RefKind::Plain,
                    mutable: true,
                    name: fname,
                    ty,
                    default,
                    span: fspan,
                });
                self.check_terminator()?;
            }
            self.skip_seps();
        }
        self.expect_punct("}")?;
        Ok(StructDecl {
            name,
            attrs,
            is_extern,
            type_params,
            fields,
            methods,
            span,
        })
    }

    fn parse_enum(&mut self, attrs: Vec<Attr>, is_extern: bool) -> PResult<EnumDecl> {
        let (mut name, span) = self.expect_ident()?;
        while self.eat_punct(".") {
            let (seg, _) = self.expect_ident()?;
            name.push('.');
            name.push_str(&seg);
        }
        let _ = self.parse_type_params()?;
        self.expect_punct("{")?;
        let mut cases = Vec::new();
        self.skip_seps();
        while !self.at_punct("}") {
            if self.at_eof() {
                return Err(("unterminated enum".to_string(), span.clone()));
            }
            let (cname, cspan) = self.expect_ident()?;
            let mut fields = Vec::new();
            if self.eat_punct("(") {
                while !self.at_punct(")") {
                    let (fname, _) = self.expect_ident()?;
                    self.expect_punct(":")?;
                    let fty = self.parse_type()?;
                    fields.push((fname, fty));
                    if !self.eat_punct(",") {
                        break;
                    }
                }
                self.expect_punct(")")?;
            }
            cases.push(EnumCase {
                name: cname,
                fields,
                span: cspan,
            });
            self.skip_seps();
        }
        self.expect_punct("}")?;
        Ok(EnumDecl {
            name,
            attrs,
            is_extern,
            cases,
            span,
        })
    }

    fn parse_object(&mut self, attrs: Vec<Attr>, is_extern: bool) -> PResult<ObjectDecl> {
        let (name, span) = self.expect_ident()?;
        let type_params = self.parse_type_params()?;
        let base = if self.eat_punct(":") {
            let (mut base, _) = self.expect_ident()?;
            while self.eat_punct(".") {
                let (seg, _) = self.expect_ident()?;
                base.push('.');
                base.push_str(&seg);
            }
            Some(base)
        } else {
            None
        };
        self.expect_punct("{")?;
        let mut members = Vec::new();
        self.skip_seps();
        while !self.at_punct("}") {
            if self.at_eof() {
                return Err(("unterminated object".to_string(), span.clone()));
            }
            let attrs_m = self.parse_attrs()?;
            if self.eat_ident("private") {}
            if self.eat_ident("prop") {
                let (pname, pspan) = self.expect_ident()?;
                self.expect_punct(":")?;
                let ty = self.parse_type()?;
                let default = if self.eat_punct("=") {
                    Some(self.parse_expr()?)
                } else {
                    None
                };
                members.push(ObjectMember::Prop {
                    name: pname,
                    ty,
                    default,
                    attrs: attrs_m,
                    span: pspan,
                });
                self.check_terminator()?;
                self.skip_seps();
                continue;
            }
            if self.at_ident("var")
                || self.at_ident("let")
                || self.at_ident("owned")
                || self.at_ident("child")
                || self.at_ident("weak")
            {
                let mut kind = RefKind::Plain;
                if self.eat_ident("owned") {
                    kind = RefKind::Owned;
                } else if self.eat_ident("child") {
                    kind = RefKind::Child;
                } else if self.eat_ident("weak") {
                    kind = RefKind::Weak;
                }
                let mutable = if self.eat_ident("var") {
                    true
                } else if self.eat_ident("let") {
                    false
                } else {
                    true
                };
                let (fname, fspan) = self.expect_ident()?;
                self.expect_punct(":")?;
                let mut ty = self.parse_type()?;
                if kind != RefKind::Plain {
                    ty.kind = kind.clone();
                }
                let default = if self.eat_punct("=") {
                    Some(self.parse_expr()?)
                } else {
                    None
                };
                members.push(ObjectMember::Field {
                    name: fname,
                    ty,
                    default,
                    kind,
                    attrs: attrs_m,
                    span: fspan,
                });
                let _ = mutable;
                self.check_terminator()?;
                self.skip_seps();
                continue;
            }
            if self.eat_ident("signal") {
                let (sname, sspan) = self.expect_ident()?;
                let params = self.parse_params()?;
                members.push(ObjectMember::Signal {
                    name: sname,
                    params,
                    span: sspan,
                });
                self.skip_seps();
                continue;
            }
            if self.eat_ident("init") {
                let _span = self.cur().span.clone();
                let params = self.parse_params()?;
                let body = if self.at_punct("{") {
                    self.parse_block()?
                } else {
                    Block {
                        stmts: Vec::new(),
                        span: _span.clone(),
                    }
                };
                members.push(ObjectMember::Init {
                    params,
                    body,
                    span: _span,
                });
                self.skip_seps();
                continue;
            }
            if self.eat_ident("deinit") {
                let _span = self.cur().span.clone();
                let body = self.parse_block()?;
                members.push(ObjectMember::Deinit { body, span: _span });
                self.skip_seps();
                continue;
            }
            if self.at_ident("on") {
                let h = self.parse_on()?;
                members.push(h);
                self.skip_seps();
                continue;
            }
            if self.eat_ident("tree") {
                let _span = self.cur().span.clone();
                let children = self.parse_tree_body()?;
                members.push(ObjectMember::Tree { children, span: _span });
                self.skip_seps();
                continue;
            }
            let mut is_override = false;
            let mut is_slot = false;
            let is_async = self.eat_ident("async");
            loop {
                if self.eat_ident("override") {
                    is_override = true;
                } else if self.eat_ident("slot") {
                    is_slot = true;
                } else {
                    break;
                }
            }
            if self.eat_ident("fn") {
                let f = self.parse_fn_rest(attrs_m, is_async, is_override, is_slot)?;
                members.push(ObjectMember::Method(f));
                self.skip_seps();
                continue;
            }
            return Err((
                format!("unexpected object member {:?}", self.cur().kind),
                self.cur().span.clone(),
            ));
        }
        self.expect_punct("}")?;
        Ok(ObjectDecl {
            name,
            attrs,
            is_extern,
            type_params,
            base,
            members,
            span,
        })
    }

    fn parse_on(&mut self) -> PResult<ObjectMember> {
        let on = self.expect_ident_word("on")?;
        let (target, _) = self.parse_target_path()?;
        let args = self.parse_optional_handler_args()?;
        let context = if self.eat_ident("in") {
            Some(self.parse_expr()?)
        } else {
            None
        };
        let body = self.parse_block()?;
        Ok(ObjectMember::On {
            target,
            args,
            context,
            body,
            span: on.span,
        })
    }

    fn parse_target_path(&mut self) -> PResult<(Vec<String>, Span)> {
        let (first, span) = self.expect_ident()?;
        let mut path = vec![first];
        while self.eat_punct(".") {
            let (seg, _) = self.expect_ident()?;
            path.push(seg);
        }
        Ok((path, span))
    }

    fn parse_optional_handler_args(&mut self) -> PResult<Option<Vec<String>>> {
        if self.eat_punct("(") {
            let mut names = Vec::new();
            while !self.at_punct(")") {
                let (n, _) = self.expect_ident()?;
                names.push(n);
                if !self.eat_punct(",") {
                    break;
                }
            }
            self.expect_punct(")")?;
            Ok(Some(names))
        } else {
            Ok(None)
        }
    }

    fn parse_tree_body(&mut self) -> PResult<Vec<TreeChild>> {
        self.expect_punct("{")?;
        let mut children = Vec::new();
        self.skip_seps();
        while !self.at_punct("}") {
            if self.at_eof() {
                return Err(("unterminated tree block".to_string(), self.cur().span.clone()));
            }
            if self.at_ident("on") {
                // handlers must be attached to a child entry; parse and treat as error here
                return Err(("handler outside a child entry".to_string(), self.cur().span.clone()));
            }
            // binding: ident ':' expr
            if matches!(self.cur().kind, TokKind::Ident(_)) && self.peek_punct(1, ":") {
                let (prop, pspan) = self.expect_ident()?;
                self.advance(); // :
                let expr = self.parse_expr()?;
                // bindings at tree root are attached to root; store in a pseudo marker? not needed in examples
                return Err((format!("binding `{}` at tree root is not supported", prop), pspan));
            }
            let child = self.parse_tree_child()?;
            children.push(child);
            self.skip_seps();
        }
        self.expect_punct("}")?;
        Ok(children)
    }

    fn parse_tree_child(&mut self) -> PResult<TreeChild> {
        let (mut ty, span) = self.expect_ident()?;
        while self.eat_punct(".") {
            let (seg, _) = self.expect_ident()?;
            ty.push('.');
            ty.push_str(&seg);
        }
        let name = if self.eat_ident("as") {
            let (n, _) = self.expect_ident()?;
            Some(n)
        } else {
            None
        };
        self.expect_punct("{")?;
        let mut entries = Vec::new();
        self.skip_seps();
        while !self.at_punct("}") {
            if self.at_eof() {
                return Err(("unterminated tree child".to_string(), span.clone()));
            }
            if self.eat_ident("on") {
                let (target, _) = self.parse_target_path()?;
                let args = self.parse_optional_handler_args()?;
                let body = self.parse_block()?;
                entries.push(TreeEntry::Handler {
                    target,
                    args,
                    body,
                    span: span.clone(),
                });
                self.skip_seps();
                continue;
            }
            // Binding or nested child
            if matches!(self.cur().kind, TokKind::Ident(_)) && self.peek_punct(1, ":") {
                let (prop, pspan) = self.expect_ident()?;
                self.advance();
                let expr = self.parse_expr()?;
                entries.push(TreeEntry::Binding {
                    prop,
                    expr,
                    span: pspan,
                });
                self.skip_seps();
                continue;
            }
            let child = self.parse_tree_child()?;
            entries.push(TreeEntry::Child(child));
            self.skip_seps();
        }
        self.expect_punct("}")?;
        Ok(TreeChild {
            ty,
            name,
            entries,
            span,
        })
    }

    fn parse_block(&mut self) -> PResult<Block> {
        let open = self.expect_punct("{")?;
        let mut stmts = Vec::new();
        self.skip_seps();
        while !self.at_punct("}") {
            if self.at_eof() {
                return Err(("unterminated block".to_string(), open.span.clone()));
            }
            let stmt = self.parse_stmt()?;
            stmts.push(stmt);
            self.skip_seps();
        }
        self.expect_punct("}")?;
        Ok(Block { stmts, span: open.span })
    }

    fn parse_stmt(&mut self) -> PResult<Stmt> {
        let span = self.cur().span.clone();
        if self.at_ident("let") || self.at_ident("var") {
            let mutable = self.eat_ident("var");
            let _ = if mutable { false } else { self.eat_ident("let") };
            let (name, _) = self.expect_ident()?;
            let ty = if self.eat_punct(":") {
                Some(self.parse_type()?)
            } else {
                None
            };
            self.expect_punct("=")?;
            let init = self.parse_expr()?;
            self.check_terminator()?;
            return Ok(Stmt::Let {
                mutable,
                name,
                ty,
                init,
                span,
            });
        }
        if self.eat_ident("return") {
            let value = if self.at_newline() || self.at_punct("}") || self.at_punct(";") || self.at_eof() {
                None
            } else {
                Some(self.parse_expr()?)
            };
            self.check_terminator()?;
            return Ok(Stmt::Return { value, span });
        }
        if self.eat_ident("break") {
            self.check_terminator()?;
            return Ok(Stmt::Break(span));
        }
        if self.eat_ident("continue") {
            self.check_terminator()?;
            return Ok(Stmt::Continue(span));
        }
        if self.eat_ident("for") {
            let (var, _) = self.expect_ident()?;
            self.expect_ident_word("in")?;
            let iter = self.parse_expr()?;
            let body = self.parse_block()?;
            return Ok(Stmt::For { var, iter, body, span });
        }
        if self.eat_ident("while") {
            let cond = self.parse_expr()?;
            let body = self.parse_block()?;
            return Ok(Stmt::While { cond, body, span });
        }
        if self.at_ident("on") {
            let on = self.expect_ident_word("on")?;
            let (target, _) = self.parse_target_path()?;
            let args = self.parse_optional_handler_args()?;
            let context = if self.eat_ident("in") {
                Some(self.parse_expr()?)
            } else {
                None
            };
            let body = self.parse_block()?;
            return Ok(Stmt::On {
                target,
                args,
                context,
                body,
                span: on.span,
            });
        }
        let expr = self.parse_expr()?;
        self.check_terminator()?;
        Ok(Stmt::Expr { expr, span })
    }

    pub fn parse_expr(&mut self) -> PResult<Expr> {
        self.parse_assign()
    }

    fn parse_assign(&mut self) -> PResult<Expr> {
        let lhs = self.parse_else_expr()?;
        if self.at_punct("=") || self.at_punct("+=") || self.at_punct("-=") {
            let op = match self.cur().kind.clone() {
                TokKind::Punct(p) => p,
                _ => unreachable!(),
            };
            let op_span = self.advance().span;
            let rhs = self.parse_assign()?;
            let span = lhs.span.clone();
            let _ = op_span;
            return Ok(Expr::new(
                ExprKind::Assign {
                    target: Box::new(lhs),
                    op,
                    value: Box::new(rhs),
                },
                span,
            ));
        }
        Ok(lhs)
    }

    fn parse_else_expr(&mut self) -> PResult<Expr> {
        let expr = self.parse_binary(1)?;
        if self.at_ident("else") {
            let else_tok = self.advance();
            let fallback = self.parse_block()?;
            let span = expr.span.clone();
            let _ = else_tok;
            return Ok(Expr::new(
                ExprKind::Else {
                    expr: Box::new(expr),
                    fallback,
                },
                span,
            ));
        }
        Ok(expr)
    }

    fn binary_prec(&self) -> Option<(u8, String)> {
        if let TokKind::Punct(p) = &self.cur().kind {
            let prec = match p.as_str() {
                "|" => Some(1),
                "??" => Some(2),
                "||" => Some(3),
                "&&" => Some(4),
                "==" | "!=" => Some(5),
                "<" | "<=" | ">" | ">=" => Some(6),
                ".." | "..=" => Some(7),
                "+" | "-" => Some(8),
                "*" | "/" | "%" => Some(9),
                _ => None,
            };
            return prec.map(|prec| (prec, p.clone()));
        }
        None
    }

    fn parse_binary(&mut self, min_prec: u8) -> PResult<Expr> {
        let mut lhs = self.parse_unary()?;
        while let Some((prec, op)) = self.binary_prec() {
            if prec < min_prec {
                break;
            }
            let op_span = self.advance().span;
            let rhs = self.parse_binary(prec + 1)?;
            let span = lhs.span.clone();
            let _ = op_span;
            lhs = match op.as_str() {
                ".." | "..=" => Expr::new(
                    ExprKind::Range {
                        lhs: Box::new(lhs),
                        rhs: Box::new(rhs),
                        inclusive: op == "..=",
                    },
                    span,
                ),
                "??" => Expr::new(
                    ExprKind::Coalesce {
                        lhs: Box::new(lhs),
                        rhs: Box::new(rhs),
                    },
                    span,
                ),
                _ => Expr::new(
                    ExprKind::Binary {
                        op,
                        lhs: Box::new(lhs),
                        rhs: Box::new(rhs),
                    },
                    span,
                ),
            };
        }
        Ok(lhs)
    }

    fn parse_unary(&mut self) -> PResult<Expr> {
        let span = self.cur().span.clone();
        if self.eat_ident("await") {
            let expr = self.parse_unary()?;
            return Ok(Expr::new(ExprKind::Await(Box::new(expr)), span));
        }
        if self.eat_punct("-") {
            let expr = self.parse_unary()?;
            return Ok(Expr::new(
                ExprKind::Unary {
                    op: "-".to_string(),
                    expr: Box::new(expr),
                },
                span,
            ));
        }
        if self.eat_punct("!") {
            let expr = self.parse_unary()?;
            return Ok(Expr::new(
                ExprKind::Unary {
                    op: "!".to_string(),
                    expr: Box::new(expr),
                },
                span,
            ));
        }
        self.parse_postfix()
    }

    fn parse_postfix(&mut self) -> PResult<Expr> {
        let mut expr = self.parse_primary()?;
        loop {
            if self.eat_punct(".") {
                let (name, _) = self.expect_ident()?;
                let span = expr.span.clone();
                expr = Expr::new(
                    ExprKind::Member {
                        obj: Box::new(expr),
                        name,
                        optional: false,
                    },
                    span,
                );
            } else if self.eat_punct("?.") {
                let (name, _) = self.expect_ident()?;
                let span = expr.span.clone();
                expr = Expr::new(
                    ExprKind::Member {
                        obj: Box::new(expr),
                        name,
                        optional: true,
                    },
                    span,
                );
            } else if self.eat_punct("(") {
                let mut args = Vec::new();
                while !self.at_punct(")") {
                    if self.at_eof() {
                        return Err(("unterminated call".to_string(), expr.span.clone()));
                    }
                    let arg_span = self.cur().span.clone();
                    let name = if matches!(self.cur().kind, TokKind::Ident(_)) && self.peek_punct(1, ":") {
                        let (n, _) = self.expect_ident()?;
                        self.advance();
                        Some(n)
                    } else {
                        None
                    };
                    let value = self.parse_expr()?;
                    args.push(CallArg {
                        name,
                        value,
                        span: arg_span,
                    });
                    if !self.eat_punct(",") {
                        break;
                    }
                }
                self.expect_punct(")")?;
                let span = expr.span.clone();
                expr = Expr::new(
                    ExprKind::Call {
                        callee: Box::new(expr),
                        args,
                    },
                    span,
                );
            } else if self.eat_punct("[") {
                let idx = self.parse_expr()?;
                self.expect_punct("]")?;
                let span = expr.span.clone();
                expr = Expr::new(
                    ExprKind::Index {
                        obj: Box::new(expr),
                        idx: Box::new(idx),
                    },
                    span,
                );
            } else if self.eat_punct("?") {
                let span = expr.span.clone();
                expr = Expr::new(ExprKind::Try(Box::new(expr)), span);
            } else if self.eat_punct("!") {
                let span = expr.span.clone();
                expr = Expr::new(ExprKind::Force(Box::new(expr)), span);
            } else {
                break;
            }
        }
        Ok(expr)
    }

    fn parse_primary(&mut self) -> PResult<Expr> {
        let tok = self.cur().clone();
        match &tok.kind {
            TokKind::Int(v) => {
                let v = *v;
                self.advance();
                Ok(Expr::new(ExprKind::IntLit(v), tok.span))
            }
            TokKind::Float(v) => {
                let v = *v;
                self.advance();
                Ok(Expr::new(ExprKind::FloatLit(v), tok.span))
            }
            TokKind::Str(raw) => {
                let raw = raw.clone();
                self.advance();
                let parts = self.parse_string_parts(&raw, &tok.span)?;
                Ok(Expr::new(ExprKind::StringLit(parts), tok.span))
            }
            TokKind::Ident(name) => match name.as_str() {
                "true" => {
                    self.advance();
                    Ok(Expr::new(ExprKind::BoolLit(true), tok.span))
                }
                "false" => {
                    self.advance();
                    Ok(Expr::new(ExprKind::BoolLit(false), tok.span))
                }
                "null" => {
                    self.advance();
                    Ok(Expr::new(ExprKind::Null, tok.span))
                }
                "self" => {
                    self.advance();
                    Ok(Expr::new(ExprKind::SelfExpr, tok.span))
                }
                "if" => self.parse_if(),
                "match" => self.parse_match(),
                _ => {
                    self.advance();
                    Ok(Expr::new(ExprKind::Ident(name.clone()), tok.span))
                }
            },
            TokKind::Punct(p) if p == "(" => {
                self.advance();
                let e = self.parse_expr()?;
                self.expect_punct(")")?;
                Ok(e)
            }
            TokKind::Punct(p) if p == "[" => self.parse_array_or_map(),
            TokKind::Punct(p) if p == "|" => self.parse_closure(),
            TokKind::Punct(p) if p == "{" => {
                let block = self.parse_block()?;
                Ok(Expr::new(ExprKind::Block(block), tok.span))
            }
            _ => Err((format!("unexpected token in expression: {:?}", tok.kind), tok.span)),
        }
    }

    fn parse_string_parts(&self, raw: &str, span: &Span) -> PResult<Vec<StringPart>> {
        let mut parts = Vec::new();
        let bytes = raw.as_bytes();
        let mut i = 0usize;
        let mut lit = String::new();
        let content_abs_start = span.start + 1;
        let content_line = span.line;
        let content_col = span.col + 1;
        while i < bytes.len() {
            let b = bytes[i];
            if b == b'\\' {
                i += 1;
                if i >= bytes.len() {
                    break;
                }
                match bytes[i] {
                    b'n' => lit.push('\n'),
                    b't' => lit.push('\t'),
                    b'r' => lit.push('\r'),
                    b'\\' => lit.push('\\'),
                    b'"' => lit.push('"'),
                    b'{' => lit.push('{'),
                    b'}' => lit.push('}'),
                    b'u' if i + 1 < bytes.len() && bytes[i + 1] == b'{' => {
                        i += 2;
                        let start = i;
                        while i < bytes.len() && bytes[i] != b'}' {
                            i += 1;
                        }
                        let hex = &raw[start..i];
                        if let Ok(cp) = u32::from_str_radix(hex, 16) {
                            if let Some(ch) = char::from_u32(cp) {
                                lit.push(ch);
                            }
                        }
                    }
                    other => lit.push(other as char),
                }
                i += 1;
                continue;
            }
            if b == b'{' {
                if !lit.is_empty() {
                    parts.push(StringPart::Lit(std::mem::take(&mut lit)));
                }
                let expr_start = i + 1;
                let mut j = expr_start;
                while j < bytes.len() && bytes[j] != b'}' {
                    j += 1;
                }
                if j >= bytes.len() {
                    return Err(("unterminated interpolation".to_string(), span.clone()));
                }
                let inner = &raw[expr_start..j];
                let prefix = &raw[..expr_start];
                let nl_count = prefix.bytes().filter(|c| *c == b'\n').count();
                let (line, col) = if nl_count == 0 {
                    (content_line, content_col + prefix.len())
                } else {
                    let after = prefix.rsplit('\n').next().unwrap_or("");
                    (content_line + nl_count, after.len() + 1)
                };
                let abs_start = content_abs_start + expr_start;
                let expr = parse_sub_expr(inner, abs_start, line, col)?;
                parts.push(StringPart::Expr(expr));
                i = j + 1;
                continue;
            }
            // copy UTF-8 char properly
            let ch = raw[i..].chars().next().unwrap();
            lit.push(ch);
            i += ch.len_utf8();
        }
        if !lit.is_empty() || parts.is_empty() {
            parts.push(StringPart::Lit(lit));
        }
        Ok(parts)
    }

    fn parse_array_or_map(&mut self) -> PResult<Expr> {
        let open = self.expect_punct("[")?;
        if self.eat_punct("]") {
            return Ok(Expr::new(ExprKind::Array(Vec::new()), open.span));
        }
        if self.eat_punct(":") {
            self.expect_punct("]")?;
            return Ok(Expr::new(ExprKind::MapLit(Vec::new()), open.span));
        }
        let first = self.parse_expr()?;
        if self.eat_punct(":") {
            let val = self.parse_expr()?;
            let mut entries = vec![(first, val)];
            while self.eat_punct(",") {
                if self.at_punct("]") {
                    break;
                }
                let k = self.parse_expr()?;
                self.expect_punct(":")?;
                let v = self.parse_expr()?;
                entries.push((k, v));
            }
            self.expect_punct("]")?;
            return Ok(Expr::new(ExprKind::MapLit(entries), open.span));
        }
        let mut items = vec![first];
        while self.eat_punct(",") {
            if self.at_punct("]") {
                break;
            }
            items.push(self.parse_expr()?);
        }
        self.expect_punct("]")?;
        Ok(Expr::new(ExprKind::Array(items), open.span))
    }

    fn parse_closure(&mut self) -> PResult<Expr> {
        let bar = self.expect_punct("|")?;
        let mut params = Vec::new();
        while !self.at_punct("|") {
            let (name, span) = self.expect_ident()?;
            let ty = if self.eat_punct(":") {
                Some(self.parse_type()?)
            } else {
                None
            };
            params.push(ClosureParam { name, ty, span });
            if !self.eat_punct(",") {
                break;
            }
        }
        self.expect_punct("|")?;
        let body = if self.at_punct("{") {
            let block = self.parse_block()?;
            let bspan = block.span.clone();
            Expr::new(ExprKind::Block(block), bspan)
        } else {
            self.parse_expr()?
        };
        Ok(Expr::new(
            ExprKind::Closure {
                params,
                body: Box::new(body),
            },
            bar.span,
        ))
    }

    fn parse_if(&mut self) -> PResult<Expr> {
        let if_tok = self.expect_ident_word("if")?;
        if self.eat_ident("let") {
            let (name, _) = self.expect_ident()?;
            self.expect_punct("=")?;
            let expr = self.parse_expr()?;
            let then_block = self.parse_block()?;
            let else_expr = self.parse_optional_else()?;
            return Ok(Expr::new(
                ExprKind::IfLet {
                    name,
                    expr: Box::new(expr),
                    then_block,
                    else_expr,
                },
                if_tok.span,
            ));
        }
        let cond = self.parse_expr()?;
        let then_block = self.parse_block()?;
        let else_expr = self.parse_optional_else()?;
        Ok(Expr::new(
            ExprKind::If {
                cond: Box::new(cond),
                then_block,
                else_expr,
            },
            if_tok.span,
        ))
    }

    fn parse_optional_else(&mut self) -> PResult<Option<Box<Expr>>> {
        let save = self.pos;
        self.skip_newlines();
        if self.eat_ident("else") {
            if self.at_ident("if") {
                let e = self.parse_if()?;
                Ok(Some(Box::new(e)))
            } else {
                let block = self.parse_block()?;
                let span = block.span.clone();
                Ok(Some(Box::new(Expr::new(ExprKind::Block(block), span))))
            }
        } else {
            self.pos = save;
            Ok(None)
        }
    }

    fn parse_match(&mut self) -> PResult<Expr> {
        let mtok = self.expect_ident_word("match")?;
        let scrutinee = self.parse_expr()?;
        self.expect_punct("{")?;
        let mut arms = Vec::new();
        self.skip_seps();
        while !self.at_punct("}") {
            if self.at_eof() {
                return Err(("unterminated match".to_string(), mtok.span.clone()));
            }
            let pattern = self.parse_pattern()?;
            self.expect_punct("=>")?;
            let body = if self.at_punct("{") {
                let block = self.parse_block()?;
                let bspan = block.span.clone();
                Expr::new(ExprKind::Block(block), bspan)
            } else {
                self.parse_expr()?
            };
            let span = pattern.span.clone();
            arms.push(MatchArm { pattern, body, span });
            self.skip_seps();
        }
        self.expect_punct("}")?;
        Ok(Expr::new(
            ExprKind::Match {
                scrutinee: Box::new(scrutinee),
                arms,
            },
            mtok.span,
        ))
    }

    fn parse_pattern(&mut self) -> PResult<Pattern> {
        let tok = self.cur().clone();
        match &tok.kind {
            TokKind::Int(v) => {
                let v = *v;
                self.advance();
                Ok(Pattern {
                    kind: PatternKind::Literal(LiteralPat::Int(v)),
                    span: tok.span,
                })
            }
            TokKind::Float(v) => {
                let v = *v;
                self.advance();
                Ok(Pattern {
                    kind: PatternKind::Literal(LiteralPat::Float(v)),
                    span: tok.span,
                })
            }
            TokKind::Str(s) => {
                let s = s.clone();
                self.advance();
                Ok(Pattern {
                    kind: PatternKind::Literal(LiteralPat::String(s)),
                    span: tok.span,
                })
            }
            TokKind::Ident(name) => {
                if name == "_" {
                    self.advance();
                    return Ok(Pattern {
                        kind: PatternKind::Wildcard,
                        span: tok.span,
                    });
                }
                if name == "true" || name == "false" {
                    let b = name == "true";
                    self.advance();
                    return Ok(Pattern {
                        kind: PatternKind::Literal(LiteralPat::Bool(b)),
                        span: tok.span,
                    });
                }
                if name == "null" {
                    self.advance();
                    return Ok(Pattern {
                        kind: PatternKind::Literal(LiteralPat::Null),
                        span: tok.span,
                    });
                }
                let (first, span) = self.expect_ident()?;
                let mut path = vec![first];
                while self.eat_punct(".") {
                    let (seg, _) = self.expect_ident()?;
                    path.push(seg);
                }
                if self.eat_punct("(") {
                    let mut args = Vec::new();
                    while !self.at_punct(")") {
                        let field = if matches!(self.cur().kind, TokKind::Ident(_)) && self.peek_punct(1, ":") {
                            let (n, _) = self.expect_ident()?;
                            self.advance();
                            Some(n)
                        } else {
                            None
                        };
                        let pat = self.parse_pattern()?;
                        args.push(PatternArg { field, pattern: pat });
                        if !self.eat_punct(",") {
                            break;
                        }
                    }
                    self.expect_punct(")")?;
                    Ok(Pattern {
                        kind: PatternKind::Variant { path, args },
                        span,
                    })
                } else {
                    Ok(Pattern {
                        kind: PatternKind::Name(path),
                        span,
                    })
                }
            }
            _ => Err((format!("invalid pattern {:?}", tok.kind), tok.span)),
        }
    }
}

pub fn parse_sub_expr(src: &str, abs_start: usize, line: usize, col: usize) -> PResult<Expr> {
    let mut lex = Lexer::new_at(src, abs_start, line, col);
    let tokens = lex.tokenize().map_err(|(m, s)| (m, s))?;
    let mut p = Parser::new_tokens(tokens);
    let e = p.parse_expr()?;
    while p.at_newline() {
        p.advance();
    }
    if !p.at_eof() {
        return Err((
            format!("unexpected token in interpolation: {:?}", p.cur().kind),
            p.cur().span.clone(),
        ));
    }
    Ok(e)
}
