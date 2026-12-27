//! Generic declarations: what a type argument must be able to do, and whether
//! every use of a generic function or class gives it such a type.
//!
//! A function says what it needs in its constraints. A generic class says
//! nothing: what its members do with a type parameter is recorded while their
//! bodies are lowered, per member, because C++ only compiles the members of a
//! class template that are used. Uses of generic declarations from inside
//! other generic declarations pass the needs on until nothing changes.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Mutex, OnceLock, PoisonError};

use crate::ast::{Span, TypeKind};
use crate::diag::Diagnostic;
use crate::symbols::Symbols;
use crate::types::Ty;

/// Something a type must be able to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Equatable,
    Comparable,
    Hashable,
    Printable,
    /// What an `async fn` may be given: no object, or a QObject it can watch.
    Guardable,
    /// What it may be given inside a list and the like: no object.
    Plain,
    /// Conforms to the interface of that name.
    Interface(&'static str),
}

impl Kind {
    /// The constraint that the interface `name` is.
    pub fn interface(name: &str) -> Kind {
        // There are as many of these as interfaces in the program, and a
        // constraint is copied around like the built-in ones.
        static NAMES: OnceLock<Mutex<HashSet<&'static str>>> = OnceLock::new();
        let mut names = NAMES
            .get_or_init(Mutex::default)
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(known) = names.get(name) {
            return Kind::Interface(known);
        }
        let known: &'static str = Box::leak(name.into());
        names.insert(known);
        Kind::Interface(known)
    }

    /// The constraints a function can name.
    pub fn named(name: &str) -> Option<Kind> {
        match name {
            "Equatable" => Some(Kind::Equatable),
            "Comparable" => Some(Kind::Comparable),
            "Hashable" => Some(Kind::Hashable),
            "Printable" => Some(Kind::Printable),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Kind::Equatable => "Equatable",
            Kind::Comparable => "Comparable",
            Kind::Hashable => "Hashable",
            Kind::Printable => "Printable",
            Kind::Guardable => "Guardable",
            Kind::Plain => "Plain",
            Kind::Interface(name) => name,
        }
    }

    /// Whether a parameter constrained with `self` can do what `other` asks.
    pub fn implies(self, other: Kind) -> bool {
        self == other || other == Kind::Equatable && matches!(self, Kind::Comparable | Kind::Hashable)
    }

    /// Found from what `async` does, never written by the user.
    fn is_implicit(self) -> bool {
        matches!(self, Kind::Guardable | Kind::Plain)
    }
}

/// A function (`member` is empty) or a member of a generic class.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Body {
    pub decl: String,
    pub member: String,
}

impl Body {
    pub fn function(name: &str) -> Body {
        Body {
            decl: name.to_string(),
            member: String::new(),
        }
    }

    pub fn member(class: &str, member: &str) -> Body {
        Body {
            decl: class.to_string(),
            member: member.to_string(),
        }
    }

    fn is_function(&self) -> bool {
        self.member.is_empty()
    }

    fn shown(&self) -> String {
        match self.member.as_str() {
            "" => self.decl.clone(),
            member => format!("{}.{member}", self.decl),
        }
    }
}

/// What the body of a generic declaration does with one of its parameters.
#[derive(Clone, Debug)]
pub struct Need {
    pub owner: Body,
    pub param: String,
    pub kind: Kind,
    pub span: Span,
    /// The operation, for the message in a function: "`<`".
    pub what: String,
    /// The same as a clause, for the message about a class: "orders `T` values".
    pub why: String,
}

/// A generic declaration used with type arguments.
#[derive(Clone, Debug)]
pub struct Use {
    /// The generic declaration the use is in; `None` in other code.
    pub owner: Option<Body>,
    pub target: Body,
    pub args: Vec<Ty>,
    pub span: Span,
}

/// What `ty` needs of the type parameters in it so that it can do `kind`, or
/// the part of it that cannot.
pub fn reduce(sym: &Symbols, kind: Kind, ty: &Ty) -> Result<Vec<(String, Kind)>, Ty> {
    let mut out = Vec::new();
    collect(sym, kind, ty, &mut out)?;
    Ok(out)
}

fn collect(sym: &Symbols, kind: Kind, ty: &Ty, out: &mut Vec<(String, Kind)>) -> Result<(), Ty> {
    let fail = || Err(ty.clone());
    match (kind, ty) {
        (_, Ty::Error) => Ok(()),
        (_, Ty::Param(p)) => {
            out.push((p.clone(), kind));
            Ok(())
        }
        (Kind::Interface(i), Ty::Struct(n) | Ty::Object(n) | Ty::Class(n, _)) if sym.conforms(n, i) => Ok(()),
        (Kind::Interface(i), Ty::Interface(n)) if n == i => Ok(()),
        (Kind::Interface(_), Ty::Owned(t)) => collect(sym, kind, t, out),
        (Kind::Equatable, Ty::List(t) | Ty::Set(t) | Ty::Optional(t)) => collect(sym, kind, t, out),
        (Kind::Equatable, Ty::Map(k, v) | Ty::Result(k, v)) => {
            for part in [k, v] {
                if **part != Ty::Unit {
                    collect(sym, kind, part, out)?;
                }
            }
            Ok(())
        }
        (Kind::Equatable, t) if sym.comparable(t) => Ok(()),
        (Kind::Comparable, Ty::Int | Ty::IntN(_) | Ty::Float | Ty::Float32 | Ty::String) => Ok(()),
        (Kind::Comparable, Ty::Struct(n)) if sym.types.get(n).is_some_and(|t| t.ops.ordered && t.ops.eq) => Ok(()),
        (Kind::Hashable, Ty::Float | Ty::Float32) => fail(),
        (Kind::Hashable, Ty::List(t)) if t.has_param() => collect(sym, kind, t, out),
        (Kind::Hashable, t) if !t.has_param() && sym.is_hashable(t, &mut HashSet::new()) => Ok(()),
        (Kind::Printable, Ty::Int | Ty::IntN(_) | Ty::Float | Ty::Float32 | Ty::Bool | Ty::String) => Ok(()),
        (Kind::Guardable, Ty::Object(n)) if sym.is_qobject(n) => Ok(()),
        (Kind::Guardable, Ty::Optional(t)) => collect(sym, kind, t, out),
        (Kind::Guardable | Kind::Plain, Ty::Object(_) | Ty::Owned(_)) => fail(),
        (Kind::Guardable | Kind::Plain, Ty::List(t) | Ty::Set(t) | Ty::Optional(t)) => {
            collect(sym, Kind::Plain, t, out)
        }
        (Kind::Guardable | Kind::Plain, Ty::Map(k, v) | Ty::Result(k, v)) => {
            collect(sym, Kind::Plain, k, out)?;
            collect(sym, Kind::Plain, v, out)
        }
        (Kind::Guardable | Kind::Plain, Ty::Class(_, args)) => {
            args.iter().try_for_each(|t| collect(sym, Kind::Plain, t, out))
        }
        (Kind::Guardable | Kind::Plain, _) => Ok(()),
        _ => fail(),
    }
}

/// The type parameters of a generic declaration.
fn params_of(sym: &Symbols, node: &Body) -> Vec<String> {
    if node.is_function() {
        let generics = sym.functions.get(&node.decl).map(|f| f.generics.as_slice());
        generics.unwrap_or_default().iter().map(|g| g.name.clone()).collect()
    } else {
        sym.types
            .get(&node.decl)
            .map(|t| t.type_params.clone())
            .unwrap_or_default()
    }
}

fn substitute(ty: &Ty, params: &[String], args: &[Ty]) -> Ty {
    ty.map(&|t| match t {
        Ty::Param(p) => params.iter().position(|q| q == p).and_then(|i| args.get(i).cloned()),
        _ => None,
    })
}

/// Why a declaration needs something of a parameter.
#[derive(Clone)]
struct Reason {
    origin: Body,
    why: String,
}

type Needs = HashMap<Body, BTreeMap<(usize, Kind), Reason>>;

struct Solver<'a> {
    sym: &'a Symbols,
    needs: Needs,
}

impl Solver<'_> {
    /// Whether `node` is a function that names a constraint giving `kind`.
    fn declares(&self, node: &Body, param: usize, kind: Kind) -> bool {
        let generic = self.sym.functions.get(&node.decl).and_then(|f| f.generics.get(param));
        node.is_function() && generic.is_some_and(|g| g.constraints.iter().any(|c| c.implies(kind)))
    }

    fn add(&mut self, node: &Body, param: usize, kind: Kind, reason: Reason) -> bool {
        let needs = self.needs.entry(node.clone()).or_default();
        if needs.contains_key(&(param, kind)) {
            return false;
        }
        needs.insert((param, kind), reason);
        true
    }

    /// Passes the needs of what a generic body uses on to that body, until
    /// nothing changes. A function states its own, except for what `async`
    /// asks.
    fn propagate(&mut self, uses: &[Use]) {
        loop {
            let mut changed = false;
            for u in uses {
                let Some(owner) = &u.owner else { continue };
                let params = params_of(self.sym, owner);
                for ((slot, kind), reason) in self.needs.get(&u.target).cloned().unwrap_or_default() {
                    let Some(arg) = u.args.get(slot) else { continue };
                    let Ok(wanted) = reduce(self.sym, kind, arg) else {
                        continue;
                    };
                    for (name, kind) in wanted {
                        let Some(index) = params.iter().position(|p| *p == name) else {
                            continue;
                        };
                        if !owner.is_function() || kind.is_implicit() {
                            changed |= self.add(owner, index, kind, reason.clone());
                        }
                    }
                }
            }
            if !changed {
                return;
            }
        }
    }
}

/// Checks every need against the constraints of functions and every use
/// against the needs of what it uses. `reported` holds the places that already
/// have an error.
pub fn check(sym: &Symbols, needs: &[Need], uses: &[Use], reported: &[Diagnostic]) -> Vec<Diagnostic> {
    let mut errors = Vec::new();
    let mut solver = Solver {
        sym,
        needs: HashMap::new(),
    };
    for (name, f) in &sym.functions {
        let node = Body::function(name);
        for (i, generic) in f.generics.iter().enumerate() {
            let implicit = f.is_async.then_some(Kind::Guardable);
            for kind in generic.constraints.iter().copied().chain(implicit) {
                let reason = Reason {
                    origin: node.clone(),
                    why: String::new(),
                };
                solver.add(&node, i, kind, reason);
            }
        }
    }
    // A function is told once what it lacks, however often it needs it.
    let mut told = HashSet::new();
    for need in needs {
        let params = params_of(sym, &need.owner);
        let Some(index) = params.iter().position(|p| *p == need.param) else {
            continue;
        };
        // What no constraint names is asked of the callers.
        if need.owner.is_function() && !need.kind.is_implicit() {
            if !solver.declares(&need.owner, index, need.kind) {
                let message = format!("{} needs `{}: {}`", need.what, need.param, need.kind.name());
                if told.insert((&need.owner, message.clone())) {
                    errors.push(Diagnostic::new(message, need.span));
                }
            }
        } else {
            // Hashing is what the class does, not one of its members.
            let origin = match need.why.starts_with("uses ") {
                true => Body::function(&need.owner.decl),
                false => need.owner.clone(),
            };
            let reason = Reason {
                origin,
                why: need.why.clone(),
            };
            solver.add(&need.owner, index, need.kind, reason);
        }
    }
    solver.propagate(uses);
    let live = compiled(uses);
    for u in uses
        .iter()
        .filter(|u| u.owner.as_ref().is_none_or(|o| live.contains(o)))
    {
        let Some(wanted) = solver.needs.get(&u.target) else {
            continue;
        };
        for ((slot, kind), reason) in wanted {
            let Some(arg) = u.args.get(*slot) else { continue };
            match reduce(sym, *kind, arg) {
                Ok(params) => {
                    let Some(owner) = u.owner.as_ref().filter(|o| o.is_function()) else {
                        continue;
                    };
                    let own = params_of(sym, owner);
                    for (name, kind) in params {
                        let index = own.iter().position(|p| *p == name);
                        if kind.is_implicit() || index.is_some_and(|i| solver.declares(owner, i, kind)) {
                            continue;
                        }
                        let mut message = format!("`{}` needs `{name}: {}`", shown_use(sym, u), kind.name());
                        if !u.target.is_function() {
                            message += &format!(", because `{}` {}", origin(sym, u, reason), reason.why);
                        }
                        errors.push(Diagnostic::new(message, u.span));
                    }
                }
                Err(part) => {
                    let message = failure(sym, u, *slot, *kind, &part, reason);
                    errors.push(Diagnostic::new(message, construction(uses, u)));
                }
            }
        }
    }
    errors.extend(growing(sym, uses));
    errors.retain(|e| !reported.iter().any(|old| old.span == e.span));
    // One mistake at one place, however many members it breaks.
    errors.sort_by_key(|e| (e.span.file, e.span.start));
    errors.dedup_by_key(|e| e.span);
    errors
}

fn shown_use(sym: &Symbols, u: &Use) -> String {
    let is_class = sym.types.get(&u.target.decl).is_some_and(|t| t.kind == TypeKind::Class);
    if !is_class {
        return u.target.decl.clone();
    }
    let args: Vec<String> = u.args.iter().map(Ty::to_string).collect();
    format!("{}<{}>", u.target.decl, args.join(", "))
}

/// What a message says asks something: the declaration that does, unless it is
/// private to another module, and then the one that was used.
fn origin(sym: &Symbols, u: &Use, reason: &Reason) -> String {
    match sym.private_elsewhere(&reason.origin.decl) {
        true => u.target.shown(),
        false => reason.origin.shown(),
    }
}

fn failure(sym: &Symbols, u: &Use, slot: usize, kind: Kind, part: &Ty, reason: &Reason) -> String {
    let name = shown_use(sym, u);
    if kind.is_implicit() {
        let arg = u.args.get(slot).cloned().unwrap_or(Ty::Error);
        if reason.why.is_empty() {
            return format!(
                "`{name}` is `async` and cannot be given `{arg}`: an object may be deleted while the function waits"
            );
        }
        return format!(
            "`{name}` cannot be given `{arg}`, because `{}` {}",
            origin(sym, u, reason),
            reason.why
        );
    }
    if u.target.is_function() {
        let param = params_of(sym, &u.target).get(slot).cloned().unwrap_or_default();
        return format!("`{name}` needs `{param}: {}`, and `{part}` is not", kind.name());
    }
    format!(
        "`{name}` needs `{part}` to be `{}`, because `{}` {}",
        kind.name(),
        origin(sym, u, reason),
        reason.why
    )
}

/// Where the instance is made, which is where a class is told what it gets:
/// the construction with the same type arguments, or else the use itself.
fn construction(uses: &[Use], failed: &Use) -> Span {
    if failed.target.is_function() {
        return failed.span;
    }
    let made = uses.iter().find(|u| {
        u.target.decl == failed.target.decl
            && u.target.member == "init"
            && u.args == failed.args
            && u.owner == failed.owner
    });
    made.map_or(failed.span, |u| u.span)
}

/// The bodies that C++ compiles: every function, and the members of classes
/// that something outside them leads to. What an unused member does is never
/// an error.
fn compiled(uses: &[Use]) -> HashSet<&Body> {
    let mut live: HashSet<&Body> = uses.iter().filter(|u| u.owner.is_none()).map(|u| &u.target).collect();
    live.extend(uses.iter().filter_map(|u| u.owner.as_ref()).filter(|o| o.is_function()));
    loop {
        let found: Vec<&Body> = uses
            .iter()
            .filter(|u| u.owner.as_ref().is_some_and(|o| live.contains(o)) && !live.contains(&u.target))
            .map(|u| &u.target)
            .collect();
        if found.is_empty() {
            return live;
        }
        live.extend(found);
    }
}

/// A generic declaration that uses itself with a larger type argument would be
/// compiled by C++ without end.
fn growing(sym: &Symbols, uses: &[Use]) -> Option<Diagnostic> {
    type Slot = (Body, usize);
    let mut edges: HashMap<Slot, Vec<(Slot, bool, Span)>> = HashMap::new();
    let live = compiled(uses);
    for u in uses {
        let Some(owner) = u.owner.as_ref().filter(|o| live.contains(o)) else {
            continue;
        };
        for (i, param) in params_of(sym, owner).iter().enumerate() {
            for (j, arg) in u.args.iter().enumerate() {
                if substitute(arg, std::slice::from_ref(param), &[Ty::Unit]) == *arg {
                    continue;
                }
                // `T??` is `T?`, so asking for `T?` again does not grow.
                let same = match arg {
                    Ty::Optional(t) => **t == Ty::Param(param.clone()),
                    t => *t == Ty::Param(param.clone()),
                };
                let from = (owner.clone(), i);
                edges
                    .entry(from)
                    .or_default()
                    .push(((u.target.clone(), j), !same, u.span));
            }
        }
    }
    let mut larger: Vec<(&Slot, &Slot, Span)> = edges
        .iter()
        .flat_map(|(from, list)| list.iter().filter(|e| e.1).map(move |e| (from, &e.0, e.2)))
        .collect();
    larger.sort_by_key(|(_, _, span)| (span.file, span.start));
    for (from, to, span) in larger {
        let mut seen = HashSet::new();
        let mut stack = vec![to];
        while let Some(slot) = stack.pop() {
            if slot == from {
                let message = format!(
                    "`{}` calls itself with a larger type, which would never end",
                    from.0.shown()
                );
                return Some(Diagnostic::new(message, span));
            }
            if seen.insert(slot) {
                stack.extend(edges.get(slot).into_iter().flatten().map(|e| &e.0));
            }
        }
    }
    None
}
