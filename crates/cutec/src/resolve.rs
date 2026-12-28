//! Names across modules. Every top-level declaration of a named module is
//! called `Module.name` from the start, also inside that module, so that a
//! module is checked in the same way alone and as part of an importer. This
//! pass rewrites each use of such a declaration to that name, following the
//! usual scopes, before anything else looks at the syntax tree.
//!
//! It only runs for a compilation that has a module name or uses modules, so
//! a program of one unnamed module is not touched.

use std::collections::{HashMap, HashSet};

use crate::ast::*;
use crate::diag::Diagnostic;

/// A top-level declaration of a module that is used.
struct Imported {
    module: String,
    private: bool,
}

/// The members a type has, for the rule that a member shadows a declaration.
#[derive(Default)]
struct Members {
    names: HashSet<String>,
    bases: Vec<String>,
}

pub struct Scope<'a> {
    /// The module being compiled, `None` for an unnamed one.
    pub module: Option<&'a str>,
    /// The modules named in `USES`.
    pub direct: &'a [String],
    /// The module whose private declarations are visible too: a test is part
    /// of the module it tests.
    pub test_of: Option<&'a str>,
    /// The canonical programs of every module used, directly or not.
    pub deps: Vec<(&'a str, &'a [Program])>,
}

struct Resolver<'a> {
    scope: &'a Scope<'a>,
    /// Bare name to canonical name, for declarations of this module.
    own: HashMap<String, String>,
    own_private: HashSet<String>,
    imported: HashMap<String, Vec<Imported>>,
    /// Modules named in an `import`.
    visible: HashSet<String>,
    /// Types of the bindings, which a name not found above may mean.
    qt: HashSet<String>,
    members: HashMap<String, Members>,
    errors: Vec<Diagnostic>,
    /// Local variables, innermost last.
    locals: Vec<String>,
    /// The members of the type whose body is walked.
    inside: HashSet<String>,
    type_params: Vec<String>,
    /// Set while walking a default that is evaluated at the call site: who
    /// declares it, for the message.
    public_default: Option<String>,
}

const BUILT_IN_TYPES: &[&str] = &[
    "Int", "Int8", "Int16", "Int32", "UInt8", "UInt16", "UInt32", "UInt64", "Float", "Float32", "Bool", "String",
    "Unit", "Set", "Result",
];

/// The last part of a canonical name.
pub fn local(name: &str) -> &str {
    name.rsplit_once('.').map_or(name, |(_, last)| last)
}

fn declared(item: &Item) -> Option<(&Name, bool)> {
    match item {
        Item::Fn(f) => Some((&f.name, f.is_private)),
        Item::Type(t) if !t.is_extern => Some((&t.name, t.is_private)),
        Item::Enum(e) if !e.is_extern => Some((&e.name, e.is_private)),
        Item::Const(c) => Some((&c.name, c.is_private)),
        _ => None,
    }
}

/// Rewrites `programs`; `externs` are the loaded bindings.
pub fn resolve(scope: &Scope, programs: &mut [Program], externs: &[Program]) -> Vec<Diagnostic> {
    let mut r = Resolver {
        scope,
        own: HashMap::new(),
        own_private: HashSet::new(),
        imported: HashMap::new(),
        visible: HashSet::new(),
        qt: HashSet::new(),
        members: HashMap::new(),
        errors: Vec::new(),
        locals: Vec::new(),
        inside: HashSet::new(),
        type_params: Vec::new(),
        public_default: None,
    };
    for (module, programs) in &scope.deps {
        for item in programs.iter().flat_map(|p| &p.items) {
            let Some((name, private)) = declared(item) else {
                continue;
            };
            let entry = r.imported.entry(local(&name.text).to_string()).or_default();
            entry.push(Imported {
                module: module.to_string(),
                private,
            });
        }
    }
    for import in programs.iter().flat_map(|p| &p.imports) {
        if scope.direct.contains(&import.text) {
            r.visible.insert(import.text.clone());
        }
    }
    r.visible.extend(scope.test_of.map(str::to_string));
    for item in externs.iter().flat_map(|p| &p.items) {
        match item {
            Item::Type(t) => r.qt.insert(t.name.text.clone()),
            Item::Enum(e) => r.qt.insert(e.name.text.clone()),
            _ => false,
        };
    }
    // Own declarations first: they decide what every other name means.
    let modules: HashSet<&str> = scope.deps.iter().map(|(m, _)| *m).chain(scope.module).collect();
    for item in programs.iter().flat_map(|p| &p.items) {
        let Some((name, private)) = declared(item) else {
            continue;
        };
        if modules.contains(name.text.as_str()) {
            let message = format!(
                "`{}` is the name of a module, so a declaration cannot be called that",
                name.text
            );
            r.errors.push(Diagnostic::new(message, name.span));
        }
        let canonical = match scope.module {
            Some(module) => format!("{module}.{}", name.text),
            None => name.text.clone(),
        };
        if private {
            r.own_private.insert(canonical.clone());
        }
        r.own.insert(name.text.clone(), canonical);
    }
    r.collect_members(programs, externs);
    for program in programs.iter_mut() {
        for item in &mut program.items {
            r.item(item);
        }
    }
    r.errors
}

impl Resolver<'_> {
    fn collect_members(&mut self, programs: &[Program], externs: &[Program]) {
        fn of(t: &TypeDecl) -> HashSet<String> {
            fn tree(node: &TreeNode, out: &mut HashSet<String>) {
                out.extend(node.name.iter().map(|n| n.text.clone()));
                node.children.iter().for_each(|c| tree(c, out));
            }
            let mut names: HashSet<String> = t.fields.iter().map(|f| f.name.text.clone()).collect();
            names.extend(t.methods.iter().map(|m| m.name.text.clone()));
            names.extend(t.signals.iter().map(|s| s.name.text.clone()));
            if let Some(node) = &t.tree {
                tree(node, &mut names);
            }
            names
        }
        let extern_and_deps = externs.iter().chain(self.scope.deps.iter().flat_map(|(_, p)| p.iter()));
        let mut found: Vec<(String, Members)> = Vec::new();
        for item in extern_and_deps.flat_map(|p| &p.items) {
            let Item::Type(t) = item else { continue };
            let mut bases: Vec<String> = t.base.iter().chain(&t.more).map(|n| n.text.clone()).collect();
            bases.extend(
                t.attrs
                    .iter()
                    .filter(|a| a.name == "also")
                    .flat_map(|a| a.args.first().map(|a| a.1.clone())),
            );
            if t.base.is_none() && t.kind == TypeKind::Object && !t.is_extern {
                bases.push("QObject".into());
            }
            found.push((t.name.text.clone(), Members { names: of(t), bases }));
        }
        for item in programs.iter().flat_map(|p| &p.items) {
            let Item::Type(t) = item else { continue };
            let names: Vec<&Name> = t.base.iter().chain(&t.more).collect();
            let mut bases: Vec<String> = names
                .iter()
                .map(|n| self.lookup(&n.text).unwrap_or_else(|| n.text.clone()))
                .collect();
            if t.base.is_none() && t.kind == TypeKind::Object {
                bases.push("QObject".into());
            }
            let name = self
                .own
                .get(&t.name.text)
                .cloned()
                .unwrap_or_else(|| t.name.text.clone());
            found.push((name, Members { names: of(t), bases }));
        }
        for (name, members) in found {
            let entry = self.members.entry(name).or_default();
            entry.names.extend(members.names);
            entry.bases.extend(members.bases);
        }
    }

    /// Every member of a type and of what it derives from.
    fn all_members(&self, ty: &str) -> HashSet<String> {
        let mut out = HashSet::new();
        let mut seen = HashSet::new();
        let mut stack = vec![ty.to_string()];
        while let Some(name) = stack.pop() {
            if !seen.insert(name.clone()) {
                continue;
            }
            if let Some(m) = self.members.get(&name) {
                out.extend(m.names.iter().cloned());
                stack.extend(m.bases.iter().cloned());
            }
        }
        out
    }

    /// The visible modules that declare `name`, and whether it is private.
    fn exporters(&self, name: &str) -> Vec<&Imported> {
        let found = self.imported.get(name).into_iter().flatten();
        found.filter(|i| self.visible.contains(&i.module)).collect()
    }

    fn sees_private(&self, module: &str) -> bool {
        self.scope.test_of == Some(module)
    }

    /// The canonical name of a bare name, without reporting anything.
    fn lookup(&self, name: &str) -> Option<String> {
        if let Some(own) = self.own.get(name) {
            return Some(own.clone());
        }
        let public: Vec<&Imported> = self
            .exporters(name)
            .into_iter()
            .filter(|i| !i.private || self.sees_private(&i.module))
            .collect();
        match public.as_slice() {
            [one] => Some(format!("{}.{name}", one.module)),
            _ => None,
        }
    }

    fn error(&mut self, message: String, at: Span) {
        self.errors.push(Diagnostic::new(message, at));
    }

    fn private_message(name: &str, module: &str) -> String {
        format!("`{name}` is private to module `{module}`")
    }

    /// Rewrites a name that stands for a declaration: bare, or `Module.name`.
    fn name(&mut self, text: &mut String, at: Span) {
        if let Some((module, rest)) = text.split_once('.') {
            let known = self.scope.module == Some(module) || self.scope.deps.iter().any(|(m, _)| *m == module);
            if !known {
                // A nested Qt name, or nothing at all.
                return;
            }
            let (module, rest) = (module.to_string(), rest.to_string());
            // `Module.Type.member` keeps what follows the declaration.
            let decl = rest.split('.').next().unwrap_or_default().to_string();
            if self.scope.module == Some(module.as_str()) && self.scope.test_of.is_none() {
                if !self.own.contains_key(&decl) {
                    self.error(format!("module `{module}` has no `{decl}`"), at);
                }
                return;
            }
            if !self.visible.contains(&module) {
                let message = if self.scope.direct.contains(&module) {
                    format!("`{module}.{decl}` needs `import {module}`")
                } else {
                    format!("`{module}` is not listed in `USES`; add its target there, and write `import {module}`")
                };
                self.error(message, at);
                return;
            }
            let found = self
                .imported
                .get(&decl)
                .and_then(|all| all.iter().find(|i| i.module == module));
            match found {
                Some(i) if i.private && !self.sees_private(&module) => {
                    self.error(Self::private_message(&decl, &module), at);
                }
                Some(_) => {}
                None if self.own.get(&decl).is_some_and(|o| *o == format!("{module}.{decl}")) => {}
                None => self.error(format!("module `{module}` has no `{decl}`"), at),
            }
            return;
        }
        if let Some(found) = self.lookup(text) {
            if let Some(user) = self.public_default.clone() {
                if self.own_private.contains(&found) {
                    let message = format!(
                        "the default in {user} uses `{text}`, which is private to this module; \
                         it is evaluated where {user} is used"
                    );
                    self.error(message, at);
                }
            }
            *text = found;
            return;
        }
        let exporters = self.exporters(text);
        let public: Vec<String> = exporters
            .iter()
            .filter(|i| !i.private || self.sees_private(&i.module))
            .map(|i| i.module.clone())
            .collect();
        if public.len() > 1 {
            let list: Vec<String> = public.iter().map(|m| format!("`{m}`")).collect();
            let message = format!(
                "`{text}` is declared in {}; write `{}.{text}`",
                list.join(" and "),
                public[0]
            );
            self.error(message, at);
            *text = format!("{}.{text}", public[0]);
        } else if let Some(private) = exporters.iter().find(|i| i.private) {
            let module = private.module.clone();
            self.error(Self::private_message(text, &module), at);
            *text = format!("{module}.{text}");
        } else if !self.qt.contains(text.as_str()) {
            let elsewhere = self
                .imported
                .get(text.as_str())
                .and_then(|all| all.iter().find(|i| !i.private));
            if let Some(module) = elsewhere.map(|i| i.module.clone()) {
                let message = format!("`{text}` belongs to module `{module}`; add `import {module}`");
                self.error(message, at);
                *text = format!("{module}.{text}");
            }
        }
    }

    /// Whether a local, a field or another member hides the declaration.
    fn shadowed(&self, name: &str) -> bool {
        self.locals.iter().any(|l| l == name) || self.inside.contains(name)
    }

    fn type_ref(&mut self, t: &mut TypeRef) {
        let span = t.span;
        match &mut t.base {
            TypeBase::Named(name, args) => {
                if !BUILT_IN_TYPES.contains(&name.as_str()) && !self.type_params.iter().any(|p| p == name) {
                    self.name(name, span);
                }
                args.iter_mut().for_each(|a| self.type_ref(a));
            }
            TypeBase::List(t) | TypeBase::Optional(t) => self.type_ref(t),
            TypeBase::Map(k, v) => {
                self.type_ref(k);
                self.type_ref(v);
            }
            TypeBase::Fn { params, ret, .. } => {
                params.iter_mut().for_each(|t| self.type_ref(t));
                if let Some(t) = ret {
                    self.type_ref(t);
                }
            }
        }
    }

    fn item(&mut self, item: &mut Item) {
        match item {
            Item::Fn(f) => {
                let public = !f.is_private && self.scope.module.is_some();
                if let Some(canonical) = self.own.get(&f.name.text).cloned() {
                    let who = public.then(|| format!("`{}`", f.name.text));
                    f.name.text = canonical;
                    self.function(f, who);
                } else {
                    self.function(f, None);
                }
            }
            Item::Type(t) => self.type_decl(t),
            Item::Enum(e) => {
                if let Some(canonical) = self.own.get(&e.name.text).filter(|_| !e.is_extern) {
                    e.name.text.clone_from(canonical);
                }
                for case in &mut e.cases {
                    case.fields.iter_mut().for_each(|(_, t)| self.type_ref(t));
                }
            }
            Item::Const(c) => {
                if let Some(canonical) = self.own.get(&c.name.text) {
                    c.name.text.clone_from(canonical);
                }
                self.type_ref(&mut c.ty);
                self.expr(&mut c.value);
            }
            Item::Test(t) => self.block(&mut t.body),
        }
    }

    fn params(&mut self, params: &mut [Param], default_of: Option<&str>) {
        for p in params {
            self.type_ref(&mut p.ty);
            if let Some(d) = &mut p.default {
                self.public_default = default_of.map(str::to_string);
                self.expr(d);
                self.public_default = None;
            }
        }
    }

    /// `default_of` names the function when its defaults are public.
    fn function(&mut self, f: &mut FnDecl, default_of: Option<String>) {
        let outer = self.type_params.len();
        self.type_params
            .extend(f.type_params.iter().map(|p| p.name.text.clone()));
        for p in &mut f.type_params {
            for c in &mut p.constraints {
                if !matches!(c.text.as_str(), "Equatable" | "Comparable" | "Hashable" | "Printable") {
                    self.name(&mut c.text, c.span);
                }
            }
        }
        self.params(&mut f.params, default_of.as_deref());
        if let Some(t) = &mut f.ret {
            self.type_ref(t);
        }
        let locals = self.locals.len();
        self.locals.extend(f.params.iter().map(|p| p.name.text.clone()));
        if let Some(body) = &mut f.body {
            self.block(body);
        }
        self.locals.truncate(locals);
        self.type_params.truncate(outer);
    }

    fn type_decl(&mut self, t: &mut TypeDecl) {
        if t.is_extern {
            return;
        }
        let public = !t.is_private && self.scope.module.is_some();
        let bare = t.name.text.clone();
        if let Some(canonical) = self.own.get(&bare) {
            t.name.text.clone_from(canonical);
        }
        let name = t.name.text.clone();
        self.type_params = t.type_params.iter().map(|p| p.text.clone()).collect();
        for base in t.base.iter_mut().chain(&mut t.more) {
            self.name(&mut base.text, base.span);
        }
        self.inside = self.all_members(&name);
        // The fields of a struct that have defaults are filled at the call.
        let is_struct = t.kind == TypeKind::Struct;
        for f in &mut t.fields {
            self.type_ref(&mut f.ty);
            if let Some(d) = &mut f.default {
                self.public_default = (public && is_struct).then(|| format!("`{bare}`"));
                self.expr(d);
                self.public_default = None;
            }
        }
        for m in &mut t.methods {
            let who = (public && !m.is_private).then(|| format!("`{bare}.{}`", m.name.text));
            self.function(m, who);
            // A method without type parameters of its own keeps the type's.
        }
        for s in &mut t.signals {
            self.params(&mut s.params, None);
        }
        for i in &mut t.inits {
            let who = public.then(|| format!("`{bare}`"));
            self.params(&mut i.params, who.as_deref());
            let locals = self.locals.len();
            self.locals.extend(i.params.iter().map(|p| p.name.text.clone()));
            if let Some(body) = &mut i.body {
                self.block(body);
            }
            self.locals.truncate(locals);
        }
        if let Some(body) = &mut t.deinit {
            self.block(body);
        }
        for h in &mut t.handlers {
            self.handler(h);
        }
        if let Some(tree) = &mut t.tree {
            self.tree(tree, true);
        }
        self.inside = HashSet::new();
        self.type_params.clear();
    }

    fn tree(&mut self, node: &mut TreeNode, root: bool) {
        // The root stands for `self` and has no type.
        if !root {
            self.name(&mut node.ty.text, node.ty.span);
        }
        node.bindings.iter_mut().for_each(|(_, e)| self.expr(e));
        node.handlers.iter_mut().for_each(|h| self.handler(h));
        node.children.iter_mut().for_each(|c| self.tree(c, false));
    }

    fn handler(&mut self, h: &mut Handler) {
        for e in h.sender.iter_mut().chain(&mut h.context) {
            self.expr(e);
        }
        let locals = self.locals.len();
        self.locals.extend(h.args.iter().map(|a| a.text.clone()));
        self.block(&mut h.body);
        self.locals.truncate(locals);
    }

    fn block(&mut self, block: &mut Block) {
        let locals = self.locals.len();
        for stmt in &mut block.stmts {
            match &mut stmt.kind {
                StmtKind::Let { name, ty, init, .. } => {
                    if let Some(t) = ty {
                        self.type_ref(t);
                    }
                    self.expr(init);
                    self.locals.push(name.text.clone());
                }
                StmtKind::Assign { target, value, .. } => {
                    self.expr(target);
                    self.expr(value);
                }
                StmtKind::Expr(e) | StmtKind::Return(Some(e)) => self.expr(e),
                StmtKind::Return(None) | StmtKind::Break | StmtKind::Continue => {}
                StmtKind::For { var, iter, body } => {
                    self.expr(iter);
                    self.locals.push(var.text.clone());
                    self.block(body);
                    self.locals.pop();
                }
                StmtKind::While { cond, body } => {
                    self.expr(cond);
                    self.block(body);
                }
                StmtKind::On(h) => self.handler(h),
                StmtKind::Assert { cond, note } => {
                    self.expr(cond);
                    if let Some(note) = note {
                        self.expr(note);
                    }
                }
                StmtKind::AssertStops { text, body } => {
                    self.expr(text);
                    self.block(body);
                }
            }
        }
        self.locals.truncate(locals);
    }

    /// Whether `name` is a module written in front of one of its names.
    fn is_module(&self, name: &str) -> bool {
        !self.shadowed(name)
            && !self.own.contains_key(name)
            && (self.scope.deps.iter().any(|(m, _)| *m == name) || self.scope.module == Some(name))
    }

    fn expr(&mut self, e: &mut Expr) {
        if let ExprKind::Member { obj, name, .. } = &e.kind {
            if let ExprKind::Ident(module, _) = &obj.kind {
                if self.is_module(module) {
                    let mut full = format!("{module}.{}", name.text);
                    self.name(&mut full, e.span);
                    e.kind = ExprKind::Ident(full, Vec::new());
                    return;
                }
            }
        }
        let span = e.span;
        match &mut e.kind {
            ExprKind::Int(_)
            | ExprKind::Float(_)
            | ExprKind::Bool(_)
            | ExprKind::Null
            | ExprKind::SelfExpr
            | ExprKind::Super => {}
            ExprKind::Ident(name, args) => {
                args.iter_mut().for_each(|a| self.type_ref(a));
                if name.contains('.') || !self.shadowed(name) && !self.type_params.iter().any(|p| p == name) {
                    self.name(name, span);
                }
            }
            ExprKind::Str(parts) => {
                for part in parts {
                    if let StringPart::Expr(e) = part {
                        self.expr(e);
                    }
                }
            }
            ExprKind::Member { obj, .. } => self.expr(obj),
            ExprKind::Cast(e, ty) => {
                self.expr(e);
                self.type_ref(ty);
            }
            ExprKind::Index(a, b) | ExprKind::Binary(_, a, b) | ExprKind::Coalesce(a, b) => {
                self.expr(a);
                self.expr(b);
            }
            ExprKind::Range { lo, hi, .. } => {
                self.expr(lo);
                self.expr(hi);
            }
            ExprKind::Call(callee, args) => {
                self.expr(callee);
                args.iter_mut().for_each(|a| self.expr(&mut a.value));
            }
            ExprKind::Neg(e)
            | ExprKind::Not(e)
            | ExprKind::Try(e)
            | ExprKind::Force(e)
            | ExprKind::Await(e)
            | ExprKind::Background(e) => {
                self.expr(e);
            }
            ExprKind::Closure(params, body) => {
                let locals = self.locals.len();
                for (name, ty) in params {
                    if let Some(t) = ty {
                        self.type_ref(t);
                    }
                    self.locals.push(name.text.clone());
                }
                self.expr(body);
                self.locals.truncate(locals);
            }
            ExprKind::If { cond, then, otherwise } => {
                match &mut **cond {
                    Cond::Expr(e) => {
                        self.expr(e);
                        self.block(then);
                    }
                    Cond::Let(name, value) => {
                        self.expr(value);
                        self.locals.push(name.text.clone());
                        self.block(then);
                        self.locals.pop();
                    }
                }
                if let Some(e) = otherwise {
                    self.expr(e);
                }
            }
            ExprKind::Match(value, arms) => {
                self.expr(value);
                for arm in arms {
                    let locals = self.locals.len();
                    self.pattern(&mut arm.pattern);
                    self.expr(&mut arm.body);
                    self.locals.truncate(locals);
                }
            }
            ExprKind::Block(b) => self.block(b),
            ExprKind::Array(items) => items.iter_mut().for_each(|e| self.expr(e)),
            ExprKind::Map(entries) => {
                for (k, v) in entries {
                    self.expr(k);
                    self.expr(v);
                }
            }
            ExprKind::Else(e, block) => {
                self.expr(e);
                self.block(block);
            }
        }
    }

    /// Patterns name enums; a single word may bind a new variable.
    fn pattern(&mut self, p: &mut Pattern) {
        let span = p.span;
        let PatternKind::Path(path, args) = &mut p.kind else {
            return;
        };
        if path.len() > 2 || path.len() == 2 && self.is_module(&path[0].clone()) {
            if self.is_module(&path[0].clone()) {
                let mut full = format!("{}.{}", path[0], path[1]);
                self.name(&mut full, span);
                path.splice(0..2, [full]);
            }
        } else if path.len() == 2 {
            self.name(&mut path[0], span);
        } else if args.is_none() {
            self.locals.extend(path.first().cloned());
        }
        if let Some(args) = args {
            args.iter_mut().for_each(|p| self.pattern(p));
        }
    }
}
