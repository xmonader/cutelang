//! Top-level constants: what they may hold, and that none needs itself.

use super::*;

/// What a name in a body may run: a function, a method, or the defaults,
/// `init` and handlers of a type.
type Uses<'a> = HashMap<&'a str, Vec<&'a Expr>>;

#[derive(Default)]
struct Graph<'a> {
    constants: HashMap<&'a str, &'a ConstDecl>,
    /// Functions, methods and types, by name.
    code: Uses<'a>,
    blocks: HashMap<&'a str, Vec<&'a Block>>,
}

impl<'a> Graph<'a> {
    fn new(programs: &'a [Program]) -> Graph<'a> {
        let mut g = Graph::default();
        for item in programs.iter().flat_map(|p| &p.items) {
            match item {
                Item::Const(c) => {
                    g.constants.insert(&c.name.text, c);
                }
                Item::Fn(f) => g.function(f),
                Item::Type(t) => {
                    t.methods.iter().for_each(|m| g.function(m));
                    let defaults = t.fields.iter().filter_map(|f| f.default.as_ref());
                    g.code.entry(&t.name.text).or_default().extend(defaults);
                    let inits = t.inits.iter().filter_map(|i| i.body.as_ref());
                    let handlers = t.handlers.iter().map(|h| &h.body).chain(&t.deinit);
                    g.blocks.entry(&t.name.text).or_default().extend(inits.chain(handlers));
                }
                Item::Enum(_) | Item::Test(_) => {}
            }
        }
        g
    }

    fn function(&mut self, f: &'a FnDecl) {
        let defaults = f.params.iter().filter_map(|p| p.default.as_ref());
        self.code.entry(&f.name.text).or_default().extend(defaults);
        self.blocks.entry(&f.name.text).or_default().extend(&f.body);
    }

    /// The names that evaluating what `name` stands for may reach. A name is
    /// matched wherever it appears, so this can only find too much.
    fn reached(&self, name: &str, constant: bool) -> Vec<(&'a str, bool)> {
        let mut out = Vec::new();
        let mut visit = |node: Node<'a>| {
            let Node::Expr(e) = node else { return };
            let (used, member) = match &e.kind {
                ExprKind::Ident(n, _) => (n.as_str(), false),
                ExprKind::Member { name, .. } => (name.text.as_str(), true),
                _ => return,
            };
            if let Some((found, _)) = self.constants.get_key_value(used).filter(|_| !member) {
                out.push((*found, true));
            }
            if let Some((found, _)) = self.blocks.get_key_value(used) {
                out.push((*found, false));
            }
        };
        if constant {
            walk_expr(&self.constants[name].value, &mut visit);
        } else {
            for e in self.code.get(name).into_iter().flatten() {
                walk_expr(e, &mut visit);
            }
            for b in self.blocks.get(name).into_iter().flatten() {
                walk_block(b, &mut visit);
            }
        }
        out
    }

    /// The names on a way from the constant `start` back to itself.
    fn cycle(&self, start: &'a str) -> Option<Vec<&'a str>> {
        let mut seen = HashSet::new();
        let mut path = vec![(start, self.reached(start, true))];
        while let Some((_, next)) = path.last_mut() {
            let Some((name, constant)) = next.pop() else {
                path.pop();
                continue;
            };
            if constant && name == start {
                return Some(path.iter().map(|(n, _)| *n).chain([start]).collect());
            }
            if seen.insert((name, constant)) {
                path.push((name, self.reached(name, constant)));
            }
        }
        None
    }
}

impl Symbols {
    /// A constant is a value without objects, and computing it cannot need
    /// the constant itself.
    pub fn check_constants(&mut self, programs: &[Program]) {
        let graph = Graph::new(programs);
        let mut names: Vec<&&str> = graph.constants.keys().collect();
        names.sort_by_key(|n| {
            (
                graph.constants[**n].name.span.file,
                graph.constants[**n].name.span.start,
            )
        });
        let mut reported = HashSet::new();
        for name in names {
            let decl = graph.constants[*name];
            if let Some(info) = self.consts.get(*name) {
                if !self.is_plain_value(&info.ty, &mut HashSet::new()) {
                    let message = format!(
                        "a constant cannot be `{}`: it holds a value without objects, classes or functions",
                        info.ty
                    );
                    self.errors.push(Diagnostic::new(message, decl.ty.span));
                }
            }
            if reported.contains(*name) {
                continue;
            }
            if let Some(cycle) = graph.cycle(name) {
                let message = format!("the constant `{name}` needs itself: {}", cycle.join(" uses "));
                self.errors.push(Diagnostic::new(message, decl.name.span));
                reported.extend(cycle);
            }
        }
    }

    fn is_plain_value(&self, ty: &Ty, seen: &mut HashSet<String>) -> bool {
        match ty {
            Ty::Object(_)
            | Ty::Weak(_)
            | Ty::Owned(_)
            | Ty::Class(..)
            | Ty::WeakClass(_)
            | Ty::Interface(_)
            | Ty::Fn(_)
            | Ty::LocalFn(_)
            | Ty::Task(_) => false,
            Ty::List(t) | Ty::Set(t) | Ty::Optional(t) => self.is_plain_value(t, seen),
            Ty::Map(a, b) | Ty::Result(a, b) => self.is_plain_value(a, seen) && self.is_plain_value(b, seen),
            Ty::Struct(name) | Ty::Enum(name) => {
                if !seen.insert(name.clone()) {
                    return true;
                }
                let fields = self.types.get(name).filter(|t| !t.is_extern).map(|t| &t.fields);
                let mut held: Vec<Ty> = fields.into_iter().flatten().map(|f| f.ty.clone()).collect();
                let cases = self.enums.get(name).into_iter().flat_map(|e| &e.cases);
                held.extend(cases.flat_map(|c| &c.fields).map(|(_, t)| t.clone()));
                held.iter().all(|t| self.is_plain_value(t, seen))
            }
            _ => true,
        }
    }
}
