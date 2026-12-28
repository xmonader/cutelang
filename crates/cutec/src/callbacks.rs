//! Which `@stored` parameters a function only calls. An `async fn` must mark
//! every function parameter `@stored`, so the mark alone does not say that the
//! function keeps what it is given, and a closure that captures the instance it
//! is called on is then no cycle.
//!
//! The rule reads names, not types, and takes every use it does not know as
//! keeping: allowed are a call, a comparison with `null`, `if let g = f` (then
//! the same holds for `g`), and passing it on to a function of the module, or a
//! method of `self`, that only calls it.

use std::collections::{HashMap, HashSet};

use crate::ast::*;

/// A function by owner and name; `None` owns the free functions.
type Key<'a> = (Option<&'a str>, &'a str);

/// The name spans of the `@stored` parameters that are only called. `open`
/// when modules that are not known here may override a `@virtual` method.
pub fn only_called(programs: &[&Program], open: bool) -> HashSet<Span> {
    let mut functions: HashMap<Key, &FnDecl> = HashMap::new();
    let mut overridden: HashSet<&str> = HashSet::new();
    for item in programs.iter().flat_map(|p| &p.items) {
        match item {
            Item::Fn(f) => {
                functions.insert((None, &f.name.text), f);
            }
            Item::Type(t) => {
                for m in &t.methods {
                    functions.insert((Some(&t.name.text), &m.name.text), m);
                    // A type replaces a default of its interface without `override`.
                    let replaceable = open && m.attrs.iter().any(|a| a.name == "virtual");
                    if m.is_override || t.kind == TypeKind::Interface || replaceable {
                        overridden.insert(&m.name.text);
                    }
                }
            }
            Item::Enum(_) | Item::Const(_) | Item::Test(_) => {}
        }
    }
    let stored = |p: &Param| p.attrs.iter().any(|a| a.name == "stored");
    // What each parameter is passed on to.
    let mut passed: HashMap<Span, Vec<Span>> = HashMap::new();
    for (&(owner, name), f) in &functions {
        // A call may run an override, which is free to keep it.
        if owner.is_some() && overridden.contains(name) {
            continue;
        }
        let Some(body) = &f.body else { continue };
        for p in f.params.iter().filter(|p| stored(p)) {
            if let Some(targets) = Uses::of(&p.name.text, body, owner, &functions) {
                passed.insert(p.name.span, targets);
            }
        }
    }
    let params = functions.values().flat_map(|f| &f.params);
    let marked: HashSet<Span> = params.filter(|p| stored(p)).map(|p| p.name.span).collect();
    loop {
        let keeps: Vec<Span> = passed
            .iter()
            .filter(|(_, to)| to.iter().any(|t| marked.contains(t) && !passed.contains_key(t)))
            .map(|(p, _)| *p)
            .collect();
        if keeps.is_empty() {
            break;
        }
        for p in keeps {
            passed.remove(&p);
        }
    }
    passed.into_keys().collect()
}

/// The uses of one parameter, and of the names `if let` gives it.
struct Uses<'a, 'f> {
    names: HashSet<&'a str>,
    owner: Option<&'a str>,
    functions: &'f HashMap<Key<'a>, &'a FnDecl>,
    /// Uses of the names, and those that are known not to keep.
    seen: usize,
    harmless: usize,
    /// Closures that `map`, `filter` and `sorted` run before they return.
    local: HashSet<Span>,
    targets: Vec<Span>,
    kept: bool,
}

impl<'a> Uses<'a, '_> {
    /// The parameters that `name` is passed to, or `None` when it may be kept.
    fn of(
        name: &'a str,
        body: &'a Block,
        owner: Option<&'a str>,
        functions: &HashMap<Key<'a>, &'a FnDecl>,
    ) -> Option<Vec<Span>> {
        let mut uses = Uses {
            names: HashSet::from([name]),
            owner,
            functions,
            seen: 0,
            harmless: 0,
            local: HashSet::new(),
            targets: Vec::new(),
            kept: false,
        };
        walk_block(body, &mut |node| {
            if let Node::Expr(e) = node {
                uses.visit(e);
            }
        });
        (!uses.kept && uses.seen == uses.harmless).then_some(uses.targets)
    }

    fn named(&self, e: &Expr) -> bool {
        match &e.kind {
            ExprKind::Ident(n, _) => self.names.contains(n.as_str()),
            ExprKind::Force(inner) | ExprKind::Cast(inner, _) => self.named(inner),
            _ => false,
        }
    }

    fn visit(&mut self, e: &'a Expr) {
        match &e.kind {
            ExprKind::Ident(n, _) if self.names.contains(n.as_str()) => self.seen += 1,
            ExprKind::Call(callee, args) => self.call(callee, args),
            ExprKind::Binary("==" | "!=", a, b) => {
                let null = |e: &Expr| matches!(e.kind, ExprKind::Null);
                self.harmless += usize::from(self.named(a) && null(b)) + usize::from(self.named(b) && null(a));
            }
            ExprKind::If { cond, .. } => {
                if let Cond::Let(alias, value) = &**cond {
                    if self.named(value) {
                        self.harmless += 1;
                        self.names.insert(&alias.text);
                    }
                }
            }
            // A closure that may be kept takes what it names with it.
            ExprKind::Closure(_, body) if !self.local.contains(&e.span) => {
                let mut mentions = false;
                walk_expr(body, &mut |node| {
                    if let Node::Expr(e) = node {
                        mentions |= self.named(e);
                    }
                });
                self.kept |= mentions;
            }
            _ => {}
        }
    }

    fn call(&mut self, callee: &'a Expr, args: &'a [Arg]) {
        if self.named(callee) {
            self.harmless += 1;
        }
        let target = match &callee.kind {
            ExprKind::Member { obj, name, .. } => {
                if matches!(name.text.as_str(), "map" | "filter" | "sorted") {
                    self.local.extend(args.iter().map(|a| a.value.span));
                }
                matches!(obj.kind, ExprKind::SelfExpr)
                    .then(|| self.functions.get(&(self.owner, name.text.as_str())))
                    .flatten()
            }
            // A method of `self` comes before a function of the same name.
            ExprKind::Ident(name, _) => self
                .owner
                .and_then(|o| self.functions.get(&(Some(o), name.as_str())))
                .or_else(|| self.functions.get(&(None, name.as_str()))),
            _ => None,
        };
        let Some(target) = target else { return };
        for (i, arg) in args.iter().enumerate() {
            if !self.named(&arg.value) {
                continue;
            }
            let param = match &arg.name {
                Some(n) => target.params.iter().find(|p| p.name.text == n.text),
                None => target.params.get(i),
            };
            if let Some(param) = param {
                self.harmless += 1;
                self.targets.push(param.name.span);
            }
        }
    }
}
