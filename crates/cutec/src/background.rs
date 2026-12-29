//! What may run in the background: which values may cross to a job, and which
//! bodies touch nothing that belongs to another thread.
//!
//! Everything is refused unless it is known to be safe. `lower.rs` marks each
//! name, member and call of a body with what it resolved to, only on the paths
//! that were looked at for this; `summary` then walks the body and takes a node
//! without such a mark as unsafe. The type of every value and variable has to be
//! one that may cross, so no object, class instance, interface value or stored
//! function can exist in a job. What a body calls is followed by `analyse`.

use std::collections::{HashMap, HashSet};
use std::mem::{discriminant, Discriminant};

use crate::ast::*;
use crate::resolve;
use crate::symbols::{Method, Ownership, Symbols, TypeInfo};
use crate::types::Ty;

/// A free function, or a member of a type: `(type, name)`. Overloads of a
/// method are one. `NEW` is all that creating and destroying a type runs.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct BodyKey {
    pub owner: Option<String>,
    pub name: String,
}

pub const NEW: &str = "<new>";
/// The owner of the key of a constant's initialiser.
const CONSTANT: &str = "<const>";

impl BodyKey {
    pub fn constant(name: &str) -> BodyKey {
        BodyKey {
            owner: Some(CONSTANT.to_string()),
            name: name.to_string(),
        }
    }

    pub fn new_of(ty: &str) -> BodyKey {
        BodyKey {
            owner: Some(ty.to_string()),
            name: NEW.to_string(),
        }
    }

    fn show(&self) -> String {
        let name = resolve::local(&self.name);
        match &self.owner {
            Some(owner) if owner == CONSTANT => name.to_string(),
            Some(owner) if name == NEW => format!("{}()", resolve::local(owner)),
            Some(owner) => format!("{}.{name}", resolve::local(owner)),
            None => name.to_string(),
        }
    }
}

/// What lowering found a node to be.
#[derive(Clone, Debug)]
pub enum Mark {
    /// Looked at, and safe in itself.
    Safe,
    /// Safe, and names a type rather than a value: `Error.Open` is not read.
    Scoped,
    /// Safe if this body is.
    Calls(BodyKey),
    /// Not safe: what it does, as in "it ..., which ...".
    Refused(String),
}

type Node = (Span, Discriminant<ExprKind>);

fn node(e: &Expr) -> Node {
    (e.span, discriminant(&e.kind))
}

/// What lowering records while it goes through one body.
#[derive(Default)]
pub struct Records {
    marks: HashMap<Node, Vec<Mark>>,
    /// Reasons that no node of the body carries: the type of a variable.
    pub refused: Vec<String>,
    /// Default values that were filled in here, which are part of the body.
    pub defaults: Vec<Expr>,
}

impl Records {
    pub fn mark(&mut self, at: Node, mark: Mark) {
        self.marks.entry(at).or_default().push(mark);
    }

    pub fn mark_ident(&mut self, at: Span, mark: Mark) {
        self.mark((at, discriminant(&ExprKind::Ident(String::new(), Vec::new()))), mark);
    }

    pub fn mark_member(&mut self, at: Span, mark: Mark) {
        let kind = ExprKind::Member {
            obj: Box::new(Expr {
                kind: ExprKind::Null,
                span: at,
            }),
            name: Name {
                text: String::new(),
                span: at,
            },
            optional: false,
        };
        self.mark((at, discriminant(&kind)), mark);
    }

    pub fn mark_call(&mut self, at: Span, mark: Mark) {
        let callee = Expr {
            kind: ExprKind::Null,
            span: at,
        };
        let kind = ExprKind::Call(Box::new(callee), Vec::new());
        self.mark((at, discriminant(&kind)), mark);
    }
}

/// What makes a body unsafe, or may.
#[derive(Clone, Debug)]
pub enum Step {
    Direct(String),
    Call(BodyKey),
}

/// What one body does, in the order it is written.
#[derive(Clone, Debug)]
pub struct Summary {
    pub key: BodyKey,
    pub steps: Vec<Step>,
}

/// A place that starts a job.
#[derive(Clone, Debug)]
pub struct Launch {
    pub at: Span,
    pub target: BodyKey,
    /// What the message says of the target.
    pub claim: &'static str,
}

/// What a value holds that may not cross.
#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Object(String),
    Class(String),
    Interface(String),
    Function,
    Qt(String),
    Other(String),
}

/// Why a type may not cross, and where in it that is.
#[derive(Clone, Debug)]
pub struct Blocked {
    pub kind: Kind,
    /// The outermost field or case on the way there, as `its field `cache``.
    pub place: Option<String>,
    /// Inside a list, set, map or `Result`.
    pub held: bool,
}

/// Where a value is: handed from one thread to another, or made and used by a
/// job, where it may refer to what the job made itself.
#[derive(Clone, Copy, PartialEq)]
pub enum Where {
    Crossing,
    Inside,
}

/// What of `ty` may not cross, or be had by a job.
pub fn blocked(sym: &Symbols, ty: &Ty, at: Where) -> Option<Blocked> {
    look(sym, ty, at, &mut HashSet::new())
}

fn look(sym: &Symbols, ty: &Ty, at: Where, seen: &mut HashSet<String>) -> Option<Blocked> {
    let here = |kind| {
        Some(Blocked {
            kind,
            place: None,
            held: false,
        })
    };
    let inside = |t: &Ty, seen: &mut HashSet<String>| look(sym, t, at, seen).map(|b| Blocked { held: true, ..b });
    let local = |n: &str| resolve::local(n).to_string();
    let inside_a_job = at == Where::Inside;
    // A type of the module or of Qt that a job may make and hold on to.
    let of_a_job = |name: &str| {
        inside_a_job
            && sym.types.get(name).is_some_and(|t| match t.is_extern {
                true => t.background || t.sendable || name == "QObject",
                false => t.kind != TypeKind::Interface,
            })
    };
    match ty {
        Ty::Error
        | Ty::Never
        | Ty::Unit
        | Ty::Null
        | Ty::EmptyList
        | Ty::EmptyMap
        | Ty::Int
        | Ty::IntN(_)
        | Ty::Float
        | Ty::Float32
        | Ty::Bool
        | Ty::String
        | Ty::Range => None,
        Ty::Optional(t) => look(sym, t, at, seen),
        Ty::List(t) | Ty::Set(t) => inside(t, seen),
        Ty::Map(k, v) | Ty::Result(k, v) => inside(k, seen).or_else(|| inside(v, seen)),
        Ty::Struct(name) => {
            let Some(info) = sym.types.get(name) else {
                return here(Kind::Other(local(name)));
            };
            if info.is_extern {
                let had = info.sendable || inside_a_job && info.background;
                return if had { None } else { here(Kind::Qt(local(name))) };
            }
            if !info.type_params.is_empty() {
                return here(Kind::Other(local(name)));
            }
            if !seen.insert(name.clone()) {
                return None;
            }
            info.fields.iter().find_map(|f| {
                let found = look(sym, &f.ty, at, seen)?;
                let place = format!("its field `{}`", f.name);
                Some(Blocked {
                    place: Some(place),
                    ..found
                })
            })
        }
        Ty::Enum(name) => {
            let Some(info) = sym.enums.get(name) else {
                return here(Kind::Other(local(name)));
            };
            // A constant of Qt is a number.
            if info.is_extern {
                return None;
            }
            if !seen.insert(name.clone()) {
                return None;
            }
            info.cases.iter().find_map(|c| {
                c.fields.iter().find_map(|(_, t)| {
                    let found = look(sym, t, at, seen)?;
                    let place = format!("its case `{}`", c.name);
                    Some(Blocked {
                        place: Some(place),
                        held: true,
                        ..found
                    })
                })
            })
        }
        Ty::QtEnum(_) | Ty::Flags(_) => None,
        Ty::Class(name, args) if of_a_job(name) => args.iter().find_map(|t| inside(t, seen)),
        Ty::Class(name, _) => here(Kind::Class(local(name))),
        Ty::WeakClass(t) if inside_a_job => look(sym, t, at, seen),
        Ty::WeakClass(t) => look(sym, t, at, seen).or_else(|| here(Kind::Other(ty.to_string()))),
        Ty::Object(name) | Ty::Weak(name) if of_a_job(name) => None,
        Ty::Object(name) | Ty::Weak(name) => here(Kind::Object(local(name))),
        Ty::Owned(t) if inside_a_job => look(sym, t, at, seen),
        Ty::Owned(t) => {
            let name = t.object().map(local).unwrap_or_else(|| t.to_string());
            here(Kind::Object(name))
        }
        // What a job holds behind an interface, it made.
        Ty::Interface(_) if inside_a_job => None,
        Ty::Interface(name) => here(Kind::Interface(local(name))),
        // Every function value of a job was made by it, from code that is
        // followed: none can cross.
        Ty::Fn(sig) | Ty::LocalFn(sig) if inside_a_job => {
            let mut parts = sig.params.iter().chain(std::iter::once(&*sig.ret));
            parts.find_map(|t| look(sym, t, at, seen))
        }
        Ty::Fn(_) | Ty::LocalFn(_) => here(Kind::Function),
        // What a generic body is given was checked where it was given.
        Ty::Param(_) if inside_a_job => None,
        Ty::Param(name) => here(Kind::Other(local(name))),
        // The job's own end of its stream.
        Ty::Sink(piece) if inside_a_job => blocked(sym, piece, Where::Crossing),
        Ty::Task(_) | Ty::Job(_) | Ty::Stream(..) | Ty::Sink(_) => here(Kind::Other(ty.to_string())),
    }
}

impl Blocked {
    /// As "it uses ...", for a value inside a job.
    pub fn used(&self) -> String {
        match &self.kind {
            Kind::Object(c) => format!("uses a `{c}`, which belongs to the thread that made it"),
            Kind::Class(c) => format!("uses a `{c}`, a class, which is not analysed in a job yet"),
            Kind::Interface(i) => format!("uses a `{i}`, an interface, which is not analysed in a job yet"),
            Kind::Function => "uses a stored function value, which nothing says what it touches".to_string(),
            Kind::Qt(t) => format!("uses a `{t}`, a Qt value, which is not marked safe there"),
            Kind::Other(t) => format!("uses a `{t}`, which is not analysed in a job yet"),
        }
    }

    /// The error for a value given to a job. `what` is the argument, `ty` its
    /// type.
    pub fn refusal(&self, what: &str, ty: &Ty) -> String {
        if self.kind == Kind::Function {
            return "a function value cannot go to the background: nothing says what it touches".to_string();
        }
        let shared = "which would be shared by two threads";
        if let Some(place) = &self.place {
            let outer = ty.without_null();
            let verb = if self.held { "holds" } else { "is" };
            let inner = match &self.kind {
                Kind::Class(c) => format!("a `{c}`, a class, {shared}"),
                Kind::Object(c) => format!("a `{c}`, which belongs to the thread that made it"),
                Kind::Interface(i) => format!("a `{i}`, an interface, {shared}"),
                Kind::Qt(t) => format!("a `{t}`, a Qt value that is not marked safe there"),
                Kind::Other(t) => format!("a `{t}`, which is not analysed in a job yet"),
                Kind::Function => unreachable!(),
            };
            return format!("`{outer}` cannot go to the background: {place} {verb} {inner}");
        }
        let why = match &self.kind {
            Kind::Object(c) if self.held => {
                format!("it holds a `{c}`, which belongs to the thread that made it; pass the values you need")
            }
            Kind::Object(c) => format!("a `{c}` belongs to the thread that made it; pass the values you need"),
            Kind::Class(c) if self.held => format!("it holds a `{c}`, a class, {shared}"),
            Kind::Class(c) => format!("`{c}` is a class, {shared}"),
            Kind::Interface(i) if self.held => format!("it holds a `{i}`, an interface value, {shared}"),
            Kind::Interface(i) => format!("`{i}` is an interface, whose value would be shared by two threads"),
            Kind::Qt(t) if self.held => format!("it holds a `{t}`, a Qt value that is not marked safe there"),
            Kind::Qt(t) => format!("a `{t}` is a Qt value that is not marked safe there"),
            Kind::Other(t) if self.held => format!("it holds a `{t}`, which is not analysed in a job yet"),
            Kind::Other(t) => format!("a `{t}` is not analysed in a job yet"),
            Kind::Function => unreachable!(),
        };
        format!("`{what}` cannot go to the background: {why}")
    }

    /// The error for the result of a job of the function `name`.
    pub fn result_refusal(&self, name: &str) -> String {
        let why = match &self.kind {
            Kind::Qt(t) | Kind::Object(t) if ["QPixmap", "QBitmap", "QIcon", "QCursor"].contains(&t.as_str()) => {
                return format!(
                    "a `{t}` cannot leave the background: it belongs to the main thread; return a `QImage`"
                );
            }
            Kind::Object(c) => format!("a `{c}` belongs to the thread that made it"),
            Kind::Class(c) => format!("`{c}` is a class, which would be shared by two threads"),
            Kind::Interface(i) => format!("`{i}` is an interface, which is not analysed in a job yet"),
            Kind::Function => "nothing says what a function value touches".to_string(),
            Kind::Qt(t) => format!("`{t}` is a Qt value that is not marked safe there"),
            Kind::Other(t) => format!("`{t}` is not analysed in a job yet"),
        };
        format!("the result of `{name}` cannot leave the background: {why}")
    }
}

/// Methods of `String` that Qt declares and that only work on the text they are
/// given.
const STRING_METHODS: &[&str] = &[
    "size",
    "length",
    "isEmpty",
    "split",
    "contains",
    "indexOf",
    "lastIndexOf",
    "count",
    "startsWith",
    "endsWith",
    "left",
    "right",
    "mid",
    "first",
    "last",
    "sliced",
    "chopped",
    "trimmed",
    "simplified",
    "toLower",
    "toUpper",
    "toCaseFolded",
    "replace",
    "remove",
    "append",
    "prepend",
    "insert",
    "repeated",
    "leftJustified",
    "rightJustified",
    "section",
    "toUtf8",
    "toLatin1",
    "toInt",
    "toFloat",
    "chop",
    "truncate",
    "isUpper",
    "isLower",
    "clear",
    "arg",
];

/// The types whose built-in methods change nothing but the value itself.
const VALUE_TYPES: &[&str] = &["String", "List", "Set", "Map", "Range"];

/// What a call of `method` is, to a job. `name` is how the source calls it: a
/// function by its qualified name.
pub fn callee_mark(sym: &Symbols, method: &Method, name: &str) -> Mark {
    let show = resolve::local(name);
    // The library checks what it marks, and an importer is checked against it.
    let promised = |what: &str| match method.job {
        Some(true) => Mark::Safe,
        _ => Mark::Refused(format!(
            "calls `{what}`, of a used module, which is not marked `@background`"
        )),
    };
    let Some(owner) = sym.types.get(&method.owner) else {
        return match () {
            _ if method.is_extern && method.job != Some(true) => {
                Mark::Refused(format!("calls `{show}`, which is not marked safe there"))
            }
            _ if method.is_extern => Mark::Safe,
            _ if !sym.is_own(method.def) => promised(show),
            _ => Mark::Calls(BodyKey {
                owner: None,
                name: name.to_string(),
            }),
        };
    };
    let shown = format!("{}.{show}", resolve::local(&method.owner));
    if method.is_extern {
        let built_in = !method.is_static && VALUE_TYPES.contains(&method.owner.as_str());
        // An argument of a type that may not be in a job is refused where it
        // is written.
        let harmless = method.call.is_some()
            || method.owner != "String"
            // A `const` member of `QString` only reads it.
            || (method.is_const || STRING_METHODS.contains(&name))
                && blocked(sym, &method.ret, Where::Crossing).is_none();
        // The allow list of the bindings: a mark of the member, or of its type
        // for what is not static. A result that Qt deletes later needs a loop.
        let marked = method.job != Some(false)
            && method.ret_ownership != Ownership::OwnedDeleteLater
            && (method.job == Some(true) || !method.is_static && owner.background);
        if built_in && harmless || marked {
            Mark::Safe
        } else {
            Mark::Refused(format!("calls `{shown}`, which is not marked safe there"))
        }
    } else if !sym.is_own(method.def) {
        promised(&shown)
    } else if sym.ctx.module.is_some()
        && sym.is_overridable(&method.owner, name)
        && !sym.marked_background(&method.owner, name)
    {
        Mark::Refused(format!(
            "calls `{shown}`, which an importer may replace: mark it `@background`"
        ))
    } else {
        Mark::Calls(BodyKey {
            owner: Some(method.owner.clone()),
            name: name.to_string(),
        })
    }
}

/// What creating a `name` is, to a job.
pub fn construction_mark(sym: &Symbols, name: &str, info: &TypeInfo) -> Mark {
    let show = resolve::local(name);
    if info.is_extern {
        // Which overload is taken is not known here, so one `@main` holds all.
        return match info.background && !info.inits.iter().any(|i| i.main) {
            true => Mark::Safe,
            false => Mark::Refused(format!("creates a `{show}`, which is not marked safe there")),
        };
    }
    match info.kind {
        TypeKind::Struct if sym.is_own(info.def) || info.fields.iter().all(|f| f.default.is_none()) => Mark::Safe,
        _ if !sym.is_own(info.def) => Mark::Refused(format!(
            "creates a `{show}` of a used module, which is not analysed in a job yet"
        )),
        _ => Mark::Calls(BodyKey::new_of(name)),
    }
}

// ----- what a body does -----

struct Walk<'a> {
    records: &'a Records,
    steps: Vec<Step>,
}

/// What a launch says of a function that may not run in a job.
pub const LAUNCHED: &str = "cannot run in the background";
/// And what a mark says of it.
pub const MARKED: &str = "is `@background`, but cannot run in the background";

/// A part of the source that a body consists of.
pub enum Piece<'a> {
    Block(&'a Block),
    Expr(&'a Expr),
    Handler(&'a Handler),
}

/// What the pieces of a body and the default values filled into it do. `first`
/// is what is known before: the signature, marks on the declaration, and what
/// else runs with it.
pub fn summary(key: BodyKey, records: &Records, pieces: &[Piece], first: Vec<Step>) -> Summary {
    let mut walk = Walk { records, steps: first };
    for piece in pieces {
        match piece {
            Piece::Block(b) => walk.block(b),
            Piece::Expr(e) => walk.expr(e),
            Piece::Handler(h) => walk.handler(h),
        }
    }
    for default in &records.defaults {
        walk.expr(default);
    }
    walk.steps.extend(records.refused.iter().cloned().map(Step::Direct));
    Summary { key, steps: walk.steps }
}

impl<'a> Walk<'a> {
    fn refuse(&mut self, what: impl Into<String>) {
        self.steps.push(Step::Direct(what.into()));
    }

    /// Takes over what was recorded for `e`. Returns whether it was looked at,
    /// and whether it names a type.
    fn marks(&mut self, e: &Expr) -> (bool, bool) {
        let (mut known, mut scoped) = (false, false);
        for mark in self.records.marks.get(&node(e)).into_iter().flatten() {
            match mark {
                Mark::Safe => known = true,
                Mark::Scoped => (known, scoped) = (true, true),
                Mark::Calls(key) => {
                    known = true;
                    self.steps.push(Step::Call(key.clone()));
                }
                Mark::Refused(why) => {
                    known = true;
                    self.steps.push(Step::Direct(why.clone()));
                }
            }
        }
        (known, scoped)
    }

    /// A name, member or call is safe only if lowering said so.
    fn need(&mut self, e: &Expr, known: bool) {
        if !known {
            let text = crate::lower::expr_text(e);
            self.refuse(format!("uses `{text}`, which is not analysed in a job yet"));
        }
    }

    fn block(&mut self, b: &Block) {
        for stmt in &b.stmts {
            match &stmt.kind {
                StmtKind::Let { init, .. } => self.expr(init),
                StmtKind::Assign { target, value, .. } => {
                    self.target(target);
                    self.expr(value);
                }
                StmtKind::Expr(e) | StmtKind::Return(Some(e)) => self.expr(e),
                StmtKind::Return(None) | StmtKind::Break | StmtKind::Continue => {}
                StmtKind::For { iter, body, .. } => {
                    self.expr(iter);
                    self.block(body);
                }
                StmtKind::While { cond, body } => {
                    self.expr(cond);
                    self.block(body);
                }
                StmtKind::On(handler) => self.handler(handler),
                StmtKind::Assert { .. } | StmtKind::AssertStops { .. } => {
                    self.refuse("uses `assert`, which only test code can")
                }
            }
        }
    }

    /// A signal of an object the job made, so what it runs is followed.
    fn handler(&mut self, h: &Handler) {
        for e in h.sender.iter().chain(&h.context) {
            self.expr(e);
        }
        self.block(&h.body);
    }

    /// The left side of an assignment.
    fn target(&mut self, e: &Expr) {
        let (known, scoped) = self.marks(e);
        match &e.kind {
            ExprKind::SelfExpr => {}
            ExprKind::Ident(..) => self.need(e, known),
            ExprKind::Member { obj, .. } => {
                self.need(e, known);
                if !scoped {
                    self.target(obj);
                }
            }
            ExprKind::Index(obj, index) => {
                self.target(obj);
                self.expr(index);
            }
            ExprKind::Force(inner) => self.target(inner),
            _ => self.refuse("assigns to what is not analysed in a job yet"),
        }
    }

    fn expr(&mut self, e: &Expr) {
        let (known, scoped) = self.marks(e);
        match &e.kind {
            ExprKind::Int(_) | ExprKind::Float(_) | ExprKind::Bool(_) | ExprKind::Null => {}
            // Its type was checked where it was lowered.
            ExprKind::SelfExpr => {}
            ExprKind::Str(parts) => {
                for part in parts {
                    if let StringPart::Expr(e) = part {
                        self.expr(e);
                    }
                }
            }
            ExprKind::Ident(..) => self.need(e, known),
            // Only ever what a method is called on, which the call was marked as.
            ExprKind::Super => {}
            ExprKind::Member { obj, .. } => {
                self.need(e, known);
                if !scoped {
                    self.expr(obj);
                }
            }
            ExprKind::Call(callee, args) => {
                self.need(e, known);
                match &callee.kind {
                    // What the name stands for is what the call was marked as.
                    ExprKind::Ident(..) => {}
                    ExprKind::Member { obj, .. } if !scoped => self.expr(obj),
                    ExprKind::Member { .. } => {}
                    _ => self.expr(callee),
                }
                for a in args {
                    self.expr(&a.value);
                }
            }
            ExprKind::Neg(e) | ExprKind::Not(e) | ExprKind::Try(e) | ExprKind::Force(e) => self.expr(e),
            ExprKind::Cast(inner, _) => {
                let found = matches!(&inner.kind, ExprKind::Call(f, _)
                    if matches!(&f.kind, ExprKind::Member { name, .. } if name.text == crate::ast::FIND_CHILD));
                let what = if found { "`findChild`" } else { "`as?`" };
                self.refuse(format!("uses {what}, which is not analysed in a job yet"))
            }
            ExprKind::Await(inner) if matches!(inner.kind, ExprKind::Background(_)) => {
                self.refuse("starts a job of its own")
            }
            ExprKind::Await(_) => self.refuse("uses `await`, and a job has no event loop"),
            ExprKind::Background(_) => self.refuse("starts a job of its own"),
            ExprKind::Index(a, b) | ExprKind::Binary(_, a, b) | ExprKind::Coalesce(a, b) => {
                self.expr(a);
                self.expr(b);
            }
            ExprKind::Range { lo, hi, .. } => {
                self.expr(lo);
                self.expr(hi);
            }
            ExprKind::If { cond, then, otherwise } => {
                match &**cond {
                    Cond::Expr(e) | Cond::Let(_, e) => self.expr(e),
                }
                self.block(then);
                if let Some(e) = otherwise {
                    self.expr(e);
                }
            }
            ExprKind::Match(e, arms) => {
                self.expr(e);
                for arm in arms {
                    self.expr(&arm.body);
                }
            }
            ExprKind::Block(b) => self.block(b),
            ExprKind::Closure(_, body) => self.expr(body),
            ExprKind::Array(items) => {
                for e in items {
                    self.expr(e);
                }
            }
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
}

// ----- over calls -----

/// For each launch whose function is not safe, where it is and why. A call of
/// a method that derived types override is a call of each of the `overrides`.
pub fn analyse(
    summaries: &[Summary],
    launches: &[Launch],
    overrides: &HashMap<BodyKey, Vec<BodyKey>>,
) -> Vec<(Span, String)> {
    let dispatched: Vec<(&BodyKey, Step)> = overrides
        .iter()
        .flat_map(|(base, versions)| versions.iter().map(move |v| (base, Step::Call(v.clone()))))
        .collect();
    let mut bodies: HashMap<&BodyKey, Vec<&Step>> = HashMap::new();
    for s in summaries {
        bodies.entry(&s.key).or_default().extend(&s.steps);
    }
    for (base, step) in &dispatched {
        if let Some(steps) = bodies.get_mut(base) {
            steps.push(step);
        }
    }
    // Why each unsafe body is: the first step that was found to be, which
    // makes the chains free of cycles.
    let mut why: HashMap<&BodyKey, &Step> = HashMap::new();
    loop {
        let before = why.len();
        for s in summaries {
            if why.contains_key(&s.key) {
                continue;
            }
            let found = bodies[&s.key].iter().copied().find(|step| match step {
                Step::Direct(_) => true,
                Step::Call(key) => why.contains_key(key) || !bodies.contains_key(key),
            });
            if let Some(step) = found {
                why.insert(&s.key, step);
            }
        }
        if why.len() == before {
            break;
        }
    }
    let unknown = "is not analysed in a job yet";
    let mut out = Vec::new();
    for launch in launches {
        let mut reason = String::new();
        let mut at = &launch.target;
        if !bodies.contains_key(at) {
            reason = format!("it {unknown}");
        } else if !why.contains_key(at) {
            continue;
        } else {
            reason.push_str("it ");
            loop {
                match why[at] {
                    Step::Direct(what) => {
                        reason.push_str(what);
                        break;
                    }
                    Step::Call(key) => {
                        reason.push_str(&format!("calls `{}`, which ", key.show()));
                        if !bodies.contains_key(key) {
                            reason.push_str(unknown);
                            break;
                        }
                        at = key;
                    }
                }
            }
        }
        let name = launch.target.show();
        out.push((launch.at, format!("`{name}` {}: {reason}", launch.claim)));
    }
    out
}
