//! Checks and lowers function bodies in one pass. Every expression yields a
//! `Val`: its Cute type and the C++ expression that computes it. Constructs
//! that need statements (`match`, `?`, `await`, blocks as values) append them
//! to the current buffer first, so `return` and `co_await` never end up inside
//! a helper lambda.

use crate::background::Mark;
use crate::generics::{Body, Kind};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::rc::Rc;

use crate::ast::*;
use crate::borrow::{join, Borrow, Flow, Owner, State, TEMPORARY};
use crate::deletes::{Acts, Framed, SELF};
use crate::diag::Diagnostic;
use crate::resolve;
use crate::symbols::*;
use crate::types::{sized_range, FnSig, Ty, SIZED_INTS};

mod closures;
mod generics;
mod jobs;
mod owned;
mod places;
mod testing;

use closures::{Expected, Stored, Want};

/// Prefix of buffer lines that carry a source offset instead of C++.
pub const LINE_MARK: char = '\u{1}';

#[derive(Clone, Debug)]
pub struct Val {
    pub code: String,
    pub ty: Ty,
    /// Safe to follow with `.` or an operator without parentheses.
    pub atom: bool,
    /// Names storage that lives on; reading an owned lvalue only borrows it.
    pub lvalue: bool,
    /// An object known to have `self` as its Qt parent.
    pub child_of_self: bool,
    pub borrow: Borrow,
    /// A local closure that refers to nothing around it, so it may be copied
    /// into a connection.
    captures_nothing: bool,
    /// For an `owned` field, or one unwrapped with `!`.
    field: Option<Rc<Field>>,
    /// For a stored closure: the class instances it keeps alive.
    strong: Vec<String>,
    /// The owner that `code` unwraps with `!`; empty when `code` is the owner.
    root: String,
    /// For an `owned` field: the object it belongs to.
    base: String,
    /// A `child` list: `for` over it skips elements that are gone.
    skips_dead: bool,
}

impl Val {
    pub fn new(code: impl Into<String>, ty: Ty) -> Val {
        Val {
            code: code.into(),
            ty,
            atom: true,
            lvalue: false,
            child_of_self: false,
            borrow: Borrow::default(),
            captures_nothing: false,
            field: None,
            strong: Vec::new(),
            root: String::new(),
            base: String::new(),
            skips_dead: false,
        }
    }

    fn compound(code: impl Into<String>, ty: Ty) -> Val {
        Val {
            atom: false,
            ..Val::new(code, ty)
        }
    }

    fn place(code: impl Into<String>, ty: Ty) -> Val {
        Val {
            lvalue: true,
            ..Val::new(code, ty)
        }
    }

    fn error() -> Val {
        Val::new("0", Ty::Error)
    }

    /// Code usable as an operand.
    pub fn op(&self) -> String {
        if self.atom {
            self.code.clone()
        } else {
            format!("({})", self.code)
        }
    }

    /// `.` or `->`, depending on the representation.
    fn dot(&self) -> String {
        if !(self.ty.is_pointer() || matches!(self.ty, Ty::Owned(_))) {
            return format!("{}.", self.op());
        }
        // `Owned` and `Child` have an arrow of their own, with the same check.
        let code = self.op();
        if code.starts_with("new ") {
            return format!("({code})->");
        }
        format!("{}->", code.strip_suffix(".get()").unwrap_or(&code))
    }
}

#[derive(Clone, Debug)]
struct Var {
    name: String,
    cname: String,
    ty: Ty,
    mutable: bool,
    /// Buffer index of the declaration, to mark it when it is never read.
    decl: Option<usize>,
    used: bool,
    state: State,
    /// How long what it refers to must live: the number of open scopes where
    /// the variable, or the longest-lived other name of its value, lives.
    limit: usize,
    is_param: bool,
    /// Generic objects that may be the same one share a group.
    group: usize,
    /// A C++ reference to what `match` looks at: moving it moves that.
    part_of: Option<String>,
    /// It names part of a value that another still has: it cannot be moved.
    stays: bool,
    /// A closure refers to it: it cannot give away what cannot be copied.
    captured: bool,
    /// A `match` on it is under way, whose bindings refer into it.
    matched: bool,
    /// Stored as a reference that reads as null after deletion.
    weak: bool,
    child_of_self: bool,
    /// The class instances in it came from a function or method, so somebody
    /// else may keep them.
    lent: bool,
    /// A function or method returned what it holds.
    from_call: bool,
    /// For a closure: it refers to nothing around it.
    captures_nothing: bool,
    def: Span,
}

#[derive(Clone, Debug)]
struct Frame {
    /// `Some` for closures that outlive the statement; lists the C++ names of
    /// the objects they capture unchecked: the sender and the context.
    allowed: Option<Vec<String>>,
    /// `Some` for a closure that holds what it captured.
    stored: Option<Stored>,
    /// C++ name and initialiser of each capture.
    captures: Vec<(String, String)>,
    /// Captured QObjects that a coroutine must not outlive.
    watched: Vec<String>,
    uses_this: bool,
    /// The body names a variable declared outside the closure.
    uses_outer: bool,
    /// Uses a closure from outside that captures nothing.
    uses_closure: bool,
    /// What the returned value depends on.
    returned: Borrow,
}

#[derive(Clone, Debug, Default)]
struct Scope {
    vars: Vec<Var>,
    closure: Option<Frame>,
}

#[derive(Clone, Copy)]
pub enum Sink {
    Discard,
    Return,
    Slot(usize),
}

/// An instance of a class as one body names it.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Who {
    Me,
    /// By where the local is declared.
    Local(Span),
}

/// `keeper.field = closure` where the closure keeps `kept` alive.
#[derive(Clone)]
struct Hold {
    keeper: Who,
    kept: Who,
    link: Link,
}

/// The branches of one `if` or `match`, of which one runs.
struct Branches {
    /// Where each stands, and whether nothing after it runs once it has.
    arms: Vec<(Span, bool)>,
}

impl Branches {
    /// Whether what stands at `a` rules out what stands at `b`, further down.
    fn part(&self, a: Span, b: Span) -> bool {
        let arm_of = |at: Span| {
            let holds = |s: &Span| s.file == at.file && s.start <= at.start && at.end <= s.end;
            self.arms.iter().position(|(s, _)| holds(s))
        };
        let end = self.arms.last().map_or(0, |(s, _)| s.end);
        match (arm_of(a), arm_of(b)) {
            (Some(i), Some(j)) => i != j,
            (Some(i), None) => self.arms[i].1 && b.start >= end,
            _ => false,
        }
    }
}

/// The assignment behind one `Hold`.
#[derive(Clone)]
pub struct Link {
    pub class: String,
    pub field: String,
    pub at: Span,
    /// As the source writes it.
    pub place: String,
}

/// Assignments that together keep instances alive for good.
pub struct Cycle(pub Vec<Link>);

struct Slot {
    name: String,
    ty: Option<Ty>,
    /// `ty` comes from the branches: a later one may widen it.
    inferred: bool,
    depth: usize,
    borrow: Borrow,
}

/// Paths out of a loop body.
#[derive(Default)]
struct LoopFlow {
    breaks: Option<Flow>,
    continues: Option<Flow>,
}

/// A property read by a binding.
#[derive(Clone, Debug, PartialEq)]
pub struct Dep {
    pub sender: String,
    pub signal: String,
}

#[derive(Clone, Default)]
pub struct Ctx {
    pub self_ty: Option<String>,
    pub type_params: Vec<String>,
    /// The closure's type was written, so it may use `?` and return early.
    pub typed_closure: bool,
    /// Inside a closure that may run at any later time.
    pub in_stored: bool,
    /// `init` or `deinit`, where a stored closure cannot use `self` of a class.
    pub self_forbidden: Option<&'static str>,
    /// The interfaces that constrain type parameters: `(parameter, interface)`.
    pub bounds: Vec<(String, String)>,
    /// Where each of them is declared.
    pub param_defs: Vec<(String, Span)>,
    /// The generic declaration whose body is lowered, which records what it
    /// needs of its type parameters.
    pub owner: Option<crate::generics::Body>,
    /// `None` while the return type of a closure is still being inferred.
    pub ret: Option<Ty>,
    /// The C++ function returns the owned object as a plain pointer.
    pub releases_ret: bool,
    /// QML can receive the returned object, which C++ keeps owning.
    pub keeps_ret: bool,
    /// QML can receive the released object, and owns it then.
    pub gives_ret: bool,
    /// The C++ function returns a borrowed object as a checked reference.
    pub checked_ret: bool,
    /// An `async` body hands out a plain pointer while a local of it can still
    /// delete the object, so it declares a `cute::Returning`.
    pub returning: bool,
    /// The C++ function returns containers with plain pointers.
    pub raw_ret: bool,
    pub is_async: bool,
    pub in_handler: bool,
    pub in_closure: bool,
    pub in_init: bool,
    pub in_deinit: bool,
    /// The coroutine has a `cute_guard` to check after every wait.
    pub guarded: bool,
    /// The body of a method or handler that can check whether `self` is still
    /// there, which `self` as `SELF` stands for until `frame_self` decides.
    pub running: bool,
    /// The body of an object's `init`, which can delete what it builds.
    pub building: bool,
    /// A handler that Qt does not disconnect when `self` goes: it holds `self`
    /// as a checked reference, `cute_self`.
    pub self_checked: bool,
    /// The body of a `test`, `setup`, `cleanup` or `test fn`.
    pub in_test: bool,
    /// The body of a `main` that is not `async`.
    pub in_main: bool,
    /// ... and not of a handler inside one, so an `assert` may throw.
    pub may_assert: bool,
    /// Inside `setup` or `cleanup`.
    pub in_fixture: bool,
    /// Inside the block of an `assert stops`.
    pub in_stops: bool,
    /// Inside a declaration marked `@unchecked`, which may use Qt threads.
    pub unchecked: bool,
    /// The declaration that such a mark would go on.
    pub marker: String,
    /// One entry per enclosing loop: whether it contains a `break`.
    loops: Vec<bool>,
}

/// What follows every `await` of a coroutine with a `cute_guard`.
/// Marks an awaited job whose result is nullable already.
const FLATTEN: &str = "\u{4}";
const GUARD_CHECK: &str = "co_await cute_guard.alive();";

/// C++ namespace of the module's functions: `clock` or `tr` as a global name
/// would clash with the C library or with members of QObject.
pub const FUNCTIONS: &str = "cute_fn";
/// The namespace of the functions that give the constants.
pub const CONSTANTS: &str = "cute_const";

struct Checkpoint {
    errors: usize,
    refs: usize,
    deps: Option<Vec<Dep>>,
    scopes: Vec<Scope>,
    effects: usize,
    borrow: Borrow,
    needs: usize,
    uses: usize,
}

/// Fills type arguments into a member's type.
type TypeMap = Box<dyn Fn(&Ty) -> Ty>;

/// Where an assignment goes.
enum Target {
    Place {
        code: String,
        ty: Ty,
        after: Vec<String>,
    },
    Prop {
        recv: String,
        field: Rc<Field>,
    },
    /// A slot of an owned list or map: assigning deletes what was there.
    Element {
        list: String,
        index: String,
        class: String,
        is_map: bool,
    },
}

pub struct Lowerer<'a> {
    pub sym: &'a Symbols,
    pub errors: Vec<Diagnostic>,
    /// Use site to definition site, for the language server.
    pub refs: Vec<(Span, Span)>,
    pub buf: Vec<String>,
    pub ctx: Ctx,
    pub headers: BTreeSet<String>,
    /// C++ declarations of the own constants named so far, by how C++ calls them.
    pub constants: BTreeMap<String, String>,
    pub uses_async: bool,
    /// The application classes constructed in a program with `async fn main`,
    /// whose `main` creates the object.
    pub applications: HashSet<String>,
    /// Generated code calls the QML part of the runtime.
    pub uses_qml_runtime: bool,
    /// The methods and signals that have another name for Cute code.
    pub qml: Option<&'a crate::qml::Interface>,
    pub checked: bool,
    /// Type parameters of generic classes that are used as keys somewhere in
    /// the class, also in a method body.
    pub key_uses: HashSet<(String, String)>,
    /// Files of the modules used whose declarations the C++ names.
    pub used_files: BTreeSet<usize>,
    /// Modules used whose template bodies the C++ instantiates.
    pub used_templates: BTreeSet<String>,
    /// The generic classes created, with their type arguments.
    pub instances: Vec<(String, Vec<Ty>, Span)>,
    /// What generic bodies do with their type parameters.
    pub needs: Vec<crate::generics::Need>,
    /// The types of the arguments of generic calls, by where they are. Without
    /// this, every level of nested calls lowers its arguments twice.
    probed: HashMap<(usize, usize, usize), Ty>,
    /// The same for closures, by what their parameters were taken to be.
    probed_closures: HashMap<(usize, usize, Vec<Ty>), Ty>,
    /// The closure being probed is the body of an `async fn(...)`.
    probe_async: bool,
    /// The generic functions and members of generic classes that are used.
    pub uses: Vec<crate::generics::Use>,
    /// `cpp` spells containers with plain pointers.
    raw_types: bool,
    /// The next closure is connected to a signal that passes plain pointers.
    raw_handler: bool,
    /// The assigned value runs code, so an index in the target is stored first.
    hold_index: bool,
    /// The element that is read next is changed through a pointer.
    to_change: bool,
    scopes: Vec<Scope>,
    slots: Vec<Slot>,
    counter: usize,
    /// How many `await`s have been lowered.
    awaits: usize,
    /// The last `removeItem` of a named item: where its method name is, the
    /// item and the method. `discard` marks the name when nothing keeps it.
    removes: Option<(Span, String, String)>,
    /// Calls lowered so far that may change something or be observed.
    effects: usize,
    /// What the expression being lowered depends on so far.
    borrow: Borrow,
    /// What the borrowed arguments of the last call depend on.
    given: Borrow,
    /// The part of `given` that nothing checks at run time.
    given_raw: Borrow,
    /// Owners replaced so far, in order.
    replaced: Vec<String>,
    /// The local variable whose object the next stored arguments go to.
    keeper: Option<String>,
    /// Where closures were written that keep instances alive, and which.
    kept: Vec<(Span, Vec<String>)>,
    /// Fields that closures of this function may replace.
    closure_effects: Vec<String>,
    /// The handler that is lowered next outlives `self`.
    weak_handler: bool,
    /// What the body that is being lowered does that may delete.
    pub acts: Acts,
    /// What the body being lowered does, for jobs; `None` outside the bodies
    /// that can run in one.
    pub job: Option<crate::background::Records>,
    pub summaries: Vec<crate::background::Summary>,
    pub launches: Vec<crate::background::Launch>,
    /// The `child var` fields that a binding reads through, and the places that
    /// give one another object once bindings run: class, field and where.
    pub bound_through: Vec<(String, String, Span)>,
    /// Who is another name of whom, and which instance a stored closure in a
    /// field keeps alive, in the body being lowered.
    aliases: HashMap<Who, Who>,
    holds: Vec<Hold>,
    /// The branches of each `if` and `match` of the body.
    branches: Vec<Branches>,
    /// How many `break` and `continue` were seen: they leave a branch for what
    /// stands after it.
    jumps: usize,
    /// Instances whose function fields keep each other alive, and every
    /// assignment to a function field, which may end such a cycle.
    pub cycles: Vec<Cycle>,
    pub fn_assigns: Vec<(String, String, Span)>,
    pub child_moves: Vec<(String, String, Span)>,
    /// The call that is being lowered.
    call_at: Span,
    /// The expression that the `await` being lowered waits for.
    awaited: Option<Span>,
    /// Generated code uses `cute/background.h`.
    pub uses_jobs: bool,
    /// That of each body by name, and those that may have to check `self`.
    pub bodies: Vec<(String, Acts)>,
    /// The methods of structs once more, as `Struct.method`: which method a
    /// call on a struct reaches is known, where a bare name stands for all.
    pub struct_bodies: Vec<(String, Acts)>,
    pub frames: Vec<Framed>,
    /// Spill the arguments too when one of them has effects.
    hold_args: bool,
    /// The object on the way to a place is read once: a method that changes
    /// the place may give the name of that object another one.
    hold_object: bool,
    /// The span of the call that is a whole statement, whose result nothing
    /// reads.
    discarded: Option<Span>,
    /// What keeps the elements alive that the next closure is given.
    elements: Option<Borrow>,
    /// The one place where `super.init` may stand, and what it was given.
    /// The `self` lowered next is only used to reach a member.
    member_of_self: bool,
    /// How often `self` was needed.
    this_uses: usize,
    /// The list lowered next is handed over together with its objects.
    gives_elements: bool,
    pub super_init_at: Option<Span>,
    pub base_args: Option<String>,
    loop_flows: Vec<LoopFlow>,
    /// C++ variables of new objects that go at the end of the statement.
    temporaries: Vec<String>,
    /// Set while lowering a tree binding.
    pub deps: Option<Vec<Dep>>,
    /// Bound properties of the current object and where they are bound.
    pub bound: HashMap<String, Span>,
    /// Set while lowering the condition of an `assert`.
    comparison: Option<testing::Comparison>,
}

fn has_zero(ty: &Ty) -> bool {
    match ty {
        Ty::Object(_) | Ty::Class(..) | Ty::Enum(_) | Ty::Struct(_) | Ty::Param(_) | Ty::Result(..) => false,
        // Calling one that was never set stops the program.
        Ty::Fn(_) => false,
        Ty::Owned(t) => matches!(**t, Ty::Optional(_)),
        _ => true,
    }
}

/// What a Qt thread without the mark is refused with.
pub fn unchecked_needed(marker: &str) -> String {
    format!("nothing checks what a Qt thread touches: use `background`, or mark `{marker}` with `@unchecked`")
}

pub fn quote(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            // `??!` and friends are trigraphs.
            '?' if out.ends_with('?') => out.push_str("\\?"),
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 || c as u32 == 0x7f => out.push_str(&format!("\\{:03o}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// `Int` is `qint64`, but a bare C++ literal is an `int`, so arithmetic on two
/// of them would overflow at 32 bits.
fn int_literal(v: i64) -> String {
    if v == i64::MIN {
        "std::numeric_limits<qint64>::min()".into()
    } else {
        format!("{v}LL")
    }
}

/// The number that `int_literal` wrote, with or without a minus sign.
fn literal_value(code: &str) -> Option<i128> {
    if code == int_literal(i64::MIN) {
        return Some(i64::MIN.into());
    }
    code.strip_suffix("LL")?.parse().ok()
}

/// Code for a place whose type is known, where the suffix is only noise.
pub fn plain_literal(code: &str) -> &str {
    match code.strip_suffix("LL") {
        Some(digits) if digits.trim_start_matches('-').parse::<i32>().is_ok() => digits,
        _ => code,
    }
}

/// `T?` in a generic class: null or `std::optional`, depending on `T`.
/// Whether giving up a value of this type can run a `deinit` or delete an
/// object.
fn runs_on_drop(ty: &Ty) -> bool {
    match ty {
        Ty::Int | Ty::IntN(_) | Ty::Float | Ty::Float32 | Ty::Bool | Ty::String | Ty::Range => false,
        Ty::List(t) | Ty::Set(t) | Ty::Optional(t) => runs_on_drop(t),
        Ty::Map(k, v) => runs_on_drop(k) || runs_on_drop(v),
        _ => true,
    }
}

/// The receiver of a member of `self`.
fn is_self(recv: &str) -> bool {
    matches!(recv.strip_suffix("->"), Some("this" | "cute_self.get()" | SELF))
}

/// The type an element of a weak list, `weak T?`, has when it is read.
/// Whether a method that changes a `ty` changes the variable that holds it.
fn is_value(ty: &Ty) -> bool {
    matches!(ty, Ty::String | Ty::List(_) | Ty::Map(..) | Ty::Set(_) | Ty::Struct(_))
}

/// The types whose `+=` adds to the buffer they have.
pub(crate) fn grows_in_place(ty: &Ty) -> bool {
    matches!(ty, Ty::String | Ty::List(_)) && !ty.owns_elements() || matches!(ty, Ty::Struct(n) if n == "QByteArray")
}

/// Whether `code` reads out of a value through a reference.
fn reads_reference(code: &str) -> bool {
    [
        "cute::at(",
        "cute::item(",
        "cute::entry(",
        "cute::unwrap(",
        "cute::held(",
    ]
    .iter()
    .any(|call| code.contains(call))
}

fn as_read(ty: &Ty) -> Ty {
    match ty {
        Ty::Weak(n) => Ty::Object(n.clone()).optional(),
        t => t.clone(),
    }
}

fn is_generic(ty: &Ty) -> bool {
    matches!(ty, Ty::Optional(t) if matches!(**t, Ty::Param(_)))
}

fn is_word(code: &str) -> bool {
    !code.is_empty() && code.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn is_number(code: &str) -> bool {
    code.starts_with(|c: char| c.is_ascii_digit()) && code.chars().all(|c| c.is_ascii_alphanumeric() || c == '.')
}

/// Whether evaluating `e` may run code that changes something.
fn may_have_effects(e: &Expr) -> bool {
    let mut found = false;
    walk_expr(e, &mut |node| {
        if let Node::Expr(e) = node {
            found |= matches!(
                e.kind,
                ExprKind::Call(..)
                    | ExprKind::Block(_)
                    | ExprKind::If { .. }
                    | ExprKind::Match(..)
                    | ExprKind::Await(_)
                    | ExprKind::Background(_)
            );
        }
    });
    found
}

/// How a borrow records the object that `e` is.
fn base_text(e: &Expr) -> String {
    match e.kind {
        ExprKind::SelfExpr => String::new(),
        _ => expr_text(e).trim_start_matches("self.").to_string(),
    }
}

/// Names storage, so a change through it is not lost.
fn is_place(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Force(inner) | ExprKind::Index(inner, _) => is_place(inner),
        ExprKind::Ident(..) | ExprKind::Member { .. } | ExprKind::SelfExpr => true,
        _ => false,
    }
}

/// An empty text that a program writes. `QString()` is Qt's null string, which
/// is another value to Qt SQL, JSON and settings.
pub const EMPTY_TEXT: &str = "QStringLiteral(\"\")";

fn qstring(s: &str) -> String {
    format!("QStringLiteral({})", quote(s))
}

impl<'a> Lowerer<'a> {
    pub fn new(sym: &'a Symbols, checked: bool) -> Lowerer<'a> {
        Lowerer {
            sym,
            errors: Vec::new(),
            refs: Vec::new(),
            buf: Vec::new(),
            ctx: Ctx::default(),
            headers: BTreeSet::new(),
            constants: BTreeMap::new(),
            uses_async: false,
            applications: HashSet::new(),
            uses_qml_runtime: false,
            qml: None,
            checked,
            key_uses: HashSet::new(),
            used_files: BTreeSet::new(),
            used_templates: BTreeSet::new(),
            instances: Vec::new(),
            needs: Vec::new(),
            uses: Vec::new(),
            probed: HashMap::new(),
            probed_closures: HashMap::new(),
            probe_async: false,
            raw_types: false,
            raw_handler: false,
            hold_index: false,
            to_change: false,
            scopes: Vec::new(),
            slots: Vec::new(),
            counter: 0,
            awaits: 0,
            removes: None,
            effects: 0,
            borrow: Borrow::default(),
            given: Borrow::default(),
            given_raw: Borrow::default(),
            replaced: Vec::new(),
            keeper: None,
            kept: Vec::new(),
            closure_effects: Vec::new(),
            weak_handler: false,
            job: None,
            summaries: Vec::new(),
            launches: Vec::new(),
            bound_through: Vec::new(),
            aliases: HashMap::new(),
            holds: Vec::new(),
            branches: Vec::new(),
            jumps: 0,
            cycles: Vec::new(),
            fn_assigns: Vec::new(),
            child_moves: Vec::new(),
            call_at: Span {
                file: 0,
                start: 0,
                end: 0,
            },
            uses_jobs: false,
            awaited: None,
            acts: Acts::default(),
            bodies: Vec::new(),
            struct_bodies: Vec::new(),
            frames: Vec::new(),
            hold_args: false,
            hold_object: false,
            discarded: None,
            elements: None,
            member_of_self: false,
            this_uses: 0,
            gives_elements: false,
            super_init_at: None,
            base_args: None,
            loop_flows: Vec::new(),
            temporaries: Vec::new(),
            deps: None,
            bound: HashMap::new(),
            comparison: None,
        }
    }

    pub fn error(&mut self, message: impl Into<String>, span: Span) {
        let diag = Diagnostic::new(message, span);
        let repeated = self
            .errors
            .iter()
            .any(|d| d.span == diag.span && d.message == diag.message);
        if !repeated && !self.follows_from_a_reported_null(&diag) {
            self.errors.push(diag);
        }
    }

    /// Once a step is reported as possibly null, lowering goes on as if it
    /// were not, so what follows it looks like it can never be null. The author
    /// meant otherwise, and is told one thing.
    fn follows_from_a_reported_null(&self, diag: &Diagnostic) -> bool {
        let within = |d: &Diagnostic| {
            d.span.file == diag.span.file && d.span.start >= diag.span.start && d.span.end <= diag.span.end
        };
        diag.message.contains("is never null")
            && self
                .errors
                .iter()
                .any(|d| d.message.ends_with("may be null") && within(d))
    }

    fn fail(&mut self, message: impl Into<String>, span: Span) -> Val {
        self.error(message, span);
        Val::error()
    }

    pub fn emit(&mut self, line: impl Into<String>) {
        self.buf.push(line.into());
    }

    fn fresh(&mut self) -> String {
        self.counter += 1;
        format!("cute_t{}", self.counter)
    }

    /// Runs `f` with an empty buffer and returns what it emitted.
    pub fn capture<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> (Vec<String>, R) {
        let outer = std::mem::take(&mut self.buf);
        let result = f(self);
        (std::mem::replace(&mut self.buf, outer), result)
    }

    /// Type of an expression, without keeping any effect of lowering it.
    fn probe(&mut self, expr: &Expr) -> Ty {
        let before = self.checkpoint();
        let (_, val) = self.capture(|s| s.expr(expr, None));
        self.roll_back(before);
        val.ty
    }

    fn checkpoint(&self) -> Checkpoint {
        Checkpoint {
            errors: self.errors.len(),
            refs: self.refs.len(),
            deps: self.deps.clone(),
            scopes: self.scopes.clone(),
            effects: self.effects,
            borrow: self.borrow.clone(),
            needs: self.needs.len(),
            uses: self.uses.len(),
        }
    }

    /// Forgets everything lowering did since the checkpoint.
    fn roll_back(&mut self, to: Checkpoint) {
        self.errors.truncate(to.errors);
        self.refs.truncate(to.refs);
        self.deps = to.deps;
        self.scopes = to.scopes;
        self.effects = to.effects;
        self.borrow = to.borrow;
        self.needs.truncate(to.needs);
        self.uses.truncate(to.uses);
    }

    // ----- C++ names -----

    /// Records that the C++ names a declaration of a module that is used.
    pub fn note_use(&mut self, name: &str) {
        if !name.contains('.') {
            return;
        }
        if let Some(def) = self.sym.def_of(name).filter(|d| !self.sym.is_own(*d)) {
            self.used_files.insert(def.file);
        }
    }

    pub fn function_ref(&mut self, name: &str) -> String {
        self.note_use(name);
        self.sym.function_ref(name)
    }

    pub fn use_type(&mut self, name: &str) -> String {
        self.note_use(name);
        match self.sym.types.get(name) {
            Some(t) => {
                if let Some(h) = &t.header {
                    self.headers.insert(h.clone());
                }
                if t.is_extern {
                    t.cpp_name.clone()
                } else {
                    self.sym.global_name(name)
                }
            }
            None => name.to_string(),
        }
    }

    fn use_enum(&mut self, name: &str) -> String {
        self.note_use(name);
        if let Some(h) = self.sym.enums.get(name).and_then(|e| e.header.clone()) {
            self.headers.insert(h);
        }
        // Only a nested Qt enum has a dot that is not a module's.
        match self.sym.enums.get(name).is_some_and(|e| e.is_extern) && name.contains('.') {
            true => name.replace('.', "::"),
            false => self.sym.global_name(name),
        }
    }

    pub fn cpp(&mut self, ty: &Ty) -> String {
        if let Ty::Set(key) | Ty::Map(key, _) = ty {
            if let (Ty::Param(p), Some(class)) = (&**key, &self.ctx.self_ty) {
                self.key_uses.insert((class.clone(), p.clone()));
            }
        }
        match ty {
            Ty::Error | Ty::Never | Ty::Null | Ty::EmptyList | Ty::EmptyMap => "int".into(),
            Ty::Interface(n) => format!("cute::Any<{}>", self.use_type(n)),
            Ty::Unit => "void".into(),
            Ty::Int => "qint64".into(),
            Ty::IntN(n) => SIZED_INTS
                .iter()
                .find(|(name, _)| name == n)
                .map_or("int", |(_, c)| c)
                .into(),
            Ty::Float => "double".into(),
            Ty::Float32 => "float".into(),
            Ty::Bool => "bool".into(),
            Ty::String => "QString".into(),
            Ty::List(t) => match ty.owned_class() {
                Some(class) => format!("cute::OwnedList<{}>", self.use_type(class)),
                None => format!("QList<{}>", self.cpp_element(t)),
            },
            Ty::Set(t) => format!("QSet<{}>", self.cpp_element(t)),
            Ty::Map(k, v) => match ty.owned_class() {
                Some(class) => {
                    let class = self.use_type(class);
                    format!("cute::OwnedMap<{}, {class}>", self.cpp_element(k))
                }
                None => format!("QHash<{}, {}>", self.cpp_element(k), self.cpp_element(v)),
            },
            Ty::Range => "cute::IntRange".into(),
            Ty::Optional(t) if t.is_pointer() => self.cpp(t),
            Ty::Optional(t) if matches!(**t, Ty::Param(_)) => format!("cute::nullable<{}>", self.cpp(t)),
            Ty::Optional(t) => format!("std::optional<{}>", self.cpp(t)),
            Ty::Result(t, e) => format!("cute::Result<{}, {}>", self.cpp_arg(t), self.cpp_arg(e)),
            Ty::Struct(n) => self.use_type(n),
            Ty::Class(n, args) if args.is_empty() => format!("std::shared_ptr<{}>", self.use_type(n)),
            Ty::Class(n, args) => format!("std::shared_ptr<{}>", self.cpp_class(n, args)),
            Ty::Enum(n) | Ty::QtEnum(n) => self.use_enum(n),
            Ty::Flags(n) => {
                let flags = self.sym.enums.get(n).and_then(|e| e.flags.clone());
                self.use_enum(n);
                flags.unwrap_or_default().replace('.', "::")
            }
            Ty::Object(n) => format!("{}*", self.use_type(n)),
            Ty::Owned(t) => {
                let name = t.object().unwrap_or_default().to_string();
                format!("cute::Owned<{}>", self.use_type(&name))
            }
            Ty::Weak(n) if self.sym.is_qobject(n) => format!("cute::Seen<{}>", self.use_type(n)),
            Ty::Weak(n) => format!("cute::Weak<{}>", self.use_type(n)),
            Ty::WeakClass(t) => match &**t {
                Ty::Class(n, args) => format!("std::weak_ptr<{}>", self.cpp_class(n, args)),
                _ => "int".into(),
            },
            Ty::Param(n) => n.clone(),
            Ty::Fn(sig) | Ty::LocalFn(sig) => self.cpp_fn(sig),
            Ty::Task(t) => format!("QCoro::Task<{}>", self.cpp(t)),
            Ty::Job(t) => {
                self.uses_jobs = true;
                format!("cute::Job<{}>", self.cpp(t))
            }
            Ty::Stream(p, r) => {
                self.uses_jobs = true;
                format!("cute::Stream<{}, {}>", self.cpp(p), self.cpp(r))
            }
            Ty::Sink(t) => {
                self.uses_jobs = true;
                format!("cute::Sink<{}>", self.cpp(t))
            }
        }
    }

    /// `cute::Fn<R(A...)>`, with references to objects checked, as the closure
    /// that is called declares them.
    pub fn cpp_fn(&mut self, sig: &FnSig) -> String {
        let raw = std::mem::replace(&mut self.raw_types, false);
        let params: Vec<String> = sig.params.iter().map(|t| self.cpp_local(t)).collect();
        let ret = self.cpp_local(&sig.ret);
        self.raw_types = raw;
        let ret = if sig.is_async {
            self.uses_async = true;
            format!("QCoro::Task<{ret}>")
        } else {
            ret
        };
        format!("cute::Fn<{ret}({})>", params.join(", "))
    }

    fn cpp_class(&mut self, name: &str, args: &[Ty]) -> String {
        // Qt fixes no signature with a generic class or a `Result`, so their
        // arguments are checked also inside one.
        let raw = std::mem::replace(&mut self.raw_types, false);
        let args: Vec<String> = args.iter().map(|t| self.cpp_element(t)).collect();
        self.raw_types = raw;
        let name = self.use_type(name);
        if args.is_empty() {
            name
        } else {
            format!("{name}<{}>", args.join(", "))
        }
    }

    /// As the argument of `Result`, where `void` is not allowed.
    fn cpp_arg(&mut self, ty: &Ty) -> String {
        if *ty == Ty::Unit {
            return "std::monostate".into();
        }
        let raw = std::mem::replace(&mut self.raw_types, false);
        let cpp = self.cpp_element(ty);
        self.raw_types = raw;
        cpp
    }

    /// The type of what a list, set, map or generic class holds: references to
    /// objects are checked at run time. Where Qt wants plain pointers,
    /// `cpp_raw` is used instead.
    pub fn cpp_element(&mut self, ty: &Ty) -> String {
        match ty {
            Ty::Object(n) if !self.raw_types => format!("cute::Checked<{}>", self.use_type(n)),
            Ty::Weak(n) => format!("cute::Weak<{}>", self.use_type(n)),
            Ty::Optional(t) if !self.raw_types && self.is_weak(ty) => {
                let class = t.object().unwrap_or_default().to_string();
                format!("cute::Weak<{}>", self.use_type(&class))
            }
            _ => self.cpp(ty),
        }
    }

    /// The type where Qt, QML or an override of a Qt method fixes the signature:
    /// objects in containers are plain pointers there.
    pub fn cpp_raw(&mut self, ty: &Ty) -> String {
        let outer = std::mem::replace(&mut self.raw_types, true);
        let cpp = self.cpp(ty);
        self.raw_types = outer;
        cpp
    }

    /// Passes a container to Qt.
    pub fn plain_for_qt(&mut self, code: String, ty: &Ty) -> String {
        let (raw, checked) = (self.cpp_raw(ty), self.cpp(ty));
        if raw == checked {
            code
        } else {
            format!("cute::cast<{raw}>({code})")
        }
    }

    /// Takes a container from Qt.
    pub fn checked_from_qt(&mut self, code: String, ty: &Ty) -> String {
        let (raw, checked) = (self.cpp_raw(ty), self.cpp(ty));
        if raw == checked {
            code
        } else {
            format!("cute::cast<{checked}>({code})")
        }
    }

    /// Reads one object out of a container or a generic class: the plain pointer,
    /// checked now, as a function of the module returns it.
    fn element(&mut self, code: String, ty: &Ty) -> String {
        match ty {
            Ty::Object(n) => format!("static_cast<{}*>({code})", self.use_type(n)),
            _ if self.is_weak(ty) => format!("{code}.data()"),
            _ => code,
        }
    }

    /// The C++ return type of a function of the module.
    pub fn cpp_return(&mut self, ty: &Ty, raw: bool) -> String {
        if raw {
            self.cpp(ty)
        } else {
            self.cpp_local(ty)
        }
    }

    /// Type of a local or parameter; borrowed objects are checked.
    pub fn cpp_local(&mut self, ty: &Ty) -> String {
        match ty {
            Ty::Object(n) => format!("cute::Checked<{}>", self.use_type(n)),
            Ty::Optional(t) if self.is_weak(ty) => {
                let class = t.object().unwrap_or_default().to_string();
                format!("cute::Weak<{}>", self.use_type(&class))
            }
            // A local closure has a type that cannot be named.
            _ if ty.is_local_fn() => "auto".into(),
            _ => self.cpp(ty),
        }
    }

    /// Nullable object references become null when the object is deleted.
    fn is_weak(&self, ty: &Ty) -> bool {
        matches!(ty, Ty::Optional(t) if matches!(**t, Ty::Object(_)))
    }

    /// A reference that notices at run time when its object is gone.
    fn is_guarded(&self, ty: &Ty) -> bool {
        let object = match ty {
            Ty::Object(n) => n,
            Ty::Optional(t) => match &**t {
                Ty::Object(n) => n,
                _ => return false,
            },
            _ => return false,
        };
        !self.sym.hides_qobjects(object)
    }

    /// Whether an object somewhere in a value of this type has no run-time
    /// check.
    fn unchecked(&self, ty: &Ty) -> bool {
        match ty {
            Ty::Object(n) => self.sym.hides_qobjects(n),
            Ty::List(t) | Ty::Set(t) | Ty::Optional(t) | Ty::Owned(t) => self.unchecked(t),
            Ty::Map(k, v) | Ty::Result(k, v) => self.unchecked(k) || self.unchecked(v),
            Ty::Class(_, args) => args.iter().any(|t| self.unchecked(t)),
            Ty::LocalFn(_) | Ty::Task(_) => true,
            _ => false,
        }
    }

    /// Whether a value of the type can refer to what somebody else owns.
    fn depends(&self, ty: &Ty) -> bool {
        ty.borrows() || self.sym.carries_interface(ty)
    }

    /// A container, `Result` or generic class whose objects are all checked.
    fn holds_checked(&self, ty: &Ty) -> bool {
        match ty {
            Ty::List(_) | Ty::Set(_) | Ty::Map(..) | Ty::Result(..) | Ty::Class(..) => {
                ty.holds_object() && !self.unchecked(ty)
            }
            Ty::Optional(t) => self.holds_checked(t),
            _ => false,
        }
    }

    // ----- scopes -----

    pub fn push_scope(&mut self) {
        self.scopes.push(Scope::default());
    }

    /// A handle that is never read cancels its job where its scope ends, and a
    /// sink is never anything but a parameter.
    fn check_job_variable(&mut self, var: &Var) {
        if !var.is_param && var.ty.mentions_sink() {
            let message = format!("`{}` cannot keep a `Sink`, which is only passed down", var.name);
            self.error(message, var.def);
        }
        let handle = var.ty.non_null().unwrap_or_else(|| var.ty.clone());
        if !var.used && !var.is_param && matches!(handle, Ty::Job(_) | Ty::Stream(..)) {
            self.error("this job is cancelled at once: keep the handle or `await` it", var.def);
        }
    }

    pub fn pop_scope(&mut self) {
        let Some(scope) = self.scopes.pop() else { return };
        scope.vars.iter().for_each(|v| self.check_job_variable(v));
        for var in scope.vars.iter().filter(|v| !v.used) {
            if let Some(line) = var.decl.and_then(|i| self.buf.get_mut(i)) {
                line.insert_str(0, "[[maybe_unused]] ");
            }
        }
    }

    /// C++ name for a new local that hides nothing its initialiser may use.
    fn local_name(&self, name: &str, file: usize) -> String {
        let base = cpp_name(name);
        // Code of the application cannot name what a test or helper file
        // declares, and has to come out the same without those files.
        let hidden = |def: Span| {
            self.sym.files.get(def.file).is_some_and(|f| f.is_test)
                && !self.sym.files.get(file).is_some_and(|f| f.is_test)
        };
        let taken = |candidate: &str| {
            self.scopes.iter().flat_map(|s| &s.vars).any(|v| v.cname == candidate)
                || self.sym.functions.get(candidate).is_some_and(|f| !hidden(f.def))
                || self.sym.types.get(candidate).is_some_and(|t| !hidden(t.def))
                || self.sym.enums.get(candidate).is_some_and(|e| !hidden(e.def))
                // A local may not hide a template parameter.
                || self.ctx.type_params.iter().any(|p| p == candidate)
                || self.ctx.self_ty.as_ref().is_some_and(|t| {
                    self.sym.field_of(t, candidate).is_some()
                        || !self.sym.methods_of(t, candidate).is_empty()
                        || !self.sym.signals_of(t, candidate).is_empty()
                })
        };
        // Types that generated code names.
        let is_qt = base.len() > 1 && base.starts_with('Q')
            || ["qint", "quint", "qsize", "qreal", "size_t"]
                .iter()
                .any(|t| base.starts_with(t));
        let base = if is_qt { format!("{base}_") } else { base };
        let mut candidate = base.clone();
        let mut n = 2;
        while taken(&candidate) {
            candidate = format!("{base}_{n}");
            n += 1;
        }
        candidate
    }

    /// A job can only have values that may belong to it.
    fn job_type(&mut self, ty: &Ty) {
        if let Some(job) = &mut self.job {
            if let Some(blocked) = crate::background::blocked(self.sym, ty, crate::background::Where::Inside) {
                job.refused.push(blocked.used());
            }
        }
    }

    fn mark_call(&mut self, mark: Mark) {
        if let Some(job) = &mut self.job {
            job.mark_call(self.call_at, mark);
        }
    }

    /// A field, read or changed through the node at `at`.
    fn mark_field(&mut self, owner: &str, at: Span, is_ident: bool) {
        // Reading or writing a field touches only the object, which the job made.
        let known = self
            .sym
            .types
            .get(owner)
            .is_some_and(|t| t.kind != TypeKind::Interface && (!t.is_extern || t.background));
        if let (Some(job), true) = (&mut self.job, known) {
            if is_ident {
                job.mark_ident(at, Mark::Safe);
            } else {
                job.mark_member(at, Mark::Safe);
            }
        }
    }

    pub fn declare(&mut self, name: &Name, ty: Ty, mutable: bool) -> String {
        let cname = self.local_name(&name.text, name.span.file);
        self.job_type(&ty);
        let repeated = self
            .scopes
            .last()
            .is_some_and(|s| s.vars.iter().any(|v| v.name == name.text && name.text != "_"));
        if repeated {
            self.error(format!("`{}` is already declared in this scope", name.text), name.span);
        }
        if self.scopes.is_empty() {
            self.push_scope();
        }
        let limit = self.scopes.len();
        self.counter += 1;
        let weak = self.is_weak(&ty);
        if let Some(scope) = self.scopes.last_mut() {
            scope.vars.push(Var {
                name: name.text.clone(),
                cname: cname.clone(),
                ty,
                mutable,
                decl: None,
                used: false,
                state: State::default(),
                limit,
                is_param: false,
                group: self.counter,
                part_of: None,
                stays: false,
                captured: false,
                matched: false,
                weak,
                child_of_self: false,
                lent: false,
                from_call: false,
                captures_nothing: false,
                def: name.span,
            });
        }
        cname
    }

    /// Starts tracking the fields that a constructor must set.
    pub fn track_fields(&mut self, fields: &[Rc<Field>]) {
        let mut vars = Vec::new();
        for f in fields.iter().filter(|f| !f.in_tree && self.has_no_zero(f)) {
            vars.push(Var {
                // No local variable can have such a name.
                name: format!("self.{}", f.name),
                cname: String::new(),
                ty: f.ty.clone(),
                mutable: true,
                decl: None,
                used: true,
                state: State {
                    unset: true,
                    ..State::default()
                },
                limit: 0,
                is_param: false,
                group: 0,
                part_of: None,
                stays: false,
                captured: false,
                matched: false,
                weak: false,
                child_of_self: false,
                lent: false,
                from_call: false,
                captures_nothing: false,
                def: f.def,
            });
        }
        self.scopes.push(Scope { vars, closure: None });
    }

    pub fn field_is_set(&mut self, name: &str) {
        if let Some(var) = self.var_mut(&format!("self.{name}")) {
            var.state.unset = false;
        }
    }

    /// What to write instead of setting a `child` field from a method that
    /// `init` calls, which is not followed.
    fn child_hint(&self, name: &str) -> String {
        let owner = self.ctx.self_ty.as_ref();
        let field = owner.and_then(|t| self.sym.field_of(t, name));
        match field {
            Some(f) if f.ref_kind == RefKind::Child && !matches!(f.ty, Ty::Optional(_)) => format!(
                "; assign it in `init` itself, or declare it `child var {name}: {}?` to fill it in a method",
                f.ty
            ),
            _ => String::new(),
        }
    }

    /// C++ name of a parameter that generated code uses.
    pub fn use_var(&mut self, name: &str) -> String {
        let Some(var) = self.var_mut(name) else {
            return String::new();
        };
        var.used = true;
        var.cname.clone()
    }

    /// Reports fields that are not set where the constructor ends.
    fn check_fields(&mut self, at: Option<Span>) {
        let vars = self.scopes.iter().flat_map(|s| &s.vars);
        let unset: Vec<(String, Span)> = vars
            .filter(|v| v.state.unset)
            .map(|v| (v.name["self.".len()..].to_string(), v.def))
            .collect();
        for (name, def) in unset {
            let hint = self.child_hint(&name);
            let message = format!("`{name}` has no default and `init` does not set it{hint}");
            let message = if at.is_some() {
                message + " before this `return`"
            } else {
                message
            };
            self.error(message, at.unwrap_or(def));
        }
    }

    pub fn finish_fields(&mut self) {
        self.check_fields(None);
        self.scopes.pop();
    }

    /// Records that the last declared variable is introduced by the next line.
    fn declared_here(&mut self) {
        let at = self.buf.len();
        if let Some(var) = self.scopes.last_mut().and_then(|s| s.vars.last_mut()) {
            var.decl = Some(at);
        }
    }

    /// Declares function parameters; `finish_params` turns them into C++.
    pub fn declare_params(&mut self, params: &[Param], infos: &[ParamInfo]) {
        let in_init = self.ctx.in_init;
        for (p, info) in params.iter().zip(infos) {
            self.declare(&p.name, info.ty.clone(), false);
            if let Some(var) = self.scopes.last_mut().and_then(|s| s.vars.last_mut()) {
                var.limit = 0;
                var.is_param = true;
                // The base class initialiser takes the parent as it is.
                var.weak &= !(in_init && info.parent);
            }
        }
    }

    /// What keeps the `class` objects behind `e` alive: a borrow of something
    /// they own depends on it.
    fn anchor(&mut self, e: &Expr) -> Borrow {
        match &e.kind {
            ExprKind::Ident(name, _) => {
                let found = (0..self.scopes.len()).rev().find_map(|d| {
                    let var = self.scopes[d].vars.iter().rev().find(|v| v.name == *name)?;
                    Some((d, var.clone()))
                });
                match found {
                    None => Borrow::field(name, ""),
                    Some((_, v)) if v.ty.object().is_some() && !matches!(v.ty, Ty::Owned(_)) => v.state.borrow,
                    Some((d, v)) => {
                        let depth = if v.is_param { 0 } else { d + 1 };
                        Borrow::of(&v.cname, format!("`{name}`"), depth)
                    }
                }
            }
            ExprKind::SelfExpr => Borrow::default(),
            ExprKind::Member { obj, name, .. } => {
                let mut borrow = self.anchor(obj);
                borrow.add(&Borrow::field(&name.text, &base_text(obj)));
                borrow
            }
            ExprKind::Index(obj, _) | ExprKind::Force(obj) | ExprKind::Cast(obj, _) => self.anchor(obj),
            // `list.last()` and the like return what the container still holds.
            ExprKind::Call(callee, args) if args.len() <= 1 => match &callee.kind {
                ExprKind::Member { obj, name, .. } if self.reads_container(obj, &name.text) => self.anchor(obj),
                _ => Borrow::temporary(),
            },
            _ => Borrow::temporary(),
        }
    }

    fn reads_container(&mut self, obj: &Expr, method: &str) -> bool {
        let ty = self.probe(obj);
        if !matches!(ty, Ty::List(_) | Ty::Map(..) | Ty::Set(_)) {
            return false;
        }
        let class = self.member_owner(&ty).0.unwrap_or_default();
        let methods = self.sym.methods_of(&class, method);
        matches!(method, "filter" | "sorted") || !methods.is_empty() && methods.iter().all(|m| m.is_const)
    }

    /// The place that keeps the class instances in `e` alive, if there is one.
    fn source_of(&mut self, e: &Expr, ty: &Ty) -> Option<Borrow> {
        if !self.sym.owns(ty) {
            return None;
        }
        let source = self.anchor(e);
        (!source.owners.is_empty() && source.depth() != TEMPORARY).then_some(source)
    }

    /// Whether the value of `e` is handed out by a function or method, which
    /// may keep the class instances in it; a constructor's result is new.
    fn is_handed_out(&mut self, e: &Expr) -> bool {
        match &e.kind {
            ExprKind::Call(callee, _) => {
                !matches!(&callee.kind, ExprKind::Ident(name, _) if self.sym.types.contains_key(name))
            }
            ExprKind::Ident(name, _) => self.var_mut(name).is_some_and(|v| v.from_call),
            ExprKind::Force(e)
            | ExprKind::Cast(e, _)
            | ExprKind::Try(e)
            | ExprKind::Await(e)
            | ExprKind::Else(e, _) => self.is_handed_out(e),
            ExprKind::Coalesce(a, b) => self.is_handed_out(a) && self.is_handed_out(b),
            _ => false,
        }
    }

    fn set_lent(&mut self, name: &str, value: &Expr) {
        let handed_out = self.is_handed_out(value);
        let Some(ty) = self.var_mut(name).map(|v| v.ty.clone()) else {
            return;
        };
        // Only instances of a `class` can be kept by somebody else: an `owned`
        // result belongs to this variable alone.
        let lent = handed_out && self.sym.owns(&ty);
        if let Some(var) = self.var_mut(name) {
            var.lent = lent;
            var.from_call = handed_out;
        }
    }

    fn set_source(&mut self, name: &str, source: Option<Borrow>) {
        if let Some(var) = self.var_mut(name) {
            if source.as_ref().is_none_or(|s| !s.depends_on(&var.cname)) {
                var.state.source = source;
            }
        }
    }

    /// Replaces owners that die before `depth` by what also keeps them alive.
    /// A reference that is `checked` at run time may also outlive an instance
    /// that somebody else may keep.
    fn settled(&self, borrow: &Borrow, depth: usize, checked: bool) -> Borrow {
        let mut out = borrow.clone();
        for _ in 0..self.scopes.len() + 1 {
            let mut next = Borrow::default();
            for owner in &out.owners {
                let vars = self.scopes.iter().flat_map(|s| &s.vars);
                let found = vars.into_iter().find(|v| v.cname == owner.code);
                if checked && owner.depth > depth && found.is_some_and(|v| v.lent && v.state.source.is_none()) {
                    continue;
                }
                match found
                    .and_then(|v| v.state.source.as_ref())
                    .filter(|_| owner.depth > depth)
                {
                    Some(source) => next.add(source),
                    None => next.add(&Borrow {
                        owners: vec![owner.clone()],
                    }),
                }
            }
            if next == out {
                break;
            }
            out = next;
        }
        out
    }

    /// Name of the storage behind an assignment target, as borrows record it.
    fn storage_key(&mut self, e: &Expr) -> Option<String> {
        match &e.kind {
            ExprKind::Ident(name, _) => Some(match self.var_mut(name) {
                Some(v) => v.cname.clone(),
                None => format!("field:{name}"),
            }),
            ExprKind::Member { name, .. } => Some(format!("field:{}", name.text)),
            ExprKind::Index(obj, _) | ExprKind::Force(obj) | ExprKind::Cast(obj, _) => self.storage_key(obj),
            _ => None,
        }
    }

    /// `init` may name generic objects that the new variable or container then
    /// shares: what is put into one of them is in all.
    fn share_group(&mut self, name: &str, init: &Expr) {
        let mut names = vec![name.to_string()];
        let mut collect = |e: &Expr| {
            walk_expr(e, &mut |node| {
                if let Node::Expr(Expr {
                    kind: ExprKind::Ident(n, _),
                    ..
                }) = node
                {
                    names.push(n.clone());
                }
            });
        };
        match &init.kind {
            // A new object only shares what it is given as it is.
            ExprKind::Call(callee, args) if matches!(&callee.kind, ExprKind::Ident(n, _) if self.sym.types.contains_key(n)) => {
                for a in args.iter().filter(|a| matches!(a.value.kind, ExprKind::Ident(..))) {
                    collect(&a.value);
                }
            }
            _ => collect(init),
        }
        let mut groups = Vec::new();
        let mut limit = usize::MAX;
        let mut borrow = Borrow::default();
        for n in &names {
            if let Some(v) = self.var_mut(n).filter(|v| v.ty.holds_generic()) {
                groups.push(v.group);
                limit = limit.min(v.limit);
                borrow.add(&v.state.borrow);
            }
        }
        let Some(first) = groups.first().copied() else { return };
        for v in self.scopes.iter_mut().flat_map(|s| &mut s.vars) {
            if v.ty.holds_generic() && groups.contains(&v.group) {
                v.group = first;
                v.limit = v.limit.min(limit);
                v.state.borrow.add(&borrow);
            }
        }
    }

    /// A function of the module may replace or give away owned fields.
    fn after_call(&mut self, name: &str, at: Span) {
        let fields: Vec<String> = self.sym.replaces.get(name).into_iter().flatten().cloned().collect();
        self.replace_fields(&fields, name, at);
    }

    /// The module of the function or method called `name`, when this one has
    /// none of that name: what it replaces is not to be seen here.
    fn foreign_callee(&self, name: &str) -> Option<String> {
        if name.contains('.') {
            return self.sym.module_of(name).map(str::to_string);
        }
        let has = |own: bool| {
            let types = self
                .sym
                .types
                .values()
                .filter(move |t| !t.is_extern && self.sym.is_own(t.def) == own);
            types.filter(|t| t.methods.contains_key(name)).map(|t| t.def).next()
        };
        match has(true) {
            Some(_) => None,
            None => has(false).and_then(|def| self.sym.file_module(def.file).map(str::to_string)),
        }
    }

    fn replace_fields(&mut self, fields: &[String], name: &str, at: Span) {
        for field in fields {
            let key = format!("field:{field}");
            if self.given_raw.depends_on(&key) {
                let what = match field == FOREIGN_FIELD {
                    true => "an object of an importing module".to_string(),
                    false => format!("`{field}`"),
                };
                self.error(format!("`{name}` may replace {what}, which an argument refers to"), at);
            }
            let stale = match self.foreign_callee(name) {
                _ if field == FOREIGN_FIELD => format!("\u{3}{name}"),
                Some(module) => {
                    // A private field of another module is not named.
                    let mut fields = self.sym.types.values().flat_map(|t| &t.fields);
                    let public = fields.any(|f| f.name == *field && !f.is_private);
                    let shown = if public { field.as_str() } else { "" };
                    format!("\u{2}{shown}\u{2}{name}\u{2}{module}")
                }
                None => field.clone(),
            };
            self.invalidate(&key, &stale, None);
        }
    }

    /// Calling a closure does what its body does.
    fn after_closures(&mut self, at: Span) {
        let fields = self.closure_effects.clone();
        self.replace_fields(&fields, "the closure", at);
    }

    /// Ends the borrows of what `code` owns. `base` is the object whose field
    /// changes, `None` when a call may change it. References to objects are
    /// checked at run time, so only a certain change is an error for them. A
    /// container of checked references may hold other objects too, so for it
    /// only a change of a local owner is one.
    fn invalidate(&mut self, code: &str, name: &str, base: Option<&str>) {
        self.replaced.push(code.to_string());
        for depth in 0..self.scopes.len() {
            for index in 0..self.scopes[depth].vars.len() {
                let guarded = self.is_guarded(&self.scopes[depth].vars[index].ty);
                let container = self.holds_checked(&self.scopes[depth].vars[index].ty);
                // Every use of an interface value is checked when it happens,
                // so replacing what it borrowed from is left to that.
                let ty = &self.scopes[depth].vars[index].ty;
                let at_run_time = !ty.holds_object() && self.sym.carries_interface(ty);
                let var = &mut self.scopes[depth].vars[index];
                // A stored closure checks what it refers to when it runs.
                if var.ty.signature().is_some() && !var.ty.is_local_fn() {
                    continue;
                }
                let hit = |o: &Owner| {
                    let local = !code.starts_with("field:");
                    let certain = local || base == Some(o.base.as_str()) && !container;
                    o.code == code && (certain || !guarded && !container)
                };
                // What a call returned may have left an owner that a later
                // call could take it from; it is checked at run time.
                let left = |o: &Owner| guarded && var.from_call && var.state.left.contains(&o.code);
                // A name bound by `match` is a part of the value.
                let is_part = var.part_of.as_deref() == Some(code) && !var.state.moved;
                if is_part || !at_run_time && var.state.borrow.owners.iter().any(|o| hit(o) && !left(o)) {
                    var.state.stale = Some(name.to_string());
                }
                if var.state.source.as_ref().is_some_and(|s| s.depends_on(code)) {
                    var.state.source = None;
                }
            }
        }
    }

    /// A call that can take objects out of the owners in `given`: `takeItem`,
    /// or one whose body decides. References into them may now be elsewhere.
    fn may_take(&mut self, given: &Borrow) {
        for var in self.scopes.iter_mut().flat_map(|s| &mut s.vars) {
            for owner in var.state.borrow.owners.iter().filter(|o| given.depends_on(&o.code)) {
                if !var.state.left.contains(&owner.code) {
                    var.state.left.push(owner.code.clone());
                }
            }
        }
    }

    /// An existing object was handed to the owners in `given`. A reference to
    /// one that was taken out may be to it, so it now depends on them too.
    fn may_receive(&mut self, given: &Borrow) {
        let mut owners = given.clone();
        owners.owners.retain(|o| !o.code.is_empty());
        for var in self.scopes.iter_mut().flat_map(|s| &mut s.vars) {
            if !var.state.left.is_empty() {
                var.state.borrow.add(&owners);
            }
        }
    }

    /// `Item(..)`: no reference to what it makes exists yet.
    fn is_new_object(&self, e: &Expr) -> bool {
        matches!(&e.kind, ExprKind::Call(callee, _)
            if matches!(&callee.kind, ExprKind::Ident(name, _) if self.sym.types.contains_key(name)))
    }

    /// Says what the variable declared last depends on.
    fn declared_from(&mut self, borrow: &Borrow) {
        let last = self.scopes.last().and_then(|s| s.vars.last());
        let borrows = last.is_some_and(|v| self.depends(&v.ty));
        if let Some(var) = self.scopes.last_mut().and_then(|s| s.vars.last_mut()) {
            if borrows && !var.ty.is_owner() {
                var.state.borrow = borrow.clone();
            }
        }
    }

    fn flow(&self) -> Flow {
        let states = |s: &Scope| s.vars.iter().map(|v| v.state.clone()).collect();
        self.scopes.iter().map(states).collect()
    }

    fn set_flow(&mut self, flow: Option<Flow>) {
        for (scope, states) in self.scopes.iter_mut().zip(flow.into_iter().flatten()) {
            for (var, state) in scope.vars.iter_mut().zip(states) {
                var.state = state;
            }
        }
    }

    /// Reports a value that `depth` scopes keep but that dies earlier.
    fn check_outlives(&mut self, borrow: &Borrow, depth: usize, keeper: &str, span: Span) {
        let Some(owner) = borrow.outlived_by(depth) else { return };
        let end = if owner.depth == TEMPORARY {
            "statement; keep it in a `let` first"
        } else {
            "scope"
        };
        let message = format!(
            "{keeper} would refer to {}, which is deleted at the end of its {end}",
            owner.text
        );
        self.error(message, span);
    }

    /// The local variable a place such as `xs[0].items` belongs to.
    fn root_var(&mut self, e: &Expr) -> Option<&mut Var> {
        match &e.kind {
            ExprKind::Ident(name, _) => self.var_mut(name),
            ExprKind::Member { obj, .. } | ExprKind::Index(obj, _) | ExprKind::Force(obj) | ExprKind::Cast(obj, _) => {
                self.root_var(obj)
            }
            _ => None,
        }
    }

    /// `borrow` was put into the value behind `place`.
    fn stored_in(&mut self, place: &Expr, borrow: &Borrow, span: Span) {
        if borrow.owners.is_empty() {
            return;
        }
        let Some(limit) = self.root_var(place).map(|v| v.limit) else {
            return;
        };
        let checked = self
            .root_var(place)
            .map(|v| v.ty.clone())
            .is_some_and(|t| self.is_guarded(&t) || self.holds_checked(&t));
        let borrow = &self.settled(borrow, limit, checked);
        let Some(var) = self.root_var(place) else { return };
        var.state.borrow.add(borrow);
        let (limit, name, group) = (var.limit, format!("`{}`", var.name), var.group);
        for v in self.scopes.iter_mut().flat_map(|s| &mut s.vars) {
            if v.group == group {
                v.state.borrow.add(borrow);
            }
        }
        self.check_outlives(borrow, limit, &name, span);
    }

    /// Where Qt passes plain pointers in containers: renames those parameters in
    /// `params` and returns the lines that make the checked containers.
    pub fn convert_params(&mut self, params: &mut [String], types: &[Ty]) -> Vec<String> {
        let mut lines = Vec::new();
        for (text, ty) in params.iter_mut().zip(types) {
            let (raw, checked) = (self.cpp_raw(ty), self.cpp(ty));
            if raw == checked {
                continue;
            }
            let Some((_, name)) = text.rsplit_once(' ') else {
                continue;
            };
            let name = name.to_string();
            let unused = if text.starts_with("[[maybe_unused]] ") {
                "[[maybe_unused]] "
            } else {
                ""
            };
            lines.push(format!(
                "{unused}{checked} {name} = cute::cast<{checked}>(cute_raw_{name});"
            ));
            *text = format!("{raw} cute_raw_{name}");
        }
        lines
    }

    /// Pops the parameter scope and renders the parameter list.
    pub fn finish_params(&mut self) -> Vec<String> {
        let vars = self.scopes.pop().map(|s| s.vars).unwrap_or_default();
        vars.iter().for_each(|v| self.check_job_variable(v));
        vars.iter()
            .map(|v| {
                let unused = if v.used { "" } else { "[[maybe_unused]] " };
                // By value: a reference could be into a field that the body
                // replaces.
                if v.is_param && v.ty.is_local_fn() {
                    return format!("{unused}{} {}", self.cpp(&v.ty), v.cname);
                }
                // Passed by reference: what cannot be copied stays with the caller.
                if v.is_param && self.sym.is_move_only(&v.ty) {
                    return format!("{unused}const {} &{}", self.cpp(&v.ty), v.cname);
                }
                let ty = if self.is_weak(&v.ty) && !v.weak {
                    self.cpp(&v.ty)
                } else {
                    self.cpp_local(&v.ty)
                };
                format!("{unused}{ty} {}", v.cname)
            })
            .collect()
    }

    fn lookup(&mut self, name: &str, span: Span) -> Option<Val> {
        let (depth, index) = (0..self.scopes.len()).rev().find_map(|d| {
            let i = self.scopes[d].vars.iter().rposition(|v| v.name == name)?;
            Some((d, i))
        })?;
        if let Some(job) = &mut self.job {
            job.mark_ident(span, Mark::Safe);
        }
        let var = &mut self.scopes[depth].vars[index];
        var.used = true;
        let var = var.clone();
        self.refs.push((span, var.def));
        if var.state.moved && matches!(var.ty, Ty::Task(_)) {
            self.error(
                format!("`{name}` was already awaited; its result can be taken once"),
                span,
            );
        } else if var.state.moved {
            self.error(format!("`{name}` was moved and can no longer be used"), span);
        } else if let Some(call) = &var.state.removed {
            self.error(
                format!("`{name}` was deleted by `{call}`; keep the result to go on using it"),
                span,
            );
        } else if var.state.awaited {
            self.error(
                format!(
                    "`{name}` was taken before an `await`, where its object may have been deleted; \
                     it is not a QObject, so get it again after the `await`"
                ),
                span,
            );
        } else if let Some(owner) = &var.state.stale {
            let message = match owned::removal(owner) {
                Some((list, method)) => {
                    format!("`{name}` refers to an element of `{list}`, which `{method}` may have removed")
                }
                None if owner.starts_with('\u{3}') => format!(
                    "`{name}` refers to an object that code of an importing module may own, \
                     which `{}` may have replaced",
                    resolve::local(&owner[1..])
                ),
                None => match owner.strip_prefix('\u{2}') {
                    Some(call) => {
                        let mut parts = call.split('\u{2}');
                        let mut part = || parts.next().unwrap_or_default();
                        let (field, callee, module) = (part(), part(), part());
                        let of = if field.is_empty() {
                            "an object".to_string()
                        } else {
                            format!("an object of `{field}`, which")
                        };
                        let that = if field.is_empty() { " that" } else { "" };
                        format!(
                            "`{name}` refers to {of}{that} `{}` of module `{module}` may have replaced",
                            resolve::local(callee)
                        )
                    }
                    None => format!("`{name}` refers to an object of `{owner}`, which has been replaced or moved"),
                },
            };
            self.error(message, span);
        }
        if var.ty.is_owner() && !var.state.kept {
            self.borrow.add(&Borrow::of(&var.cname, format!("`{name}`"), depth + 1));
        } else if self.depends(&var.ty) {
            self.borrow.add(&var.state.borrow);
        }
        let mut ty = var.ty.clone();
        let mut weak = var.weak;
        let depends = if var.ty.is_owner() && !var.state.kept {
            Borrow::of(&var.cname, format!("`{name}`"), depth + 1)
        } else if self.depends(&var.ty) {
            var.state.borrow.clone()
        } else {
            Borrow::default()
        };
        let in_closure = self.scopes[depth + 1..].iter().any(|s| s.closure.is_some());
        if in_closure && self.sym.is_move_only(&var.ty) {
            self.scopes[depth].vars[index].captured = true;
        }
        for d in depth + 1..self.scopes.len() {
            let Some(frame) = &mut self.scopes[d].closure else {
                continue;
            };
            // A closure that refers to nothing can be copied, and using one is
            // not referring to the variables around.
            if var.ty.holds_closure() && var.captures_nothing {
                frame.uses_closure = true;
            } else {
                frame.uses_outer = true;
            }
            if let Some(is_async) = frame.stored.as_ref().map(|s| s.is_async) {
                let Some((init, inner, now_weak)) = self.capture_stored(&var, &ty, weak, is_async, span) else {
                    return Some(Val::error());
                };
                ty = inner;
                weak = now_weak;
                let watched = ty.object().is_some() && !matches!(ty, Ty::Optional(_));
                let Some(frame) = &mut self.scopes[d].closure else {
                    continue;
                };
                frame.returned.add(&depends);
                if !frame.captures.iter().any(|(n, _)| *n == var.cname) {
                    frame.captures.push((var.cname.clone(), init));
                    if watched {
                        frame.watched.push(var.cname.clone());
                    }
                }
                let strong =
                    matches!(ty, Ty::Class(..)) || matches!(&ty, Ty::Optional(t) if matches!(**t, Ty::Class(..)));
                if let Some(stored) = frame.stored.as_mut().filter(|_| strong) {
                    stored.strong.push(var.cname.clone());
                }
                continue;
            }
            let Some(allowed) = &frame.allowed else { continue };
            let is_end = allowed.contains(&var.cname);
            // The connection gets a copy of the closure, not of what it refers to.
            if var.ty.holds_closure() && !var.captures_nothing {
                self.error(
                    format!(
                        "closure `{name}` refers to the variables around it, which may be gone when the \
                         handler runs; write its body in the handler or use a function"
                    ),
                    span,
                );
                return Some(Val::error());
            }
            if var.mutable {
                self.error(
                    format!("closure captures `{name}`, which is a `var`; copy it into a `let` first"),
                    span,
                );
                return Some(Val::error());
            }
            // The sender or context must not be kept alive by its own
            // connection.
            let own_end = is_end && is_interface(&ty);
            // What a function's `T` is only the caller knows. A class is left
            // alone: its members were never asked this.
            if ty.has_param() && self.ctx.self_ty.is_none() {
                let why = format!("keeps `{name}` in a handler, which may run after an object is gone");
                self.require(Kind::Guardable, &ty, span, "a handler", &why);
            }
            // Qt drops the connection when the sender or the context dies, so
            // those are captured as they are. Any other object is held as a
            // stored closure holds it, and checked when it is used.
            let init = if ty.holds_object() && !is_end {
                let Some((init, inner, now_weak)) = self.capture_stored(&var, &ty, weak, false, span) else {
                    return Some(Val::error());
                };
                ty = inner;
                weak = now_weak;
                if init == var.cname {
                    init
                } else {
                    format!("{} = {init}", var.cname)
                }
            } else if let Ty::Owned(inner) = &ty {
                let init = format!("{} = {}.get()", var.cname, var.cname);
                ty = (**inner).clone();
                init
            } else if own_end {
                format!("{0} = {0}.borrowed()", var.cname)
            } else {
                var.cname.clone()
            };
            if let Some(frame) = &mut self.scopes[d].closure {
                if !frame.captures.iter().any(|(n, _)| *n == var.cname) {
                    frame.captures.push((var.cname.clone(), init));
                }
            }
        }
        let mut val = Val::place(var.cname.clone(), ty);
        val.child_of_self = var.child_of_self;
        val.captures_nothing = var.captures_nothing;
        if weak {
            val.code.push_str(".data()");
            val.lvalue = false;
        }
        Some(self.read(val))
    }

    fn var_mut(&mut self, name: &str) -> Option<&mut Var> {
        self.scopes
            .iter_mut()
            .rev()
            .find_map(|s| s.vars.iter_mut().rev().find(|v| v.name == name))
    }

    fn is_local(&self, name: &str) -> bool {
        self.scopes.iter().any(|s| s.vars.iter().any(|v| v.name == name))
    }

    /// Weak references read as nullable borrows.
    fn read(&mut self, val: Val) -> Val {
        match &val.ty {
            Ty::WeakClass(class) => Val {
                ty: Ty::Optional(class.clone()),
                code: format!("{}.lock()", val.op()),
                lvalue: false,
                ..val
            },
            Ty::Weak(n) => {
                // Its owner is somewhere else.
                self.borrow = Borrow::default();
                Val {
                    ty: Ty::Object(n.clone()).optional(),
                    code: format!("{}.data()", val.op()),
                    lvalue: false,
                    ..val
                }
            }
            _ => val,
        }
    }

    pub fn this(&mut self) -> &'static str {
        self.this_uses += 1;
        let mut stored = None;
        for scope in &mut self.scopes {
            if let Some(frame) = &mut scope.closure {
                frame.uses_this = true;
                stored = frame.stored.as_ref().map(|s| s.at).or(stored);
            }
        }
        // A default method is a function that is given the object.
        let interface = self.default_of().is_some();
        let Some(at) = stored else {
            return match () {
                _ if self.ctx.self_checked => "cute_self.get()",
                _ if self.ctx.running || self.ctx.building => SELF,
                _ if interface => "cute_this",
                _ => "this",
            };
        };
        let kind = self
            .ctx
            .self_ty
            .as_ref()
            .and_then(|t| self.sym.types.get(t))
            .map(|t| t.kind);
        match (kind, self.ctx.self_forbidden) {
            (Some(TypeKind::Struct), _) => self.error(
                "a stored closure cannot use `self` of a `struct`; copy what it needs into a `let` first",
                at,
            ),
            (Some(TypeKind::Class), Some(place)) => {
                self.error(
                    format!("a stored closure cannot use `self` of a class in `{place}`"),
                    at,
                );
            }
            _ => {}
        }
        if interface {
            self.error("a stored closure in a default method cannot use `self`", at);
            return "cute_this";
        }
        // Checked at each use, as every reference is.
        "cute_self.get()"
    }

    /// The interface of which a default method is being lowered.
    fn default_of(&self) -> Option<&str> {
        let name = self.ctx.self_ty.as_deref()?;
        self.sym.is_interface(name).then_some(name)
    }

    /// The interface bounding `ty`, a type parameter, that has `member`.
    fn bound_of(&self, ty: &Ty, member: &str) -> Option<String> {
        let Ty::Param(param) = ty else { return None };
        let found = self.ctx.bounds.iter().find(|(p, interface)| {
            let info = &self.sym.types[interface];
            p == param
                && (info.methods.contains_key(member)
                    || info.signals.contains_key(member)
                    || info.fields.iter().any(|f| f.name == member))
        });
        found.map(|(_, interface)| interface.clone())
    }

    /// A value of a constrained `T` has the members of its interfaces.
    fn through_constraint(&mut self, recv: Val, member: &str) -> Val {
        match self.bound_of(&recv.ty, member) {
            Some(interface) => Val {
                code: format!("cute::via({})", recv.code),
                ty: Ty::Interface(interface),
                lvalue: false,
                atom: true,
                ..recv
            },
            None => recv,
        }
    }

    // ----- conversions -----

    fn implicit_init(&self, from: &Ty, to: &str) -> Option<(u32, Ty)> {
        let info = self.sym.types.get(to).filter(|t| t.is_extern)?;
        info.inits
            .iter()
            .filter(|i| i.implicit && !i.params.is_empty() && i.params[1..].iter().all(|p| p.optional))
            .filter_map(|i| {
                let param = &i.params[0].ty;
                if matches!(param, Ty::Struct(n) if n == to) {
                    return None;
                }
                Some((self.cost(from, param, false)?, param.clone()))
            })
            .min_by_key(|(cost, _)| *cost)
    }

    /// How far `from` is from `to`; `None` when there is no conversion.
    fn cost(&self, from: &Ty, to: &Ty, implicit: bool) -> Option<u32> {
        if from == to {
            return Some(0);
        }
        let plain = |ok: bool, cost: u32| if ok { Some(cost) } else { None };
        match (from, to) {
            (Ty::Error | Ty::Never, _) | (_, Ty::Error) => Some(0),
            (Ty::Null, Ty::Optional(_) | Ty::Weak(_)) => Some(0),
            (Ty::Null, Ty::Owned(t)) => plain(matches!(**t, Ty::Optional(_)), 0),
            (Ty::EmptyList, Ty::List(_) | Ty::Set(_)) | (Ty::EmptyMap, Ty::Map(..)) => Some(0),
            // `[weak T?]` and `[T?]` are one C++ type.
            (Ty::List(a), Ty::List(b)) if as_read(a) == as_read(b) => Some(0),
            (Ty::Map(k, a), Ty::Map(l, b)) if k == l && as_read(a) == as_read(b) => Some(0),
            (Ty::Int, Ty::IntN("Int32")) | (Ty::IntN(_), Ty::Int) => Some(1),
            (Ty::Int | Ty::IntN(_), Ty::IntN(_)) => Some(2),
            (a, Ty::Float | Ty::Float32) if a.is_float() => Some(1),
            (a, Ty::Float) if a.is_int() => Some(3),
            (a, Ty::Float32) if a.is_int() => Some(4),
            (Ty::QtEnum(a), Ty::Flags(b)) => plain(a == b, 1),
            (Ty::QtEnum(_), Ty::Int) => Some(3),
            (Ty::QtEnum(_), Ty::IntN(_)) => Some(3),
            // C++ passes combined flags where it takes an `int`.
            (Ty::Flags(_), Ty::IntN("Int32")) => Some(3),
            (Ty::Flags(_), Ty::Int | Ty::IntN(_)) => Some(4),
            (Ty::Object(a), Ty::Object(b)) => self.sym.upcast_distance(a, b),
            (from, Ty::List(_) | Ty::Map(..)) if from.owns_elements() && !to.owns_elements() => {
                let view = from.view_of_owned()?;
                self.cost(&view, to, false).map(|c| c + 1)
            }
            (Ty::Owned(a), Ty::Owned(b)) => self.cost(a, b, false),
            (Ty::Owned(a), Ty::Object(_) | Ty::Optional(_) | Ty::Weak(_) | Ty::Interface(_)) => {
                self.cost(a, to, false).map(|c| c + 1)
            }
            (Ty::Object(_), Ty::Weak(b)) => self.cost(from, &Ty::Object(b.clone()), false).map(|c| c + 1),
            (Ty::Optional(a), Ty::Weak(b)) => self.cost(a, &Ty::Object(b.clone()), false).map(|c| c + 1),
            (Ty::Optional(a), Ty::Optional(b)) if a.is_pointer() => self.cost(a, b, false),
            (_, Ty::Optional(b)) if !matches!(from, Ty::Optional(_)) => self.cost(from, b, implicit).map(|c| c + 1),
            (Ty::Struct(a), Ty::Struct(b)) if self.sym.upcast_distance(a, b).is_some() => {
                self.sym.upcast_distance(a, b)
            }
            // A picture is a value, but painting on it needs its address.
            (Ty::Struct(a), Ty::Object(b)) if implicit => self.sym.upcast_distance(a, b).map(|c| c + 2),
            (_, Ty::Struct(n)) if implicit => self.implicit_init(from, n).map(|(c, _)| c + 6),
            (Ty::Null, Ty::WeakClass(_)) => Some(1),
            (t, Ty::WeakClass(class)) if *t == **class => Some(1),
            (Ty::Optional(t), Ty::WeakClass(class)) if t == class => Some(1),
            (Ty::Object(a) | Ty::Class(a, _), Ty::Interface(i)) => plain(self.sym.conforms(a, i), 1),
            (Ty::Weak(a), Ty::Optional(b)) => self.cost(&Ty::Object(a.clone()), b, false).map(|c| c + 1),
            // A function value may be passed on to where it is only called.
            (Ty::Fn(a) | Ty::LocalFn(a), Ty::LocalFn(b)) => (a == b).then_some(0),
            _ => None,
        }
    }

    /// Converts `val` to `to`, reporting a mismatch at `span`.
    pub fn coerce(&mut self, val: Val, to: &Ty, span: Span) -> Val {
        if val.ty == *to {
            if self.is_unique(to) && val.lvalue {
                return self.move_out(val, to.clone(), span);
            }
            // A temporary that was stored under a name is given away by it.
            if self.sym.is_move_only(to) && val.code.starts_with("cute_t") && is_word(&val.code) {
                let code = format!("std::move({})", val.code);
                return Val { code, ..val };
            }
            return val;
        }
        // The type of the field was refused where it is declared.
        if matches!(to, Ty::Owned(t) if **t == Ty::Error) {
            return Val { ty: to.clone(), ..val };
        }
        if self.cost(&val.ty, to, true).is_none() {
            let found = val.ty.clone();
            if found.is_local_fn() && to.signature() == found.signature() {
                return self.fail(self.cannot_keep(&val.code, &found), span);
            }
            let want = to.non_null().unwrap_or_else(|| to.clone());
            let have = found.non_null().unwrap_or_else(|| found.clone());
            if let (Ty::Interface(interface), Ty::Struct(name)) = (&want, &have) {
                if self.sym.conforms(name, interface) {
                    let message =
                        format!("a `struct` cannot be used as a `{interface}`; use `<T: {interface}>` or a `class`");
                    return self.fail(message, span);
                }
            }
            // A Qt class cannot declare conformance; an object built on it can.
            if let (Ty::Interface(interface), Some(name)) = (&want, have.object()) {
                if self.sym.types.get(name).is_some_and(|t| t.is_extern) {
                    let message = format!(
                        "the Qt class `{name}` does not conform to `{interface}`; declare `object Name: {name}, {interface}`"
                    );
                    return self.fail(message, span);
                }
            }
            let hint = match (&want, &have) {
                (to, Ty::Float | Ty::Float32) if to.is_int() => "; `Int(x)` converts it",
                _ => "",
            };
            return self.fail(format!("expected `{to}`, found `{found}`{hint}"), span);
        }
        if matches!(val.ty, Ty::Error | Ty::Never) || *to == Ty::Error {
            return Val { ty: to.clone(), ..val };
        }
        let child_of_self = val.child_of_self;
        let borrow = val.borrow.clone();
        let cpp_to = self.cpp(to);
        if val.ty.owns_elements() && !to.owns_elements() {
            return self.borrowed_view(val, to);
        }
        let mut out = match (&val.ty, to) {
            (Ty::Null, t) if t.non_null().is_some_and(|t| !t.is_pointer()) && matches!(t, Ty::Optional(_)) => {
                Val::new(format!("{cpp_to}()"), t.clone())
            }
            (Ty::Null, Ty::WeakClass(_)) => Val::new(format!("{cpp_to}()"), to.clone()),
            (Ty::Null, t) => Val::new("nullptr", t.clone()),
            (_, Ty::WeakClass(_)) => Val::new(format!("{cpp_to}({})", val.code), to.clone()),
            (Ty::EmptyList | Ty::EmptyMap, t) => Val::new(format!("{cpp_to}()"), t.clone()),
            (a, b) if (a.is_int() || a.is_float()) && (b.is_int() || b.is_float()) => {
                if let (Ty::IntN(name), Some(n)) = (b, literal_value(&val.code)) {
                    let (least, greatest) = sized_range(name);
                    if n < least || n > greatest {
                        let message = format!("{n} does not fit in `{name}`, which goes from {least} to {greatest}");
                        return self.fail(message, span);
                    }
                }
                let narrows = matches!(b, Ty::IntN(_));
                let cast = if self.checked && narrows {
                    "cute::narrow"
                } else {
                    "static_cast"
                };
                match plain_literal(&val.code) {
                    digits if digits != val.code && *b == Ty::IntN("Int32") => Val::new(digits, to.clone()),
                    code => Val::new(format!("{cast}<{cpp_to}>({code})"), to.clone()),
                }
            }
            (Ty::QtEnum(_), Ty::Flags(_)) => Val::new(format!("{cpp_to}({})", val.code), to.clone()),
            (Ty::QtEnum(_) | Ty::Flags(_), _) if to.is_int() => {
                Val::new(format!("static_cast<{cpp_to}>({})", val.code), to.clone())
            }
            (Ty::Owned(_), Ty::Owned(_)) if val.lvalue => self.move_out(val, to.clone(), span),
            (Ty::Owned(_), Ty::Owned(_)) => Val { ty: to.clone(), ..val },
            // Shared, taken over or borrowed: the constructors of `cute::Any`
            // tell them apart by the type of the C++ value.
            (from, t) if is_interface(t) && !is_interface(from) => {
                Val::new(format!("{cpp_to}({})", val.code), to.clone())
            }
            (Ty::Owned(_), _) => Val::new(format!("{}.get()", val.op()), to.clone()),
            // A `QPointer` is not made from a checked reference directly. Like
            // `T?`, the weak reference reads null when the object is gone.
            (Ty::Object(_), Ty::Weak(n)) => {
                let class = self.use_type(n);
                Val::new(format!("cute::Weak<{class}>({}).data()", val.code), to.clone())
            }
            (Ty::Optional(_), Ty::Optional(_)) => Val { ty: to.clone(), ..val },
            (from, Ty::Optional(inner)) if !inner.is_pointer() => {
                let _ = from;
                let converted = self.coerce(val, inner, span);
                Val::new(format!("{cpp_to}({})", converted.code), to.clone())
            }
            (Ty::Struct(a), Ty::Struct(b)) if self.sym.upcast_distance(a, b).is_some() => Val { ty: to.clone(), ..val },
            (Ty::Struct(_), t) if t.object().is_some() => {
                if !val.lvalue {
                    return self.fail("store this value in a variable first; its address is needed", span);
                }
                Val::new(format!("&{}", val.op()), to.clone())
            }
            (_, Ty::Struct(n)) => {
                let param = self.implicit_init(&val.ty, n).map(|(_, p)| p).unwrap_or(Ty::Error);
                let converted = self.coerce(val, &param, span);
                Val::new(format!("{cpp_to}({})", converted.code), to.clone())
            }
            _ => Val { ty: to.clone(), ..val },
        };
        out.child_of_self = child_of_self;
        if !to.is_owner() {
            out.borrow = borrow;
        }
        out
    }

    /// Whether `code` names a variable that ends with the function or closure
    /// whose first scope is `frame`. Returning such a variable may empty it.
    fn ends_here(&self, code: &str, frame: usize) -> bool {
        let mut vars = self.scopes.iter().skip(frame).flat_map(|s| &s.vars);
        vars.any(|v| v.cname == code && v.part_of.is_none())
    }

    fn is_param_value(&self, code: &str) -> bool {
        self.scopes
            .iter()
            .flat_map(|s| &s.vars)
            .any(|v| v.is_param && v.cname == code)
    }

    /// Why a local closure or a parameter cannot go where values are kept.
    fn cannot_keep(&self, code: &str, ty: &Ty) -> String {
        let var = self.scopes.iter().rev().flat_map(|s| &s.vars).find(|v| v.cname == code);
        match var {
            Some(v) if v.is_param => format!(
                "`{}` is only valid during this call; mark the parameter `@stored` to keep it",
                v.name
            ),
            Some(v) => format!(
                "`{0}` refers to the variables around it, so it cannot be kept; give it a type: `let {0}: {ty} = ...`",
                v.name
            ),
            None => "this closure refers to the variables around it, so it cannot be kept".into(),
        }
    }

    /// A value of this type is moved where it is named, not copied.
    fn is_unique(&self, ty: &Ty) -> bool {
        ty.is_unique() || self.sym.is_move_only(ty)
    }

    /// Whether what `val` names is a local variable that may give its value
    /// away. A field or a parameter would be copied in C++ instead.
    fn can_give(&self, val: &Val) -> bool {
        let place = if val.root.is_empty() { &val.code } else { &val.root };
        let mut vars = self.scopes.iter().rev().flat_map(|s| s.vars.iter().rev());
        vars.find(|v| v.cname == *place)
            .is_some_and(|v| !v.is_param && !v.stays)
    }

    fn move_out(&mut self, val: Val, ty: Ty, span: Span) -> Val {
        if self.sym.is_move_only(&ty) && !self.can_give(&val) {
            let message = format!(
                "a `{ty}` cannot be copied, and only a local variable can give its own away: \
                 a field, a parameter or part of another value keeps it"
            );
            return self.fail(message, span);
        }
        if self.cannot_move(&val, &ty, span) {
            return Val::error();
        }
        let closure = self.scopes.iter().rposition(|s| s.closure.is_some()).unwrap_or(0);
        let place = if val.root.is_empty() { &val.code } else { &val.root };
        let at = |s: &Scope| s.vars.iter().rposition(|v| v.cname == *place);
        let found = (0..self.scopes.len())
            .rev()
            .find_map(|d| at(&self.scopes[d]).map(|i| (d, i)));
        if let Some((depth, index)) = found {
            let var = &mut self.scopes[depth].vars[index];
            if var.captured || var.matched {
                let by = if var.captured {
                    "a closure uses it"
                } else {
                    "this `match` looks into it"
                };
                let message = format!("`{}` cannot give its value away: {by}", var.name);
                return self.fail(message, span);
            }
            var.state.moved = true;
            let name = var.name.clone();
            if let Some(whole) = var.part_of.clone() {
                let vars = self.scopes.iter_mut().flat_map(|s| &mut s.vars);
                for outer in vars.filter(|v| v.cname == whole) {
                    outer.state.moved = true;
                }
            }
            if depth < closure {
                self.error(format!("a closure cannot give away `{name}`: it may run again"), span);
            }
            self.invalidate(place, &name, Some(""));
        } else if let Some(field) = &val.field {
            if field.kind != FieldKind::Var || field.ty.non_null().is_none() {
                let message = format!(
                    "`{}` cannot be moved out of its field: only an `owned var` whose type has a `?` can become empty",
                    field.name
                );
                self.error(message, span);
            }
            self.invalidate(&format!("field:{}", field.name), &field.name, Some(&val.base));
        }
        // Whoever gets it may delete it, also while a method runs on it.
        self.acts.direct = true;
        Val::new(format!("std::move({})", val.code), ty)
    }

    fn widen(&mut self, val: Val) -> Val {
        let wide = val.ty.widened();
        if wide == val.ty {
            val
        } else {
            let cpp = self.cpp(&wide);
            Val::new(format!("{cpp}({})", val.code), wide)
        }
    }

    // ----- statements -----

    /// Lowers a whole function body and returns its lines.
    pub fn body(&mut self, block: &Block, end: Span) -> Vec<String> {
        self.aliases.clear();
        self.holds.clear();
        let errors = self.errors.len();
        let ret = self.ctx.ret.clone().unwrap_or(Ty::Unit);
        let sink = if ret == Ty::Unit { Sink::Discard } else { Sink::Return };
        let (mut lines, diverges) = self.capture(|s| s.block(block, sink));
        if !diverges && ret != Ty::Unit && self.errors.len() == errors {
            self.error(format!("not every path returns a `{ret}`"), end);
        }
        if self.ctx.is_async {
            self.uses_async = true;
            if !diverges {
                lines.push("co_return;".into());
            }
        }
        self.find_cycles();
        lines
    }

    /// Returns true when control never reaches the end of the block.
    pub fn block(&mut self, block: &Block, sink: Sink) -> bool {
        self.push_scope();
        let mut diverges = false;
        for (i, stmt) in block.stmts.iter().enumerate() {
            let last = i + 1 == block.stmts.len();
            self.emit(format!("{LINE_MARK}{}", stmt.span.start));
            let outer = std::mem::take(&mut self.borrow);
            diverges |= match &stmt.kind {
                StmtKind::Expr(e) if last && !matches!(sink, Sink::Discard) => self.into(e, sink),
                StmtKind::Expr(e) => self.discard(e),
                _ => self.stmt(stmt),
            };
            self.borrow = outer;
        }
        let ends_with_value = matches!(block.stmts.last().map(|s| &s.kind), Some(StmtKind::Expr(_)));
        if !ends_with_value && !diverges {
            self.finish_without_value(sink, block.span);
        }
        self.pop_scope();
        diverges
    }

    fn finish_without_value(&mut self, sink: Sink, span: Span) {
        let end = Span {
            start: span.end.saturating_sub(1),
            ..span
        };
        match sink {
            Sink::Discard => {}
            Sink::Return => match self.ctx.ret.clone() {
                None => self.ctx.ret = Some(Ty::Unit),
                Some(Ty::Unit) => {}
                // `body` reports the missing return with the function's type.
                Some(_) => {}
            },
            Sink::Slot(i) => match self.slots[i].ty.clone() {
                None => self.slots[i].ty = Some(Ty::Unit),
                Some(Ty::Unit) => {}
                Some(ty) => self.error(format!("this block must end with a `{ty}`"), end),
            },
        }
    }

    /// Lowers a statement. An object that only the statement keeps is deleted
    /// at its end, also where the C++ variable for it lives longer.
    /// An expression whose value nothing keeps. An item that it took out of
    /// its owner is deleted right there, which the name it went by shows.
    fn discard(&mut self, e: &Expr) -> bool {
        let outer = self.removes.take();
        self.discarded = matches!(e.kind, ExprKind::Call(..)).then_some(e.span);
        let diverges = self.into(e, Sink::Discard);
        self.discarded = None;
        let removes = std::mem::replace(&mut self.removes, outer);
        if let Some((at, name, call)) = removes {
            // Only a call that is the statement, and not through `?.`.
            if let ExprKind::Call(callee, _) = &e.kind {
                if matches!(&callee.kind, ExprKind::Member { name, optional: false, .. } if name.span == at) {
                    if let Some(var) = self.var_mut(&name) {
                        var.state.removed = Some(call);
                    }
                }
            }
        }
        diverges
    }

    fn stmt(&mut self, stmt: &Stmt) -> bool {
        let start = self.buf.len();
        let outer = std::mem::take(&mut self.temporaries);
        let ends = self.stmt_body(stmt);
        let mut ours = std::mem::replace(&mut self.temporaries, outer);
        if !ends {
            ours.retain(|t| in_scope(&self.buf[start..], t));
            for tmp in ours.iter().rev() {
                self.emit(format!("cute::drop({tmp});"));
            }
        }
        ends
    }

    fn stmt_body(&mut self, stmt: &Stmt) -> bool {
        match &stmt.kind {
            StmtKind::Expr(e) => return self.discard(e),
            StmtKind::Let {
                mutable,
                name,
                ty,
                init,
            } => return self.let_stmt(*mutable, name, ty.as_ref(), init),
            StmtKind::Assign { target, op, value } => return self.assign(target, op, value),
            StmtKind::Return(value) => return self.return_stmt(value.as_ref(), stmt.span),
            StmtKind::Break | StmtKind::Continue => {
                let is_break = matches!(stmt.kind, StmtKind::Break);
                self.jumps += 1;
                let word = if is_break { "break" } else { "continue" };
                match self.ctx.loops.last_mut() {
                    Some(broken) => *broken |= is_break,
                    None => self.error(format!("`{word}` outside a loop"), stmt.span),
                }
                let here = Some(self.flow());
                if let Some(paths) = self.loop_flows.last_mut() {
                    let path = if is_break {
                        &mut paths.breaks
                    } else {
                        &mut paths.continues
                    };
                    *path = join(path.take(), here);
                }
                self.emit(format!("{word};"));
                return true;
            }
            StmtKind::For { var, iter, body } => self.for_stmt(var, iter, body),
            StmtKind::While { cond, body } => return self.while_stmt(cond, body),
            StmtKind::Assert { cond, note } => self.assert_stmt(cond, note.as_ref(), stmt.span),
            StmtKind::AssertStops { text, body } => self.assert_stops_stmt(text, body, stmt.span),
            StmtKind::On(h) => {
                if let Some(code) = self.handler(h) {
                    self.emit(format!("{code};"));
                }
            }
        }
        false
    }

    fn let_stmt(&mut self, mutable: bool, name: &Name, ty: Option<&TypeRef>, init: &Expr) -> bool {
        if let Some(t) = ty {
            self.refer_to_params(t);
        }
        let declared = ty.map(|t| match self.sym.resolve(t, &self.ctx.type_params) {
            Ok(t) => {
                self.require_keys(&t, name.span);
                t
            }
            Err(d) => {
                self.errors.push(d);
                Ty::Error
            }
        });
        let value = match &declared {
            None => self.function_value(init, Want::Infer),
            Some(_) => None,
        };
        let val = match value {
            Some(val) => val,
            None => self.expr(init, declared.as_ref()),
        };
        if val.ty == Ty::Never {
            self.declare(name, Ty::Error, mutable);
            return true;
        }
        let (val, ty) = match declared {
            Some(t) => (self.coerce(val, &t, init.span), t),
            None => {
                let ty = match &val.ty {
                    Ty::Null | Ty::EmptyList | Ty::EmptyMap => {
                        let message = format!("cannot infer the type of `{}`; write it after the name", name.text);
                        self.error(message, name.span);
                        Ty::Error
                    }
                    Ty::Unit => {
                        self.error("this expression has no value", init.span);
                        Ty::Error
                    }
                    // Naming an owned variable again only borrows it.
                    Ty::Owned(t) if val.lvalue => (**t).clone(),
                    t if val.lvalue && t.owns_elements() => t.view_of_owned().unwrap_or(Ty::Error),
                    t => t.widened(),
                };
                (self.coerce(val, &ty, init.span), ty)
            }
        };
        // A function or method name takes this path without `expr`.
        if let (Ty::Fn(_) | Ty::LocalFn(_), Some(held)) = (&ty, self.sym.held_move_only(&ty).cloned()) {
            let message = format!("a function value cannot take a `{held}`, which cannot be copied");
            self.error(message, init.span);
        }
        if name.text == "_" {
            self.emit(format!("(void){};", val.op()));
            return false;
        }
        let cname = self.declare(name, ty.clone(), mutable);
        let painted = self.sym.is_picture(&ty).then(|| painted(&cname));
        if let Some(var) = self.scopes.last_mut().and_then(|s| s.vars.last_mut()) {
            var.captures_nothing = val.captures_nothing;
        }
        if !mutable && matches!(ty, Ty::Class(..)) {
            self.note_alias(name.span, init);
        }
        if !ty.is_owner() && self.depends(&ty) {
            // A closure or call may use temporaries; its result is checked.
            let limit = if ty.signature().is_some() {
                TEMPORARY
            } else {
                self.scopes.len()
            };
            self.check_outlives(&val.borrow, limit, &format!("`{}`", name.text), init.span);
        }
        self.declared_from(&val.borrow);
        if ty.holds_generic() {
            self.share_group(&name.text, init);
        }
        let source = self.source_of(init, &ty);
        self.set_source(&name.text, source);
        self.set_lent(&name.text, init);
        if let Some(var) = self.scopes.last_mut().and_then(|s| s.vars.last_mut()) {
            var.child_of_self = val.child_of_self;
        }
        self.declared_here();
        let cpp = self.cpp_local(&ty);
        if cpp.starts_with("cute::Weak<") {
            // Direct initialisation: `cute::Checked` converts to a pointer first.
            self.emit(format!("{cpp} {cname}{{{}}};", val.code));
        } else {
            self.emit(format!("{cpp} {cname} = {};", plain_literal(&val.code)));
        }
        if let Some(line) = painted {
            self.emit(line);
        }
        false
    }

    fn return_stmt(&mut self, value: Option<&Expr>, span: Span) -> bool {
        let word = if self.ctx.is_async { "co_return" } else { "return" };
        match value {
            Some(e) => {
                if self.ctx.ret == Some(Ty::Unit) {
                    let message = if self.ctx.in_handler {
                        "a handler cannot return a value"
                    } else {
                        "this function returns nothing"
                    };
                    self.error(message, e.span);
                    return true;
                }
                self.into(e, Sink::Return);
            }
            None => {
                match self.ctx.ret.clone() {
                    None => self.ctx.ret = Some(Ty::Unit),
                    Some(Ty::Unit | Ty::Error) => {}
                    Some(ty) => self.error(format!("`return` needs a `{ty}`"), span),
                }
                if !self.ctx.in_closure {
                    self.check_fields(Some(span));
                }
                self.emit(format!("{word};"));
            }
        }
        true
    }

    fn for_stmt(&mut self, var: &Name, iter: &Expr, body: &Block) {
        let source = self.expr(iter, None);
        // `for` over an owned or child list skips what was deleted elsewhere;
        // over a borrowed one it stops there.
        let skips = source.skips_dead || source.ty.owns_elements();
        let elem = match &source.ty {
            Ty::List(t) if source.ty.owns_elements() => t.object().map_or(Ty::Error, |n| Ty::Object(n.into())),
            Ty::Range => Ty::Int,
            Ty::List(t) | Ty::Set(t) => as_read(t),
            Ty::Struct(n) if n == "QJsonArray" => {
                self.use_type("QJsonValue");
                Ty::Struct("QJsonValue".into())
            }
            Ty::Error => Ty::Error,
            Ty::Struct(n) if n == "QJsonObject" => {
                self.error("iterate over `.keys()` of a `QJsonObject`", iter.span);
                Ty::Error
            }
            Ty::Map(..) => {
                self.error("iterate over `.keys()` or `.values()` of a map", iter.span);
                Ty::Error
            }
            t => {
                let message = format!("cannot iterate over `{t}`");
                self.error(message, iter.span);
                Ty::Error
            }
        };
        // A copy keeps the loop valid when the body changes the container.
        let range = self.fresh();
        let temporary = source.borrow.depth() == TEMPORARY;
        if source.ty.owns_elements() {
            if source.lvalue {
                self.emit(format!("const auto {range} = {}.view();", source.op()));
            } else {
                // The new list lives as long as the loop.
                self.emit("{");
                self.emit(format!("auto {range}_owner = {};", source.code));
                self.emit(format!("const auto {range} = {range}_owner.view();"));
            }
        } else {
            if temporary && source.ty.holds_object() {
                self.check_outlives(&source.borrow, self.scopes.len(), "the loop", iter.span);
            }
            self.emit(format!("const auto {range} = {};", source.code));
        }
        self.push_scope();
        let ty = elem;
        let cname = self.declare(var, ty.clone(), false);
        self.declared_from(&source.borrow);
        let place = self.source_of(iter, &ty);
        self.set_source(&var.text, place);
        self.set_lent(&var.text, iter);
        let awaits = self.awaits;
        let (lines, _) = self.loop_body(body);
        // Each round takes the next object from a list made before the loop.
        if awaits != self.awaits && self.unwaitable(&ty) {
            self.error(
                "`await` in a loop over objects that are not QObjects: they may be deleted while it waits",
                iter.span,
            );
        }
        let used = self.scopes.last().is_some_and(|s| s.vars[0].used);
        self.scopes.pop();
        // A loop over objects stops at a deleted one, used or not.
        let checks = matches!(ty, Ty::Object(_) | Ty::Param(_)) && !matches!(source.ty, Ty::Range);
        let skips = skips && matches!(ty, Ty::Object(_));
        let unused = if used || checks || skips {
            ""
        } else {
            "[[maybe_unused]] "
        };
        let decl = match &ty {
            Ty::Object(_) => format!("const {} &{cname}", self.cpp_local(&ty)),
            _ if self.is_weak(&ty) => format!("const {} &{cname}", self.cpp_local(&ty)),
            Ty::Int | Ty::Float | Ty::Bool => format!("{} {cname}", self.cpp(&ty)),
            // A copy, which can be painted on.
            _ if self.sym.is_picture(&ty) => format!("auto {cname}"),
            _ => format!("const auto &{cname}"),
        };
        self.emit(format!("for ({unused}{decl} : {range}) {{"));
        if skips {
            self.emit(format!("if (!{cname}.alive()) continue;"));
        } else if checks {
            self.emit(format!("cute::check({cname});"));
        } else if self.sym.is_picture(&ty) {
            self.emit(painted(&cname));
        }
        self.buf.extend(lines);
        self.emit("}");
        if source.ty.owns_elements() && !source.lvalue {
            self.emit("}");
        }
    }

    fn while_stmt(&mut self, cond: &Expr, body: &Block) -> bool {
        let forever = matches!(cond.kind, ExprKind::Bool(true));
        let before = self.flow();
        let (setup, test) = self.capture(|s| s.expr_as(cond, &Ty::Bool));
        let (lines, broken) = self.loop_body(body);
        let after = self.flow();
        if after != before {
            // The condition runs again after the body, or after itself.
            self.capture(|s| s.expr_as(cond, &Ty::Bool));
            self.set_flow(Some(after));
        }
        if setup.is_empty() {
            self.emit(format!("while ({}) {{", test.code));
        } else {
            self.emit("while (true) {");
            self.buf.extend(setup);
            self.emit(format!("if (!{}) break;", test.op()));
        }
        self.buf.extend(lines);
        self.emit("}");
        forever && !broken
    }

    /// Lowers a loop body; also says whether it contains a `break`.
    fn loop_body(&mut self, body: &Block) -> (Vec<String>, bool) {
        let before = self.flow();
        let run = |s: &mut Self| {
            s.ctx.loops.push(false);
            s.loop_flows.push(LoopFlow::default());
            let (lines, diverges) = s.capture(|s| s.block(body, Sink::Discard));
            let paths = s.loop_flows.pop().unwrap_or_default();
            let broken = s.ctx.loops.pop().unwrap_or(false);
            let end = (!diverges).then(|| s.flow());
            (lines, broken, join(end, paths.continues), paths.breaks)
        };
        let (lines, broken, again, breaks) = run(self);
        let next = join(again.clone(), Some(before.clone()));
        if next.as_ref().is_some_and(|n| *n != before) {
            // The next round starts with what this one moved or replaced.
            self.set_flow(next.clone());
            run(self);
        }
        self.set_flow(join(next, breaks));
        (lines, broken)
    }

    // ----- values into sinks -----

    fn sink_type(&self, sink: Sink) -> Option<Ty> {
        match sink {
            Sink::Discard => None,
            Sink::Return => self.ctx.ret.clone(),
            Sink::Slot(i) => self.slots[i].ty.clone(),
        }
    }

    /// Lowers `e` so that its value ends up in `sink`; true when it diverges.
    pub fn into(&mut self, e: &Expr, sink: Sink) -> bool {
        match &e.kind {
            ExprKind::Block(b) => {
                self.emit("{");
                let diverges = self.block(b, sink);
                self.emit("}");
                diverges
            }
            ExprKind::If { cond, then, otherwise } => self.if_into(cond, then, otherwise.as_deref(), sink, e.span),
            ExprKind::Match(scrutinee, arms) => self.match_into(scrutinee, arms, sink),
            _ => {
                let expected = self.sink_type(sink);
                if !matches!(sink, Sink::Discard) {
                    let val = self.expr(e, expected.as_ref());
                    return self.put(val, sink, e);
                }
                let (lines, diverges) = self.capture(|s| {
                    let val = s.expr(e, None);
                    s.put(val, sink, e)
                });
                // Temporaries end with the statement.
                let has_temporaries = lines.len() > 1;
                if has_temporaries {
                    self.emit("{");
                }
                self.buf.extend(lines);
                if has_temporaries {
                    self.emit("}");
                }
                diverges
            }
        }
    }

    fn put(&mut self, val: Val, sink: Sink, e: &Expr) -> bool {
        if val.ty == Ty::Never {
            return true;
        }
        match sink {
            Sink::Discard => {
                if matches!(val.ty, Ty::Job(_) | Ty::Stream(..)) && !matches!(e.kind, ExprKind::Ident(..)) {
                    self.error("this job is cancelled at once: keep the handle or `await` it", e.span);
                }
                match &val.ty {
                    Ty::Result(..) => self.error("unused `Result`", e.span),
                    Ty::Task(t) if matches!(**t, Ty::Result(..)) => self.error("unused `Result`", e.span),
                    _ => {}
                }
                if matches!(val.ty, Ty::Unit | Ty::Task(_)) {
                    if !val.code.is_empty() {
                        self.emit(format!("{};", val.code));
                    }
                } else {
                    self.emit(format!("(void){};", val.op()));
                }
                false
            }
            Sink::Return => {
                let word = if self.ctx.is_async { "co_return" } else { "return" };
                let ty = match self.ctx.ret.clone() {
                    Some(t) => t,
                    None => {
                        let limit = self.scopes.iter().rposition(|s| s.closure.is_some()).unwrap_or(0);
                        let t = self.inferred(&val, limit, e.span);
                        self.ctx.ret = Some(t.clone());
                        t
                    }
                };
                if ty == Ty::Unit && val.ty == Ty::Unit {
                    self.emit(format!("{};", val.code));
                    return false;
                }
                // The application object is destroyed as `main` returns, and
                // a job that does not stop then must not end with another code.
                let mut val = val;
                if self.ctx.in_main && !self.ctx.in_closure && ty == Ty::Int {
                    val.code = format!("cute::program_code({})", val.code);
                }
                let limit = self.scopes.iter().rposition(|s| s.closure.is_some()).unwrap_or(0);
                if ty.is_local_fn() && self.ctx.in_closure && !val.captures_nothing {
                    self.error(
                        "a closure cannot return a local closure; write the type, as in `fn(Int) -> fn(Int)`",
                        e.span,
                    );
                }
                let borrows = self.depends(&ty);
                if borrows && !ty.is_owner() {
                    let checked = self.ctx.checked_ret
                        && !self.ctx.in_closure
                        && (self.is_guarded(&ty) || self.holds_checked(&ty));
                    let borrow = self.settled(&val.borrow, limit, checked);
                    if let Some(owner) = borrow.outlived_by(limit) {
                        let what = owner.text.clone();
                        self.error(
                            format!("returns a borrowed reference to {what}, which is deleted at the end of its scope"),
                            e.span,
                        );
                        return true;
                    }
                    if let Some(frame) = self.scopes.get_mut(limit).and_then(|s| s.closure.as_mut()) {
                        frame.returned.add(&borrow);
                    }
                }
                let mut val = self.coerce(val, &ty, e.span);
                // An owned list is turned into plain pointers as it is released.
                if self.ctx.raw_ret && !self.ctx.in_closure && !ty.owns_elements() {
                    val.code = self.plain_for_qt(val.code, &ty);
                }
                if self.ctx.releases_ret && !self.ctx.in_closure && ty.owns_elements() {
                    self.release_list(&val.code, &ty);
                    return true;
                }
                if self.ctx.releases_ret && !self.ctx.in_closure {
                    let cpp = self.cpp(&ty);
                    let code = format!("{cpp}({}).release()", val.code);
                    match ty.object().filter(|_| self.ctx.gives_ret).map(str::to_string) {
                        Some(object) => {
                            self.uses_qml_runtime = true;
                            let class = self.use_type(&object);
                            self.emit(format!("return cute::give<{class}>({code});"));
                        }
                        None => self.emit(format!("return {code};")),
                    }
                    return true;
                }
                if self.ctx.keeps_ret && !self.ctx.in_closure {
                    // Only plain lists reach QML; a checked one is Cute's own.
                    if self.ctx.raw_ret && matches!(&ty, Ty::List(t) | Ty::Map(_, t) if t.object().is_some()) {
                        self.uses_qml_runtime = true;
                        let code = self.watched_return(&ty, &val.code);
                        self.emit(format!("return cute::keep_all({code});"));
                        return true;
                    }
                    if let Some(object) = ty.object().map(str::to_string) {
                        self.uses_qml_runtime = true;
                        let class = self.use_type(&object);
                        let code = self.watched_return(&ty, &val.code);
                        self.emit(format!("return cute::keep<{class}>({code});"));
                        return true;
                    }
                }
                // Returning a local moves it already.
                let moved = val.code.strip_prefix("std::move(").and_then(|c| c.strip_suffix(')'));
                let vars = self.scopes.iter().flat_map(|s| &s.vars);
                let is_reference = vars
                    .into_iter()
                    .any(|v| v.part_of.is_some() && Some(&*v.cname) == moved);
                let is_name = |c: &&str| !is_reference && is_word(c);
                let code = moved.filter(is_name).unwrap_or(plain_literal(&val.code));
                let code = self.watched_return(&ty, code);
                let code = code.as_str();
                if self.ctx.is_async && !val.code.starts_with("std::move(") && !self.ends_here(code, limit) {
                    self.emit(format!("{word} cute::returned({code});"));
                } else {
                    self.emit(format!("{word} {code};"));
                }
                true
            }
            Sink::Slot(i) => {
                let ty = match self.slots[i].ty.clone() {
                    Some(t) if self.slots[i].inferred => {
                        let t = self.widened_to(&t, &val.ty);
                        self.slots[i].ty = Some(t.clone());
                        t
                    }
                    Some(t) => t,
                    None => {
                        let t = self.inferred(&val, self.slots[i].depth, e.span);
                        self.slots[i].ty = Some(t.clone());
                        t
                    }
                };
                if ty == Ty::Unit {
                    if !val.code.is_empty() {
                        self.emit(format!("(void)({});", val.code));
                    }
                    return false;
                }
                let val = self.coerce(val, &ty, e.span);
                self.fill_slot(i, &ty, &val.borrow, e.span);
                self.emit(format!("{} = {};", self.slots[i].name, plain_literal(&val.code)));
                false
            }
        }
    }

    fn fill_slot(&mut self, i: usize, ty: &Ty, borrow: &Borrow, span: Span) {
        if matches!(ty, Ty::LocalFn(_)) {
            self.error("a closure cannot be the value of a block", span);
        }
        let checks_itself = ty.signature().is_some() && !ty.is_local_fn();
        let borrows = self.depends(ty);
        if borrows && !ty.is_owner() && !checks_itself {
            let checked = self.is_guarded(ty) || self.holds_checked(ty);
            let borrow = self.settled(borrow, self.slots[i].depth, checked);
            self.check_outlives(&borrow, self.slots[i].depth, "the value", span);
            self.slots[i].borrow.add(&borrow);
        }
    }

    /// Type of a block's or closure's value, which `depth` scopes outlive.
    fn inferred(&mut self, val: &Val, depth: usize, span: Span) -> Ty {
        match &val.ty {
            Ty::Null | Ty::EmptyList | Ty::EmptyMap => {
                self.error("cannot infer the type of this value", span);
                Ty::Error
            }
            // A variable of the block itself is moved out of it.
            Ty::Owned(t) if val.lvalue && !(is_word(&val.code) && val.borrow.depth() > depth) => (**t).clone(),
            t if val.lvalue && t.owns_elements() && !(is_word(&val.code) && val.borrow.depth() > depth) => {
                t.view_of_owned().unwrap_or(Ty::Error)
            }
            t => t.widened(),
        }
    }

    /// The type of a value whose branches so far gave `ty` when the next one
    /// gives an object of a base class of it.
    fn widened_to(&self, ty: &Ty, next: &Ty) -> Ty {
        let (Some(object), Some(base)) = (ty.object(), next.object()) else {
            return ty.clone();
        };
        if self.sym.upcast_distance(object, base).is_none_or(|steps| steps == 0) {
            return ty.clone();
        }
        let wider = Ty::Object(base.to_string());
        match ty {
            Ty::Object(_) if !matches!(next, Ty::Optional(_)) => wider,
            Ty::Object(_) | Ty::Optional(_) => wider.optional(),
            _ => ty.clone(),
        }
    }

    /// Gives a statement-like expression a temporary to put its value in.
    fn slot(&mut self, ty: Option<Ty>, fill: impl FnOnce(&mut Self, Sink) -> bool) -> Val {
        let name = self.fresh();
        let index = self.slots.len();
        let ty = ty.filter(|t| !matches!(t, Ty::Error));
        self.slots.push(Slot {
            name: name.clone(),
            inferred: ty.is_none(),
            ty,
            depth: self.scopes.len(),
            borrow: Borrow::default(),
        });
        let decl = self.buf.len();
        self.emit("");
        let outer = std::mem::take(&mut self.borrow);
        let diverges = fill(self, Sink::Slot(index));
        self.borrow = outer;
        self.borrow.add(&self.slots[index].borrow);
        match self.slots[index].ty.clone() {
            _ if diverges => Val::new("", Ty::Never),
            None | Some(Ty::Never) => Val::new("", Ty::Never),
            Some(Ty::Unit) => Val::new("", Ty::Unit),
            Some(ty) => {
                let cpp = self.cpp(&ty);
                // No default constructor to rely on.
                if matches!(
                    ty,
                    Ty::Result(..) | Ty::Struct(_) | Ty::Param(_) | Ty::Task(_) | Ty::LocalFn(_)
                ) {
                    self.buf[decl] = format!("std::optional<{cpp}> {name};");
                    Val::new(format!("std::move(*{name})"), ty)
                } else if self.is_guarded(&ty) {
                    // It may outlive what the block deletes at its end.
                    let weak = ty.clone().optional();
                    self.buf[decl] = format!("{} {name};", self.cpp_local(&weak));
                    let read = if self.is_weak(&ty) { "data" } else { "value" };
                    Val::new(format!("{name}.{read}()"), ty)
                } else {
                    self.buf[decl] = format!("{cpp} {name}{{}};");
                    if ty.is_owner() {
                        Val::new(format!("std::move({name})"), ty)
                    } else {
                        Val::new(name, ty)
                    }
                }
            }
        }
    }

    fn if_into(&mut self, cond: &Cond, then: &Block, otherwise: Option<&Expr>, sink: Sink, span: Span) -> bool {
        if matches!(cond, Cond::Expr(_)) {
            return self.if_value(cond, then, otherwise, sink, span);
        }
        // A block, so that a temporary value is released right after.
        self.emit("{");
        let diverges = self.if_value(cond, then, otherwise, sink, span);
        self.emit("}");
        diverges
    }

    fn if_value(&mut self, cond: &Cond, then: &Block, otherwise: Option<&Expr>, sink: Sink, span: Span) -> bool {
        self.push_scope();
        let mut bind = None;
        let mut borrow = Borrow::default();
        match cond {
            Cond::Expr(e) => {
                let test = self.expr_as(e, &Ty::Bool);
                self.emit(format!("if ({}) {{", test.code));
            }
            Cond::Let(name, e) => {
                let mut val = self.expr(e, None);
                // What cannot be copied moves to the new name.
                let move_only = self.sym.is_move_only(&val.ty) && val.ty.non_null().is_some();
                if move_only && val.lvalue {
                    let ty = val.ty.clone();
                    val = self.move_out(val, ty, e.span);
                }
                borrow = val.borrow.clone();
                let inner = match val.ty.non_null() {
                    Some(t) => t,
                    None if val.ty == Ty::Error => Ty::Error,
                    None => {
                        let message = format!("`if let` and `while let` need a nullable value, found `{}`", val.ty);
                        self.error(message, e.span);
                        Ty::Error
                    }
                };
                let tmp = self.fresh();
                let is_std = matches!(&val.ty, Ty::Optional(t) if !t.is_pointer());
                let generic = is_generic(&val.ty);
                let reference = if val.lvalue && matches!(val.ty, Ty::Owned(_)) {
                    "&"
                } else {
                    ""
                };
                self.emit(format!("auto {reference}{tmp} = {};", val.code));
                self.emit(format!("if ({tmp}) {{"));
                bind = Some((name, inner, tmp, (is_std, generic), val.lvalue));
            }
        }
        let before = self.flow();
        if let Some((name, ty, tmp, (is_std, generic), lvalue)) = bind {
            // An owned variable stays the owner; the new name borrows it.
            let (ty, code) = match ty {
                Ty::Owned(t) if lvalue => (*t, format!("{tmp}.get()")),
                Ty::Owned(t) => (Ty::Owned(t), format!("std::move({tmp})")),
                t if self.sym.is_move_only(&t) => (t, format!("std::move(*{tmp})")),
                t if generic => (t, format!("cute::held({tmp})")),
                t if is_std => (t, format!("*{tmp}")),
                t => (t, tmp),
            };
            let cname = self.declare(name, ty.clone(), false);
            self.declared_from(&borrow);
            if let Cond::Let(_, e) = cond {
                let source = self.source_of(e, &ty);
                self.set_source(&name.text, source);
                self.set_lent(&name.text, e);
            }
            self.declared_here();
            let cpp = self.cpp_local(&ty);
            self.emit(format!("{cpp} {cname} = {code};"));
        }
        let jumps = self.jumps;
        let mut diverges = self.block(then, sink);
        let then_ends = diverges && self.jumps == jumps;
        // The variable belongs to the `then` branch only.
        self.pop_scope();
        let after_then = (!diverges).then(|| self.flow());
        let mut else_ends = false;
        self.set_flow(Some(before));
        match otherwise {
            Some(e) => {
                self.emit("} else {");
                let jumps = self.jumps;
                let ends = self.into(e, sink);
                diverges &= ends;
                else_ends = ends && self.jumps == jumps;
                let after_else = (!ends).then(|| self.flow());
                self.set_flow(join(after_then, after_else));
            }
            None => {
                diverges = false;
                self.set_flow(join(after_then, Some(self.flow())));
                if let Some(ty) = self.sink_type(sink).filter(|t| !matches!(t, Ty::Unit | Ty::Error)) {
                    let returns = matches!(sink, Sink::Return);
                    if !returns {
                        self.error(format!("`if` without `else` has no value; expected `{ty}`"), span);
                    }
                }
            }
        }
        self.emit("}");
        let split = otherwise.map_or(span.end, |e| e.span.start);
        let mut arms = vec![(Span { end: split, ..span }, then_ends)];
        arms.extend(otherwise.map(|e| (e.span, else_ends)));
        self.branches.push(Branches { arms });
        diverges
    }

    // ----- match -----

    fn match_into(&mut self, scrutinee: &Expr, arms: &[MatchArm], sink: Sink) -> bool {
        // A block, so that a temporary value is released right after.
        self.emit("{");
        self.push_scope();
        let diverges = self.match_value(scrutinee, arms, sink);
        self.pop_scope();
        self.emit("}");
        diverges
    }

    fn match_value(&mut self, scrutinee: &Expr, arms: &[MatchArm], sink: Sink) -> bool {
        let val = self.expr(scrutinee, None);
        if val.ty == Ty::Never {
            return true;
        }
        let mut val = self.widen(val);
        if matches!(&val.ty, Ty::Owned(t) if matches!(**t, Ty::Optional(_))) && !val.lvalue {
            // Keep the object for the arms, which borrow it.
            let tmp = self.fresh();
            self.emit(format!("auto {tmp} = {};", val.code));
            let borrow = Borrow::of(&tmp, "the matched object".into(), self.scopes.len());
            val = Val {
                borrow,
                ..Val::place(tmp, val.ty.clone())
            };
        }
        let val = match &val.ty {
            Ty::Owned(t) if val.lvalue => {
                let t = (**t).clone();
                self.coerce(val, &t, scrutinee.span)
            }
            _ => val,
        };
        let ty = val.ty.clone();
        let name = self.fresh();
        let move_only = self.sym.is_move_only(&ty);
        let kept = move_only && val.lvalue && !self.can_give(&val);
        let reference = if val.lvalue && (ty.holds_object() && !ty.is_pointer() || move_only) {
            "&"
        } else {
            ""
        };
        // An arm may move an owned object out of the value.
        let constant = if self.is_unique(&ty) { "" } else { "const " };
        self.emit(format!(
            "[[maybe_unused]] {constant}auto {reference}{name} = {};",
            val.code
        ));
        let pats: Vec<Pat> = arms.iter().map(|a| self.pattern(&a.pattern, &ty)).collect();
        let valid = !pats.iter().any(|p| matches!(p, Pat::Invalid)) && ty != Ty::Error;
        let mut exhaustive = true;
        if valid {
            for (i, arm) in arms.iter().enumerate() {
                if pats[..i].iter().any(|earlier| covers(earlier, &pats[i])) {
                    self.error(NEVER_RUNS, arm.pattern.span);
                }
            }
            let missing = self.missing(&pats, &ty);
            if !missing.is_empty() {
                exhaustive = false;
                let list: Vec<String> = missing.iter().map(|m| format!("`{m}`")).collect();
                self.error(
                    format!("match is not exhaustive: missing {}", list.join(", ")),
                    scrutinee.span,
                );
            }
        }
        if arms.is_empty() {
            return false;
        }
        // The bindings refer into a local until the last arm ends.
        let source = if move_only && val.lvalue && !kept {
            let place = if val.root.is_empty() { &val.code } else { &val.root };
            let at = |s: &Scope| s.vars.iter().rposition(|v| v.cname == *place);
            (0..self.scopes.len())
                .rev()
                .find_map(|d| at(&self.scopes[d]).map(|i| (d, i)))
        } else {
            None
        };
        if let Some((d, i)) = source {
            self.scopes[d].vars[i].matched = true;
        }
        let mut diverges = exhaustive;
        let before = self.flow();
        let mut after = None;
        let mut branches = Vec::new();
        for (i, (arm, pat)) in arms.iter().zip(&pats).enumerate() {
            let mut tests = Vec::new();
            let mut binds = Vec::new();
            self.pattern_code(pat, &name, &ty, &mut tests, &mut binds);
            let last = i + 1 == arms.len();
            // Exhaustiveness was checked, so the last arm needs no test.
            let head = match (i, last || tests.is_empty()) {
                (0, true) => "{".to_string(),
                (_, true) => "} else {".to_string(),
                (0, false) => format!("if ({}) {{", tests.join(" && ")),
                (_, false) => format!("}} else if ({}) {{", tests.join(" && ")),
            };
            self.emit(head);
            self.push_scope();
            for (bound, ty, code) in binds {
                let cname = self.declare(&bound, ty.clone(), false);
                self.declared_from(&val.borrow);
                let source = self.source_of(scrutinee, &ty);
                self.set_source(&bound.text, source);
                self.set_lent(&bound.text, scrutinee);
                self.declared_here();
                let decl = match &ty {
                    _ if self.is_guarded(&ty) => self.cpp_local(&ty),
                    t if self.is_unique(t) => "auto &".into(),
                    // A copy, which can be painted on.
                    t if self.sym.is_picture(t) => "auto".into(),
                    _ => "const auto &".into(),
                };
                if decl == "auto &" || reference == "&" {
                    if let Some(var) = self.scopes.last_mut().and_then(|s| s.vars.last_mut()) {
                        var.part_of = Some(val.code.clone());
                        var.stays = kept;
                    }
                }
                if decl.starts_with("cute::Weak<") {
                    self.emit(format!("{decl} {cname}{{{code}}};"));
                } else {
                    self.emit(format!("{decl} {cname} = {code};"));
                }
                if self.sym.is_picture(&ty) {
                    self.emit(painted(&cname));
                }
            }
            self.emit(format!("{LINE_MARK}{}", arm.body.span.start));
            let jumps = self.jumps;
            let ends = self.into(&arm.body, sink);
            diverges &= ends;
            branches.push((arm.body.span, ends && self.jumps == jumps));
            self.pop_scope();
            after = join(after, (!ends).then(|| self.flow()));
            self.set_flow(Some(before.clone()));
            // A pattern that was refused has no tests, and says nothing here.
            if !last && tests.is_empty() && !matches!(pat, Pat::Invalid) {
                self.error(NEVER_RUNS, arms[i + 1].pattern.span);
                break;
            }
        }
        self.branches.push(Branches { arms: branches });
        if let Some((d, i)) = source {
            self.scopes[d].vars[i].matched = false;
        }
        self.set_flow(after);
        self.emit("}");
        diverges
    }

    fn pattern(&mut self, p: &Pattern, ty: &Ty) -> Pat {
        if let PatternKind::Path(path, None) = &p.kind {
            // It would otherwise bind a new name that hides the constant.
            if path.len() == 1 && self.sym.consts.contains_key(&path[0]) && self.is_binding(path, ty) {
                let message = format!(
                    "`{}` is a constant, which a pattern cannot compare with; use `if`",
                    path[0]
                );
                self.error(message, p.span);
                return Pat::Invalid;
            }
        }
        if *ty == Ty::Error {
            // Still declare the names so the arm body checks.
            if let PatternKind::Path(path, args) = &p.kind {
                if let (Some(args), _) = (args, path) {
                    return Pat::Unknown(args.iter().map(|a| self.pattern(a, &Ty::Error)).collect());
                }
                if path.len() == 1 && path[0].starts_with(|c: char| c.is_lowercase()) {
                    return Pat::Bind(Name {
                        text: path[0].clone(),
                        span: p.span,
                    });
                }
            }
            return Pat::Wild;
        }
        let mismatch = |s: &mut Self| {
            s.error(format!("this pattern cannot match a `{ty}`"), p.span);
            Pat::Invalid
        };
        if let (Ty::Optional(inner), false) = (ty, matches!(p.kind, PatternKind::Null | PatternKind::Wildcard)) {
            // `x =>` on a nullable value binds it as it is, null included.
            if !matches!(&p.kind, PatternKind::Path(path, None) if self.is_binding(path, inner)) {
                return match self.pattern(p, inner) {
                    Pat::Invalid => Pat::Invalid,
                    inner => Pat::Case("some".into(), vec![inner]),
                };
            }
        }
        match &p.kind {
            PatternKind::Wildcard => Pat::Wild,
            PatternKind::Null if matches!(ty, Ty::Optional(_)) => Pat::Case("null".into(), Vec::new()),
            PatternKind::Bool(b) if *ty == Ty::Bool => Pat::Case(b.to_string(), Vec::new()),
            PatternKind::Int(v) if ty.is_int() => Pat::Value(v.to_string()),
            PatternKind::Int(v) if ty.is_float() => Pat::Value(format!("{v}.0")),
            PatternKind::Float(v) if ty.is_float() => Pat::Value(format!("{v:?}")),
            PatternKind::Str(s) if *ty == Ty::String => Pat::Value(qstring(s)),
            PatternKind::Path(path, args) => self.path_pattern(p, path, args.as_deref(), ty),
            _ => mismatch(self),
        }
    }

    /// A lone name that is not a case of the matched type is a new variable.
    fn is_binding(&self, path: &[String], ty: &Ty) -> bool {
        let known = match ty {
            Ty::Enum(n) | Ty::QtEnum(n) => self
                .sym
                .enums
                .get(n)
                .is_some_and(|e| e.cases.iter().any(|c| c.name == path[0])),
            Ty::Result(..) => path[0] == "Ok" || path[0] == "Err",
            _ => false,
        };
        path.len() == 1 && !known
    }

    fn path_pattern(&mut self, p: &Pattern, path: &[String], args: Option<&[Pattern]>, ty: &Ty) -> Pat {
        let case = path.last().cloned().unwrap_or_default();
        let scope = path[..path.len() - 1].join(".");
        if args.is_none() && self.is_binding(path, ty) {
            if case.starts_with(|c: char| c.is_ascii_uppercase()) {
                self.error(format!("`{ty}` has no case `{case}`"), p.span);
                return Pat::Invalid;
            }
            return Pat::Bind(Name {
                text: case,
                span: p.span,
            });
        }
        let fields: Vec<Ty> = match ty {
            Ty::Enum(n) => {
                let found = self
                    .sym
                    .enums
                    .get(n)
                    .and_then(|e| e.cases.iter().find(|c| c.name == case));
                match found {
                    Some(c) if scope.is_empty() || scope == *n => {
                        self.refs.push((p.span, c.def));
                        c.fields.iter().map(|(_, t)| t.clone()).collect()
                    }
                    _ => {
                        self.error(format!("`{n}` has no case `{}`", path.join(".")), p.span);
                        return Pat::Invalid;
                    }
                }
            }
            Ty::Result(t, e) => match case.as_str() {
                "Ok" if **t == Ty::Unit => Vec::new(),
                "Ok" => vec![(**t).clone()],
                "Err" => vec![(**e).clone()],
                _ => {
                    self.error("a `Result` is matched with `Ok` and `Err`", p.span);
                    return Pat::Invalid;
                }
            },
            // Qt constants: against their enum, or against `Int` for roles.
            Ty::QtEnum(_) | Ty::Int => {
                let info = if scope.is_empty() {
                    match ty {
                        Ty::QtEnum(n) => self.sym.enums.get(n),
                        _ => None,
                    }
                } else {
                    self.sym.constant(&scope, &case)
                };
                return match info {
                    Some(info) if *ty == Ty::Int || *ty == Ty::QtEnum(info.name.clone()) => {
                        let (enum_name, def) = (info.name.clone(), info.def);
                        self.refs.push((p.span, def));
                        let code = self.enum_constant(&enum_name, &case);
                        if *ty == Ty::Int {
                            Pat::Value(code)
                        } else {
                            Pat::Case(case, Vec::new())
                        }
                    }
                    _ => {
                        self.error(format!("`{}` cannot match a `{ty}`", path.join(".")), p.span);
                        Pat::Invalid
                    }
                };
            }
            _ => {
                self.error(format!("this pattern cannot match a `{ty}`"), p.span);
                return Pat::Invalid;
            }
        };
        let mut args = args.unwrap_or(&[]);
        // `Ok(_)` of a `Result<Unit, E>` says the same as `Ok()`.
        if fields.is_empty() && case == "Ok" && matches!(args, [p] if matches!(p.kind, PatternKind::Wildcard)) {
            args = &[];
        }
        if args.len() != fields.len() {
            self.error(
                format!(
                    "`{case}` has {} values, but the pattern has {}",
                    fields.len(),
                    args.len()
                ),
                p.span,
            );
            return Pat::Invalid;
        }
        let subs: Vec<Pat> = args.iter().zip(&fields).map(|(a, t)| self.pattern(a, t)).collect();
        if subs.iter().any(|s| matches!(s, Pat::Invalid)) {
            return Pat::Invalid;
        }
        Pat::Case(case, subs)
    }

    /// Every constructor of a type, or `None` when it cannot be enumerated.
    fn constructors(&self, ty: &Ty) -> Option<Vec<(String, Vec<Ty>)>> {
        match ty {
            Ty::Bool => Some(vec![("true".into(), vec![]), ("false".into(), vec![])]),
            Ty::Optional(t) => Some(vec![("null".into(), vec![]), ("some".into(), vec![(**t).clone()])]),
            Ty::Result(t, e) => {
                let ok = if **t == Ty::Unit { vec![] } else { vec![(**t).clone()] };
                Some(vec![("Ok".into(), ok), ("Err".into(), vec![(**e).clone()])])
            }
            Ty::Enum(n) | Ty::QtEnum(n) => self.sym.enums.get(n).map(|e| {
                e.cases
                    .iter()
                    .map(|c| (c.name.clone(), c.fields.iter().map(|(_, t)| t.clone()).collect()))
                    .collect()
            }),
            _ => None,
        }
    }

    /// Values no pattern covers, one example per missing constructor.
    fn missing(&self, pats: &[Pat], ty: &Ty) -> Vec<String> {
        let rows: Vec<Vec<Pat>> = pats.iter().map(|p| vec![p.clone()]).collect();
        match self.constructors(ty) {
            None => self
                .uncovered(&rows, std::slice::from_ref(ty))
                .into_iter()
                .flatten()
                .collect(),
            Some(all) => all
                .iter()
                .filter_map(|(name, fields)| {
                    let rest = self.uncovered(&specialize(&rows, name, fields.len()), fields)?;
                    Some(show_case(name, &rest))
                })
                .collect(),
        }
    }

    /// An example of a row of values that no pattern row matches.
    fn uncovered(&self, rows: &[Vec<Pat>], types: &[Ty]) -> Option<Vec<String>> {
        let Some((first, rest)) = types.split_first() else {
            return if rows.is_empty() { Some(Vec::new()) } else { None };
        };
        let used = rows.iter().any(|r| matches!(r[0], Pat::Case(..)));
        if let Some(all) = self.constructors(first).filter(|_| used) {
            return all.iter().find_map(|(name, fields)| {
                let mut types = fields.clone();
                types.extend_from_slice(rest);
                let mut found = self.uncovered(&specialize(rows, name, fields.len()), &types)?;
                let tail = found.split_off(fields.len());
                let mut out = vec![show_case(name, &found)];
                out.extend(tail);
                Some(out)
            });
        }
        let defaults: Vec<Vec<Pat>> = rows
            .iter()
            .filter(|r| matches!(r[0], Pat::Wild | Pat::Bind(_)))
            .map(|r| r[1..].to_vec())
            .collect();
        let tail = self.uncovered(&defaults, rest)?;
        let mut out = vec!["_".to_string()];
        out.extend(tail);
        Some(out)
    }

    fn pattern_code(
        &mut self,
        pat: &Pat,
        code: &str,
        ty: &Ty,
        tests: &mut Vec<String>,
        binds: &mut Vec<(Name, Ty, String)>,
    ) {
        match pat {
            Pat::Wild | Pat::Invalid => {}
            Pat::Unknown(subs) => {
                for sub in subs {
                    self.pattern_code(sub, code, &Ty::Error, tests, binds);
                }
            }
            Pat::Bind(name) => binds.push((name.clone(), ty.clone(), code.to_string())),
            Pat::Value(v) => tests.push(format!("{code} == {v}")),
            Pat::Case(case, subs) => match ty {
                Ty::Bool => tests.push(if case == "true" {
                    code.to_string()
                } else {
                    format!("!{code}")
                }),
                Ty::Optional(inner) => {
                    if case == "null" {
                        tests.push(format!("!{code}"));
                    } else {
                        tests.push(code.to_string());
                        let value = if inner.is_pointer() {
                            code.to_string()
                        } else if matches!(**inner, Ty::Param(_)) {
                            format!("cute::held({code})")
                        } else {
                            format!("(*{code})")
                        };
                        self.pattern_code(&subs[0], &value, inner, tests, binds);
                    }
                }
                Ty::Result(t, e) => {
                    let (test, getter, inner) = if case == "Ok" {
                        ("isOk", "value", t)
                    } else {
                        ("isErr", "error", e)
                    };
                    tests.push(format!("{code}.{test}()"));
                    if let Some(sub) = subs.first() {
                        self.pattern_code(sub, &format!("{code}.{getter}()"), inner, tests, binds);
                    }
                }
                Ty::QtEnum(n) => {
                    let constant = self.enum_constant(n, case);
                    tests.push(format!("{code} == {constant}"));
                }
                Ty::Enum(n) => {
                    let Some(info) = self.sym.enums.get(n) else { return };
                    let cpp = self.use_enum(n);
                    if info.is_plain() {
                        tests.push(format!("{code} == {cpp}::{}", cpp_name(case)));
                        return;
                    }
                    let alternative = format!("{cpp}::{}", case_name(n, case));
                    tests.push(format!("std::holds_alternative<{alternative}>({code}.cute_data)"));
                    let fields = info
                        .cases
                        .iter()
                        .find(|c| c.name == *case)
                        .map(|c| c.fields.clone())
                        .unwrap_or_default();
                    for (sub, (field, ty)) in subs.iter().zip(&fields) {
                        let value = format!("std::get<{alternative}>({code}.cute_data).{}", cpp_name(field));
                        self.pattern_code(sub, &value, ty, tests, binds);
                    }
                }
                _ => {}
            },
        }
    }

    fn enum_constant(&mut self, enum_name: &str, case: &str) -> String {
        let cpp = self.use_enum(enum_name);
        let scoped = self.sym.enums.get(enum_name).is_none_or(|e| e.scoped || !e.is_extern);
        match cpp.rsplit_once("::") {
            Some((scope, _)) if !scoped => format!("{scope}::{case}"),
            _ => format!("{cpp}::{}", member_name(case, enum_name.contains('.'))),
        }
    }

    // ----- assignment -----

    /// The place `e` names. Reports why when it cannot be changed.
    fn target(&mut self, e: &Expr) -> Option<Target> {
        match &e.kind {
            ExprKind::Ident(name, _) => {
                let field = self.ctx.self_ty.as_ref().and_then(|t| self.sym.field_of(t, name));
                if !self.is_local(name) && field.is_none() && self.sym.consts.contains_key(name) {
                    self.error(format!("cannot change `{name}`: it is a constant"), e.span);
                    return None;
                }
                if self.is_local(name) {
                    // Assigning is not reading: C++ warns about such variables.
                    let var = self.var_mut(name)?;
                    let (used, state) = (var.used, std::mem::take(&mut var.state));
                    let val = self.lookup(name, e.span);
                    let var = self.var_mut(name)?;
                    (var.used, var.state) = (used, state);
                    if val?.ty == Ty::Error {
                        return None;
                    }
                    let var = self.var_mut(name)?;
                    let (ty, mutable, cname) = (var.ty.clone(), var.mutable, var.cname.clone());
                    if var.matched {
                        let message = format!("cannot change `{name}` while this `match` looks into it");
                        self.error(message, e.span);
                    }
                    if !mutable {
                        // Goes on as if it were: what uses the place then says
                        // nothing more about the same mistake.
                        self.error(format!("cannot change `{name}`: it is not declared with `var`"), e.span);
                    }
                    return Some(Target::Place {
                        code: cname,
                        ty,
                        after: Vec::new(),
                    });
                }
                let owner = self.ctx.self_ty.clone();
                if let Some(field) = owner.as_ref().and_then(|t| self.sym.field_of(t, name)) {
                    self.mark_field(owner.as_deref().unwrap_or_default(), e.span, true);
                    let this = self.this();
                    return self.field_target(format!("{this}->"), field, e.span, true);
                }
                self.error(format!("undefined name `{name}`"), e.span);
                None
            }
            ExprKind::Member {
                obj,
                name,
                optional: false,
            } => {
                if let ExprKind::SelfExpr = obj.kind {
                    let owner = self.ctx.self_ty.clone();
                    if let Some(field) = owner.as_ref().and_then(|t| self.sym.field_of(t, &name.text)) {
                        self.mark_field(owner.as_deref().unwrap_or_default(), e.span, false);
                        let this = self.this();
                        return self.field_target(format!("{this}->"), field, name.span, true);
                    }
                }
                let ty = self.probe(obj);
                if let Ty::Struct(n) = &ty {
                    let field = self.sym.field_of(n, &name.text);
                    self.mark_field(n, e.span, false);
                    let Some(field) = field else {
                        self.error(format!("`{n}` has no field `{}`", name.text), name.span);
                        return None;
                    };
                    self.check_private(field.is_private, &field.owner, &name.text, name.span);
                    if !is_place(obj) {
                        self.error("this changes a temporary copy; keep it in a `var` first", e.span);
                        return None;
                    }
                    let (code, _, after) = self.place(obj)?;
                    return Some(Target::Place {
                        code: format!("{code}.{}", field.getter),
                        ty: field.ty.clone(),
                        after,
                    });
                }
                let effects = self.effects;
                let recv = self.expr(obj, None);
                if recv.ty == Ty::Error {
                    return None;
                }
                let mut recv = self.require_non_null(recv, obj);
                if self.hold_object {
                    self.hold(&mut recv, obj);
                } else if self.effects != effects {
                    self.spill(&mut recv);
                }
                let (class, map) = self.member_owner(&recv.ty);
                let Some(field) = class.and_then(|c| self.sym.field_of(&c, &name.text)) else {
                    self.error(format!("`{}` has no property `{}`", recv.ty, name.text), name.span);
                    return None;
                };
                let field = Rc::new(Field {
                    ty: map(&field.ty),
                    ..(*field).clone()
                });
                let is_self_child = match &obj.kind {
                    ExprKind::Ident(root, _) => !self.is_local(root),
                    ExprKind::Member { obj, .. } => matches!(obj.kind, ExprKind::SelfExpr),
                    _ => false,
                };
                if is_self_child {
                    let path = format!("{}.{}", expr_text(obj).trim_start_matches("self."), name.text);
                    self.check_unbound(&path, e.span);
                }
                self.mark_field(&field.owner, e.span, false);
                self.field_target(recv.dot(), field, name.span, false)
            }
            ExprKind::Index(obj, index) => {
                let ty = self.probe(obj);
                match ty {
                    t if t.owns_elements() => {
                        let (list, _, _) = self.place(obj)?;
                        let key = match &t {
                            Ty::Map(k, _) => (**k).clone(),
                            _ => Ty::Int,
                        };
                        let index = self.target_index(index, &key);
                        let class = t.owned_class().unwrap_or_default().to_string();
                        Some(Target::Element {
                            list,
                            index: index.code,
                            class,
                            is_map: matches!(t, Ty::Map(..)),
                        })
                    }
                    Ty::List(t) => {
                        let (code, _, after) = self.place(obj)?;
                        let i = self.target_index(index, &Ty::Int);
                        Some(Target::Place {
                            code: format!("cute::item({code}, {})", i.code),
                            ty: *t,
                            after,
                        })
                    }
                    Ty::Map(k, v) => {
                        let (code, _, after) = self.place(obj)?;
                        let key = self.target_index(index, &k);
                        Some(Target::Place {
                            code: format!("{code}[{}]", key.code),
                            ty: *v,
                            after,
                        })
                    }
                    Ty::Error => {
                        self.expr(obj, None);
                        None
                    }
                    t => {
                        self.error(format!("cannot assign to an element of `{t}`"), e.span);
                        None
                    }
                }
            }
            ExprKind::Force(inner) if is_place(inner) => {
                let ty = self.probe(e);
                if matches!(ty, Ty::Error | Ty::Owned(_)) || ty.is_pointer() {
                    self.error(format!("assign to `{}` instead, without `!`", expr_text(inner)), e.span);
                    return None;
                }
                let (code, ty, after) = self.place(e)?;
                Some(Target::Place { code, ty, after })
            }
            _ => {
                self.error("this expression cannot be assigned to", e.span);
                None
            }
        }
    }

    /// An index that is evaluated once and before the assigned value.
    fn target_index(&mut self, index: &Expr, ty: &Ty) -> Val {
        let effects = self.effects;
        let mut val = self.expr_as(index, ty);
        if self.effects != effects || self.hold_index && !self.is_fixed(&val) {
            self.spill(&mut val);
        }
        val
    }

    fn field_target(&mut self, recv: String, field: Rc<Field>, span: Span, own: bool) -> Option<Target> {
        self.refs.push((span, field.def));
        self.check_private(field.is_private, &field.owner, &field.name, span);
        if own {
            self.check_unbound(&field.name, span);
        }
        match field.kind {
            FieldKind::Prop => {
                if field.setter.is_none() {
                    self.error(format!("property `{}` is read-only", field.name), span);
                    return None;
                }
                Some(Target::Prop { recv, field })
            }
            FieldKind::Let if field.in_tree => {
                self.error(
                    format!("`{}` is created by the tree and cannot be reassigned", field.name),
                    span,
                );
                None
            }
            kind => {
                // Bindings start once `init` of the object is over.
                if field.ref_kind == RefKind::Child && kind == FieldKind::Var && !(own && self.ctx.in_init) {
                    self.child_moves.push((field.owner.clone(), field.name.clone(), span));
                }
                // As for a local: said once, and lowering goes on.
                if kind == FieldKind::Let && !(own && self.ctx.in_init) {
                    let message = format!("cannot change `{}`: it is not declared with `var`", field.name);
                    self.error(message, span);
                }
                Some(Target::Place {
                    code: format!("{recv}{}", field.getter),
                    ty: if field.ref_kind == RefKind::Owned {
                        Ty::Owned(Box::new(field.ty.clone()))
                    } else {
                        field.ty.clone()
                    },
                    after: Vec::new(),
                })
            }
        }
    }

    fn check_unbound(&mut self, path: &str, span: Span) {
        if let Some(at) = self.bound.get(path) {
            let line = self.sym.files[at.file].line(at.start);
            self.error(format!("`{path}` is bound at line {line}"), span);
        }
    }

    /// Storage behind `e` that can be changed in place. For a property that is
    /// a copy, written back by the returned statements.
    fn place(&mut self, e: &Expr) -> Option<(String, Ty, Vec<String>)> {
        if self.moved_away(e) {
            return None;
        }
        if let (ExprKind::Force(inner), true) = (&e.kind, is_place(e)) {
            let what = self.null_message(inner, e.span);
            // The value inside, not a copy of it.
            if let ExprKind::Index(map, key) = &inner.kind {
                if let Ty::Map(k, v) = self.probe(map) {
                    let (code, _, after) = self.place(map)?;
                    let key = self.target_index(key, &k);
                    return Some((format!("cute::entry({code}, {}, {what})", key.code), *v, after));
                }
            }
            let (code, ty, after) = self.place(inner)?;
            let Some(ty) = ty.non_null() else {
                self.error(no_force(inner, &ty), inner.span);
                return None;
            };
            return Some((format!("cute::unwrap({code}, {what})"), ty, after));
        }
        if !is_place(e) {
            let val = self.expr(e, None);
            let tmp = self.fresh();
            self.emit(format!("auto {tmp} = {};", val.code));
            return Some((tmp, val.ty, Vec::new()));
        }
        if let ExprKind::SelfExpr = e.kind {
            let ty = Ty::Struct(self.ctx.self_ty.clone()?);
            return Some((format!("(*{})", self.this()), ty, Vec::new()));
        }
        match self.target(e)? {
            Target::Place { code, ty, after } => Some((code, ty, after)),
            Target::Element { .. } => {
                self.error(
                    "an element of an owned list or map is an object, not a value to change",
                    e.span,
                );
                None
            }
            Target::Prop { recv, field } => Some(self.property_copy(recv, &field)),
        }
    }

    /// A copy of a property in a local, and the statements that set it back.
    fn property_copy(&mut self, recv: String, field: &Field) -> (String, Ty, Vec<String>) {
        let tmp = self.fresh();
        let mut get = format!("{recv}{}()", field.getter);
        let mut new = tmp.clone();
        if self.sym.types.get(&field.owner).is_some_and(|t| t.is_extern) {
            get = self.checked_from_qt(get, &field.ty);
            new = self.plain_for_qt(new, &field.ty);
        }
        self.emit(format!("auto {tmp} = {get};"));
        let set = format!("{recv}{}({new});", field.setter.clone().unwrap_or_default());
        (tmp, field.ty.clone(), vec![set])
    }

    /// What to write instead, when a `child` field of type `ty` is given an
    /// object that `self` may not own.
    fn not_a_child(&self, ty: &Ty, value: &Expr) -> String {
        let message = "a `child` field can only hold an object created with `parent: self`";
        if let Some(class) = self.unmarked_parent(value) {
            return format!(
                "{message}; `{class}.init` does not mark the parameter that takes `self` `@parent`, \
                 so nothing says that it is the parent"
            );
        }
        let derives = |class: &str, base: &str| self.sym.upcast_distance(class, base).is_some();
        match (ty.object(), self.ctx.self_ty.as_deref()) {
            (Some(layout), Some(owner)) if derives(layout, "QLayout") && derives(owner, "QWidget") => {
                format!("{message}; `{layout}(parent: self)` also installs the layout, without `setLayout`")
            }
            _ => message.to_string(),
        }
    }

    /// The class that `value` constructs with `self` among the arguments, where
    /// no `init` of it says which parameter is the parent.
    fn unmarked_parent<'e>(&self, value: &'e Expr) -> Option<&'e str> {
        let ExprKind::Call(callee, args) = &value.kind else {
            return None;
        };
        let ExprKind::Ident(class, _) = &callee.kind else {
            return None;
        };
        let info = self
            .sym
            .types
            .get(class)
            .filter(|t| !t.is_extern && !t.inits.is_empty())?;
        let unmarked = info.inits.iter().all(|i| i.params.iter().all(|p| !p.parent));
        let takes_self = args.iter().any(|a| matches!(a.value.kind, ExprKind::SelfExpr));
        (unmarked && takes_self).then_some(class.as_str())
    }

    /// `rest` when `value` is `target + rest` for a variable or field `target`
    /// that grows in place: written out, `s = s + x` is `s += x`.
    fn appended(&mut self, target: &Expr, value: &Expr) -> Option<Expr> {
        let plain = match &target.kind {
            ExprKind::Ident(..) => true,
            ExprKind::Member {
                obj, optional: false, ..
            } => matches!(obj.kind, ExprKind::Ident(..) | ExprKind::SelfExpr),
            _ => false,
        };
        // `s + a + b` is `(s + a) + b`.
        let (mut first, mut rest) = (value, Vec::new());
        while let ExprKind::Binary("+", left, right) = &first.kind {
            rest.push(right.as_ref());
            first = left;
        }
        if !plain || rest.is_empty() || expr_text(first) != expr_text(target) {
            return None;
        }
        let ty = self.probe(target);
        if !grows_in_place(&ty) || self.probe(value) != ty {
            return None;
        }
        // Only texts and lists all the way may be joined among themselves first.
        if rest.len() > 1 && rest.iter().any(|r| self.probe(r) != ty) {
            return None;
        }
        let mut sum = rest.pop()?.clone();
        while let Some(next) = rest.pop() {
            let span = sum.span.to(next.span);
            sum = Expr {
                kind: ExprKind::Binary("+", Box::new(sum), Box::new(next.clone())),
                span,
            };
        }
        Some(sum)
    }

    fn assign(&mut self, target: &Expr, op: &str, value: &Expr) -> bool {
        if op == "=" {
            if let Some(rest) = self.appended(target, value) {
                return self.assign(target, "+=", &rest);
            }
        }
        // Tells `m_x = X(parent: self)` apart from storing a stranger.
        let child_field = self
            .own_field(target)
            .filter(|f| f.ref_kind == RefKind::Child && !f.in_tree);
        self.hold_index = may_have_effects(value);
        let place = self.target(target);
        self.hold_index = false;
        let Some(place) = place else {
            self.expr(value, None);
            return false;
        };
        // Some other value's storage, which a caller may be working on.
        self.acts.writes |= self.local_root(target).is_none();
        let place = match place {
            Target::Element {
                list,
                index,
                class,
                is_map,
            } => {
                self.assign_element(target, op, value, (&list, &index, &class, is_map));
                return false;
            }
            place => place,
        };
        if let Some(done) = self.assign_children(target, op, value) {
            if !done {
                return false;
            }
        }
        let ty = match &place {
            Target::Place { ty, .. } => ty.clone(),
            Target::Prop { field, .. } => field.ty.clone(),
            Target::Element { .. } => Ty::Error,
        };
        if ty.is_owner() && op == "=" && expr_text(target) == expr_text(value) {
            self.error(
                format!("`{}` cannot be moved into itself", expr_text(target)),
                value.span,
            );
            return false;
        }
        let effects = self.effects;
        let (setup, mut val) = self.capture(|s| s.expr(value, Some(&ty)));
        let runs_code = !setup.is_empty() || self.effects != effects;
        if val.ty == Ty::Never {
            self.buf.extend(setup);
            return true;
        }
        // `+=` on a text or a list grows the buffer that is there, where `+`
        // would copy it first. A property is set to a new value either way.
        let grows = op == "+=" && matches!(place, Target::Place { .. }) && grows_in_place(&ty);
        // A property of the program's own appends to what it stores and tells
        // of the change, where reading it first would share the buffer and copy
        // it. Code in the value that could change the property rules it out.
        let adds = match &place {
            Target::Prop { field, .. } => {
                op == "+="
                    && !runs_code
                    && grows_in_place(&ty)
                    && self
                        .sym
                        .types
                        .get(&field.owner)
                        .is_some_and(|t| !t.is_extern && t.kind == TypeKind::Object)
            }
            _ => false,
        };
        // For `grows`: what is added, and what the target was before computing
        // that ran code which may have changed it.
        let (mut added, mut before) = (String::new(), None);
        if op == "=" || adds {
            self.buf.extend(setup);
        } else {
            let current = match &place {
                Target::Place { code, .. } => Val::place(code.clone(), ty.clone()),
                Target::Prop { recv, field } => {
                    let mut code = format!("{recv}{}()", field.getter);
                    if self.sym.types.get(&field.owner).is_some_and(|t| t.is_extern) {
                        code = self.checked_from_qt(code, &ty);
                    }
                    Val::new(code, ty.clone())
                }
                Target::Element { .. } => Val::error(),
            };
            let mut current = self.read(current);
            if runs_code {
                self.spill(&mut current);
            }
            self.buf.extend(setup);
            if grows {
                if runs_code {
                    self.spill(&mut val);
                    before = Some(current.code.clone());
                }
                added = val.code.clone();
            }
            let span = target.span.to(value.span);
            val = self.arithmetic(&op[..1], current, val, span);
        }
        if matches!(ty, Ty::LocalFn(_)) {
            self.error("a closure variable cannot be assigned again", target.span);
        }
        if !matches!(target.kind, ExprKind::Ident(..)) {
            let keeper = self.keeper_of(target);
            let mut strong = val.strong.clone();
            self.kept_by(value, &mut strong);
            self.check_cycle(keeper.as_deref(), &strong, &expr_text(target), value.span);
        }
        self.note_hold(target, value, &val.strong);
        if let Some(field) = self.own_field(target).filter(|_| op == "=") {
            self.field_is_set(&field.name);
        }
        let is_child = op == "=" && !val.child_of_self && !matches!(val.ty, Ty::Null | Ty::Error);
        if let Some(field) = child_field.filter(|_| is_child) {
            let message = self.not_a_child(&field.ty, value);
            self.error(message, value.span);
        }
        let mut val = self.coerce(val, &ty, value.span);
        // What is replaced may run a `deinit`, and a property tells handlers.
        let plain = !runs_on_drop(&ty);
        if matches!(place, Target::Prop { .. }) || !plain {
            self.acts.direct = true;
        }
        // The receiver of a setter is read before its argument is.
        if runs_code && self.ctx.running && !grows {
            self.spill(&mut val);
        }
        let is_part = |v: &Var, code: &str| v.part_of.as_deref() == Some(code);
        if let Some(key) = self.storage_key(target) {
            let has_parts = self.scopes.iter().flat_map(|s| &s.vars).any(|v| is_part(v, &key));
            if ty.is_owner() || self.sym.owns(&ty) || has_parts {
                let base = match &target.kind {
                    ExprKind::Ident(..) => Some(String::new()),
                    ExprKind::Member { obj, .. } => Some(base_text(obj)),
                    // Another element may be the one that is referred to.
                    _ => None,
                };
                self.invalidate(&key, &expr_text(target), base.as_deref());
            }
        }
        if let ExprKind::Ident(name, _) = &target.kind {
            if let Some(var) = self.var_mut(name) {
                var.state = State::default();
            }
        }
        let checks_itself = ty.signature().is_some() && !ty.is_local_fn();
        let borrows = self.depends(&ty);
        if borrows && !ty.is_owner() && !checks_itself {
            if let (true, ExprKind::Ident(name, _)) = (ty.holds_generic(), &target.kind) {
                self.share_group(name, value);
            }
            self.stored_in(target, &val.borrow, value.span);
        }
        if self.sym.owns(&ty) {
            if let ExprKind::Ident(name, _) = &target.kind {
                if self.is_local(name) {
                    let source = self.source_of(value, &ty);
                    self.set_source(name, source);
                    self.set_lent(name, value);
                }
            }
            self.kept_in(value, target);
        }
        // What is assigned may be read out of what the assignment replaces.
        let scalar = matches!(ty, Ty::Int | Ty::IntN(_) | Ty::Float | Ty::Float32 | Ty::Bool);
        if op == "=" && !scalar && reads_reference(&val.code) {
            val.code = format!("cute::value_of({})", val.code);
        }
        match place {
            Target::Place { code, after, .. } if grows && val.ty != Ty::Error => {
                if let Some(before) = before {
                    self.emit(format!("cute::append_to({code}, std::move({before}), {added});"));
                } else if reads_reference(&added) {
                    self.emit(format!("{code} += cute::value_of({added});"));
                } else {
                    self.emit(format!("{code} += {};", plain_literal(&added)));
                }
                self.buf.extend(after);
            }
            Target::Place { code, after, .. } => {
                let painted = self.sym.is_picture(&ty).then(|| self.fresh());
                if let Some(painted) = &painted {
                    self.emit(format!("const bool {painted} = cute::painting({code});"));
                }
                // Clang warns about `x = x`.
                if val.code == code {
                    val.code = format!("cute::id({code})");
                }
                // A `deinit` of what is replaced may free the storage.
                if op == "=" && self.drop_runs_code(&ty, &mut HashSet::new()) && self.local_root(target).is_none() {
                    self.emit(format!("cute::put({code}) = {};", plain_literal(&val.code)));
                } else {
                    self.emit(format!("{code} = {};", plain_literal(&val.code)));
                }
                if let Some(painted) = painted {
                    self.emit(format!("cute::repainted({code}, {painted});"));
                }
                self.buf.extend(after);
            }
            Target::Prop { recv, field } if adds && val.ty != Ty::Error => {
                self.acts.direct = true;
                let added = match reads_reference(&val.code) {
                    true => format!("cute::value_of({})", val.code),
                    false => plain_literal(&val.code).to_string(),
                };
                self.emit(format!("{recv}cute_add_{}({added});", field.name));
            }
            Target::Prop { recv, field } => {
                let setter = field.setter.clone().unwrap_or_default();
                let code = self.field_to_qt(plain_literal(&val.code).to_string(), &field);
                self.emit(format!("{recv}{setter}({code});"));
            }
            Target::Element { .. } => {}
        }
        false
    }

    /// `x` when `target` is a field of the local `x`, or in a list or map in
    /// one. A longer path may go through a weak reference, so it says nothing.
    fn keeper_of(&mut self, target: &Expr) -> Option<String> {
        match &target.kind {
            ExprKind::Member { obj, .. } => self.local_of(obj),
            ExprKind::Index(obj, _) | ExprKind::Force(obj) | ExprKind::Cast(obj, _) => self.keeper_of(obj),
            _ => None,
        }
    }

    /// The local that `e` is, or holds through fields and elements that keep
    /// what is in them alive: what `b.gen` keeps, `b` keeps.
    fn held_by(&mut self, e: &Expr) -> Option<String> {
        match &e.kind {
            ExprKind::Force(obj) | ExprKind::Cast(obj, _) | ExprKind::Index(obj, _) => self.held_by(obj),
            ExprKind::Member {
                obj,
                name,
                optional: false,
            } => {
                let ty = self.probe(obj);
                let (class, _) = self.member_owner(&ty.non_null().unwrap_or(ty));
                let field = self.sym.field_of(&class?, &name.text)?;
                if matches!(field.ty, Ty::Weak(_) | Ty::WeakClass(_)) {
                    return None;
                }
                self.held_by(obj)
            }
            _ => self.local_of(e),
        }
    }

    fn local_of(&mut self, e: &Expr) -> Option<String> {
        match &e.kind {
            ExprKind::Ident(name, _) => self.var_mut(name).map(|v| v.cname.clone()),
            ExprKind::Force(obj) | ExprKind::Cast(obj, _) => self.local_of(obj),
            _ => None,
        }
    }

    /// `let b = a` and `let me = self` give an instance another name.
    fn note_alias(&mut self, name: Span, init: &Expr) {
        let other = match &init.kind {
            ExprKind::SelfExpr => Some(Who::Me),
            // A `var` may name another instance by the time it matters.
            ExprKind::Ident(other, _) => {
                let var = self.var_mut(other).filter(|v| !v.mutable);
                var.map(|v| v.def).map(|def| self.instance_of(Who::Local(def)))
            }
            _ => None,
        };
        if let Some(other) = other {
            self.aliases.insert(Who::Local(name), other);
        }
    }

    fn instance_of(&self, who: Who) -> Who {
        self.aliases.get(&who).copied().unwrap_or(who)
    }

    /// Records what a closure that goes into a function field keeps alive.
    /// `strong` has the C++ names of the instances it was just seen to keep.
    fn note_hold(&mut self, target: &Expr, value: &Expr, strong: &[String]) {
        let own_class = self.ctx.self_ty.as_ref();
        let own_class = own_class.filter(|t| self.sym.types.get(*t).is_some_and(|t| t.kind == TypeKind::Class));
        let (keeper, class, name) = match &target.kind {
            ExprKind::Member { obj, name, .. } => match &obj.kind {
                ExprKind::SelfExpr => (Some(Who::Me), own_class.cloned(), name),
                ExprKind::Ident(local, _) => {
                    let var = self.var_mut(local).map(|v| (v.def, v.ty.clone()));
                    let Some((def, Ty::Class(class, _))) = var else { return };
                    (Some(self.instance_of(Who::Local(def))), Some(class), name)
                }
                _ => return,
            },
            ExprKind::Ident(..) if self.own_field(target).is_some() => {
                let ExprKind::Ident(text, _) = &target.kind else { return };
                let name = Name {
                    text: text.clone(),
                    span: target.span,
                };
                return self.note_own_hold(&name, value, strong, target);
            }
            _ => return,
        };
        let (Some(keeper), Some(class)) = (keeper, class) else {
            return;
        };
        self.add_holds(keeper, class, &name.text, target, value, strong);
    }

    fn note_own_hold(&mut self, name: &Name, value: &Expr, strong: &[String], target: &Expr) {
        let class = self.ctx.self_ty.clone();
        let class = class.filter(|t| self.sym.types.get(t).is_some_and(|t| t.kind == TypeKind::Class));
        if let Some(class) = class {
            self.add_holds(Who::Me, class, &name.text, target, value, strong);
        }
    }

    fn add_holds(&mut self, keeper: Who, class: String, field: &str, target: &Expr, value: &Expr, strong: &[String]) {
        let is_fn = self.sym.field_of(&class, field).is_some_and(|f| {
            let ty = f.ty.non_null().unwrap_or_else(|| f.ty.clone());
            matches!(ty, Ty::Fn(_))
        });
        if !is_fn {
            return;
        }
        self.fn_assigns.push((class.clone(), field.to_string(), target.span));
        let mut names = strong.to_vec();
        self.kept_by(value, &mut names);
        // `a.f = || a` is refused where it stands.
        let written = match &target.kind {
            ExprKind::Member { obj, .. } => self.local_of(obj),
            _ => None,
        };
        for name in names {
            if written.as_ref() == Some(&name) {
                continue;
            }
            let vars = self.scopes.iter().flat_map(|s| &s.vars);
            let Some(def) = vars.into_iter().find(|v| v.cname == name).map(|v| v.def) else {
                continue;
            };
            let kept = self.instance_of(Who::Local(def));
            let link = Link {
                class: class.clone(),
                field: field.to_string(),
                at: target.span,
                place: expr_text(target),
            };
            self.holds.push(Hold { keeper, kept, link });
        }
    }

    /// Each set of assignments of the body that closes a cycle, once: found at
    /// the assignment that comes last.
    fn find_cycles(&mut self) {
        let holds = std::mem::take(&mut self.holds);
        let branches = std::mem::take(&mut self.branches);
        let excluded = |a: &Link, b: &Link| branches.iter().any(|g| g.part(a.at, b.at) || g.part(b.at, a.at));
        for (i, last) in holds.iter().enumerate() {
            // The shortest way back from what is kept to the keeper.
            let mut ways: Vec<(Who, Vec<Link>)> = vec![(last.kept, vec![last.link.clone()])];
            let mut seen: Vec<Who> = vec![last.kept];
            let mut next = 0;
            while next < ways.len() {
                let (at, links) = ways[next].clone();
                if at == last.keeper {
                    self.cycles.push(Cycle(links));
                    break;
                }
                for hold in holds[..i].iter().filter(|h| h.keeper == at) {
                    // Both never run, as in the two branches of an `if`.
                    if links.iter().any(|l| excluded(l, &hold.link)) {
                        continue;
                    }
                    if !seen.contains(&hold.kept) {
                        seen.push(hold.kept);
                        let mut way = links.clone();
                        way.push(hold.link.clone());
                        ways.push((hold.kept, way));
                    }
                }
                next += 1;
            }
        }
    }

    /// The instances that the closures written in `e` keep alive, when the
    /// value of `e` holds them.
    fn kept_by(&self, e: &Expr, out: &mut Vec<String>) {
        if let Some((_, strong)) = self.kept.iter().find(|(at, _)| *at == e.span) {
            out.extend(strong.iter().cloned());
        }
        match &e.kind {
            ExprKind::Closure(_, body) => {
                if let Some((_, strong)) = self.kept.iter().find(|(at, _)| *at == body.span) {
                    out.extend(strong.iter().cloned());
                }
            }
            ExprKind::Array(items) => items.iter().for_each(|i| self.kept_by(i, out)),
            ExprKind::Map(entries) => entries.iter().for_each(|(_, v)| self.kept_by(v, out)),
            ExprKind::If { .. } | ExprKind::Match(..) | ExprKind::Block(_) => {
                for (at, strong) in &self.kept {
                    if e.span.start <= at.start && at.end <= e.span.end && e.span.file == at.file {
                        out.extend(strong.iter().cloned());
                    }
                }
            }
            // A struct or enum case holds what it is made of.
            ExprKind::Call(callee, args) => {
                let name = match &callee.kind {
                    ExprKind::Ident(name, _) => Some(name.as_str()),
                    ExprKind::Member { obj, .. } => match &obj.kind {
                        ExprKind::Ident(name, _) => Some(name.as_str()),
                        _ => None,
                    },
                    _ => None,
                };
                let builds = name.is_some_and(|n| {
                    self.sym.enums.contains_key(n) || self.sym.types.get(n).is_some_and(|t| t.kind == TypeKind::Struct)
                });
                if builds {
                    args.iter().for_each(|a| self.kept_by(&a.value, out));
                }
            }
            _ => {}
        }
    }

    /// An object that holds a closure which keeps it alive is never deleted.
    fn check_cycle(&mut self, keeper: Option<&str>, strong: &[String], place: &str, at: Span) {
        let Some(keeper) = keeper.filter(|k| strong.iter().any(|s| s == k)) else {
            return;
        };
        let name = self.scopes.iter().flat_map(|s| &s.vars).find(|v| v.cname == keeper);
        let name = name.map_or_else(|| keeper.to_string(), |v| v.name.clone());
        self.error(
            format!("`{place}` would keep `{name}` alive forever; capture a `weak` reference"),
            at,
        );
    }

    fn own_field(&self, e: &Expr) -> Option<Rc<Field>> {
        let name = match &e.kind {
            ExprKind::Ident(name, _) if !self.is_local(name) => name,
            ExprKind::Member { obj, name, .. } if matches!(obj.kind, ExprKind::SelfExpr) => &name.text,
            _ => return None,
        };
        self.sym.field_of(self.ctx.self_ty.as_ref()?, name)
    }

    fn check_private(&mut self, is_private: bool, owner: &str, name: &str, span: Span) {
        if is_private && self.ctx.self_ty.as_deref() != Some(owner) {
            self.error(format!("`{name}` is private to `{owner}`"), span);
        }
    }

    // ----- expressions -----

    pub fn expr_as(&mut self, e: &Expr, ty: &Ty) -> Val {
        let outer = self.borrow.clone();
        let val = self.expr(e, Some(ty));
        let val = self.coerce(val, ty, e.span);
        if self.is_unique(ty) {
            // The object moves; the result does not depend on where it was.
            self.borrow = outer;
        }
        val
    }

    /// Lowers operands in order. C++ may evaluate operands and arguments in any
    /// order, so an operand is stored before a later one that has effects or
    /// needs statements, and one with effects before a later one that may see
    /// them.
    fn sequence<T>(&mut self, items: &[T], at: Span, mut lower: impl FnMut(&mut Self, usize, &T) -> Val) -> Vec<Val> {
        let mut out: Vec<Val> = Vec::new();
        // Operands from here on are not stored yet; one of them has effects.
        let mut pending = false;
        let hold = std::mem::take(&mut self.hold_args);
        let mut raw = Vec::new();
        // When each operand that an `await` would leave unchecked was lowered.
        let mut unwaitable = Vec::new();
        for (i, item) in items.iter().enumerate() {
            let effects = self.effects;
            let (setup, val) = self.capture(|s| lower(s, i, item));
            let acts = self.effects != effects;
            if !setup.is_empty() || acts || pending && !self.is_fixed(&val) {
                for prev in out.iter_mut().filter(|v| !self.is_fixed(v)).collect::<Vec<_>>() {
                    self.spill(prev);
                }
                pending = false;
                self.buf.extend(setup);
            }
            pending |= acts && !self.is_fixed(&val);
            if self.unwaitable(&val.ty) {
                unwaitable.push(self.awaits);
            }
            if self.borrows_raw(&val.ty) {
                raw.push((val.borrow.clone(), self.replaced.len()));
            }
            out.push(val);
        }
        // An object is checked, and an owner read, once all operands had their
        // effect.
        let refers = |ty: &Ty| self.is_guarded(ty) || ty.is_owner();
        // In a method, the receiver may be `self`, which is checked after the
        // arguments had their effect.
        if pending && (hold || self.ctx.running || out.iter().any(|v| refers(&v.ty))) {
            for val in &mut out {
                self.spill(val);
            }
        }
        for (borrow, since) in raw {
            self.still_valid(&borrow, since, at);
        }
        if unwaitable.iter().any(|since| *since != self.awaits) {
            self.held_over_await(at);
        }
        out
    }

    /// Refers to an object that nothing checks at run time.
    fn borrows_raw(&self, ty: &Ty) -> bool {
        ty.borrows() && !ty.is_owner() && self.unchecked(ty)
    }

    /// Reports an operand whose owner a later operand may have replaced.
    /// Refers to an object that may be unchecked across an `await`: one that
    /// is not a QObject, which the run-time checks miss if Qt created it.
    fn unwaitable(&self, ty: &Ty) -> bool {
        match ty {
            Ty::Object(n) => !self.sym.is_qobject(n) && !self.sym.is_plain(n),
            Ty::List(t) | Ty::Set(t) | Ty::Optional(t) => self.unwaitable(t),
            Ty::Map(k, v) | Ty::Result(k, v) => self.unwaitable(k) || self.unwaitable(v),
            Ty::Class(_, args) => args.iter().any(|t| self.unwaitable(t)),
            _ => false,
        }
    }

    /// Qt may delete objects while the function waits.
    fn after_await(&mut self) {
        self.awaits += 1;
        for depth in 0..self.scopes.len() {
            for index in 0..self.scopes[depth].vars.len() {
                if self.unwaitable(&self.scopes[depth].vars[index].ty) {
                    self.scopes[depth].vars[index].state.awaited = true;
                }
            }
        }
    }

    fn held_over_await(&mut self, at: Span) {
        self.error(
            "an object that is not a QObject is still used after `await` here, where it may be deleted; \
             store what `await` returns in a `let` first",
            at,
        );
    }

    fn still_valid(&mut self, borrow: &Borrow, since: usize, at: Span) {
        let gone = self.replaced[since..].iter().find_map(|code| {
            let owner = borrow.owners.iter().find(|o| !o.code.is_empty() && o.code == *code)?;
            Some(owner.text.clone())
        });
        if let Some(owner) = gone {
            self.error(
                format!("a later argument may replace {owner}, which is still used here"),
                at,
            );
        }
    }

    /// Nothing that runs later can change what this expression yields.
    fn null_message(&self, e: &Expr, at: Span) -> String {
        let file = &self.sym.files[at.file];
        let (line, _) = file.position(at.start);
        let name = std::path::Path::new(&file.path)
            .file_name()
            .map_or(String::new(), |n| n.to_string_lossy().into_owned());
        quote(&format!("{name}:{line}: `{}` is null", expr_text(e)))
    }

    fn is_fixed(&self, val: &Val) -> bool {
        let immutable = |v: &Var| v.cname == val.code && !v.mutable;
        val.atom && val.code.starts_with("QStringLiteral(\"") && val.code.ends_with("\")")
            || val.code.starts_with('[')
            || is_number(&val.code)
            || is_word(&val.code) && val.code.starts_with("cute_t")
            || matches!(
                val.code.as_str(),
                "true" | "false" | "nullptr" | "this" | SELF | "cute_self.get()" | "{}"
            )
            || self.scopes.iter().flat_map(|s| &s.vars).any(immutable)
    }

    /// `spill` for the object that a changed value is written back into. An
    /// owner is read as the object it owns, not by the name of its field or
    /// variable, which may get another one meanwhile.
    fn hold(&mut self, val: &mut Val, e: &Expr) {
        if let Ty::Owned(object) = val.ty.clone() {
            *val = self.coerce(val.clone(), &object, e.span);
        }
        self.spill(val);
    }

    fn spill(&mut self, val: &mut Val) {
        if self.is_fixed(val) || matches!(val.ty, Ty::Unit | Ty::Never | Ty::Error | Ty::Null) {
            return;
        }
        let tmp = self.fresh();
        // A copy, so that later code cannot change it. An owner cannot be
        // copied, and a picture passed for painting must stay the same one.
        let paintable = |n: &String| self.sym.ancestors(n).iter().any(|t| t.kind == TypeKind::Object);
        let move_only = self.sym.is_move_only(&val.ty);
        let by_name = val.lvalue
            && match &val.ty {
                _ if move_only => true,
                Ty::Struct(n) => paintable(n),
                t if t.is_owner() => true,
                _ => false,
            };
        // An object may be deleted before it is used.
        let weak = self.is_weak(&val.ty);
        let kind = match &val.ty {
            ty if self.is_guarded(ty) => format!("{} ", self.cpp_local(ty)),
            _ if by_name => "auto &&".into(),
            _ => "auto ".into(),
        };
        self.emit(format!("{kind}{tmp} = {};", val.code));
        if !val.lvalue {
            self.keep(&tmp, &val.ty);
        }
        val.code = if (val.ty.is_owner() || move_only || matches!(val.ty, Ty::Task(_))) && !val.lvalue {
            format!("std::move({tmp})")
        } else if weak {
            format!("{tmp}.data()")
        } else {
            tmp
        };
        val.lvalue = by_name;
        val.atom = true;
    }

    pub fn expr(&mut self, e: &Expr, expected: Option<&Ty>) -> Val {
        let mut outer = std::mem::take(&mut self.borrow);
        let mut val = self.expr_value(e, expected);
        self.job_type(&val.ty);
        if let Some(held) = self.sym.held_move_only(&val.ty).cloned() {
            let message = if matches!(val.ty, Ty::Fn(_) | Ty::LocalFn(_)) {
                format!("a function value cannot take a `{held}`, which cannot be copied")
            } else {
                format!("a list, set or map cannot hold a `{held}`, which cannot be copied")
            };
            val = self.fail(message, e.span);
        }
        let depends = std::mem::take(&mut self.borrow);
        if matches!(
            val.ty,
            Ty::Object(_) | Ty::Struct(_) | Ty::Owned(_) | Ty::Optional(_) | Ty::List(_) | Ty::Map(..)
        ) {
            // Includes its header: a member call needs the complete class.
            self.cpp(&val.ty);
        }
        if val.ty.has_param() {
            self.require_keys(&val.ty.clone(), e.span);
        }
        // A new object goes into an interface value here and now: the value
        // takes it over, so nothing refers to a temporary.
        let taken = expected.filter(|t| {
            is_interface(t) && matches!(val.ty, Ty::Owned(_)) && !val.lvalue && self.cost(&val.ty, t, true).is_some()
        });
        if let Some(t) = taken {
            val.borrow = Borrow::default();
            val = self.coerce(val, t, e.span);
        } else if val.ty.is_owner() && !val.lvalue {
            val.borrow = Borrow::temporary();
        } else if self.depends(&val.ty) {
            val.borrow = depends;
        }
        // What a call returns holds its own; only a closure written here or a
        // variable that holds one says what it refers to.
        if matches!(e.kind, ExprKind::Call(..)) && matches!(val.ty, Ty::Fn(_)) {
            val.borrow = Borrow::default();
        }
        outer.add(&val.borrow);
        self.borrow = outer;
        val
    }

    fn expr_value(&mut self, e: &Expr, expected: Option<&Ty>) -> Val {
        match &e.kind {
            ExprKind::Int(v) => match expected {
                Some(Ty::Float | Ty::Float32) => Val::new(format!("{v}.0"), Ty::Float),
                _ if *v == i64::MIN => self.fail("this number is too large for an `Int`", e.span),
                _ => Val::new(int_literal(*v), Ty::Int),
            },
            ExprKind::Float(v) => Val::new(format!("{v:?}"), Ty::Float),
            ExprKind::Bool(b) => Val::new(b.to_string(), Ty::Bool),
            ExprKind::Null => Val::new("nullptr", Ty::Null),
            ExprKind::Str(parts) => self.string(parts, e.span),
            ExprKind::Ident(name, _) => match self.typed_function(e, expected) {
                Some(val) => val,
                None => self.ident(name, e.span),
            },
            ExprKind::SelfExpr => self.self_value(e.span),
            ExprKind::Super => self.fail("`super` can only be used to call a method", e.span),
            ExprKind::Member { obj, name, optional } => match self.typed_function(e, expected) {
                Some(val) => val,
                None => self.member(obj, name, *optional, e.span),
            },
            ExprKind::Index(obj, index) => self.index(obj, index),
            ExprKind::Call(callee, args) => self.call(callee, args, expected, e.span),
            ExprKind::Neg(inner) if matches!(inner.kind, ExprKind::Int(i64::MIN)) => {
                Val::new(int_literal(i64::MIN), Ty::Int)
            }
            ExprKind::Neg(inner) => {
                let val = self.expr(inner, expected);
                let val = self.widen(val);
                match val.ty {
                    Ty::Int | Ty::Float | Ty::Error => Val::compound(format!("-{}", val.op()), val.ty),
                    t => self.fail(format!("cannot negate a `{t}`"), e.span),
                }
            }
            ExprKind::Not(inner) => {
                let val = self.expr_as(inner, &Ty::Bool);
                Val::compound(format!("!{}", val.op()), Ty::Bool)
            }
            ExprKind::Binary(op, l, r) => self.binary(op, l, r, e.span),
            ExprKind::Range { lo, hi, inclusive } => {
                let ends = self.sequence(&[lo, hi], lo.span, |s, _, e| s.expr_as(e, &Ty::Int));
                Val::new(
                    format!("cute::range({}, {}, {inclusive})", ends[0].code, ends[1].code),
                    Ty::Range,
                )
            }
            ExprKind::Coalesce(l, r) => self.coalesce(l, r, expected),
            ExprKind::If { .. } | ExprKind::Match(..) | ExprKind::Block(_) => {
                self.slot(expected.cloned(), |s, sink| s.into(e, sink))
            }
            ExprKind::Closure(params, body) => self.closure_value(params, body, expected),
            ExprKind::Array(items) => self.array(items, expected, e.span),
            ExprKind::Map(entries) => self.map(entries, expected),
            ExprKind::Try(inner) => self.try_expr(inner, e.span),
            ExprKind::Cast(obj, class) => self.checked_cast(obj, class, e.span),
            ExprKind::Force(inner) => {
                let val = self.expr(inner, None);
                let Some(ty) = val.ty.non_null() else {
                    if val.ty == Ty::Error {
                        return val;
                    }
                    let message = no_force(inner, &val.ty);
                    return self.fail(message, inner.span);
                };
                let what = self.null_message(inner, e.span);
                let root = if val.root.is_empty() { &val.code } else { &val.root };
                Val {
                    lvalue: val.lvalue,
                    root: root.clone(),
                    field: val.field.clone(),
                    base: val.base.clone(),
                    ..Val::new(format!("cute::unwrap({}, {what})", val.code), ty)
                }
            }
            ExprKind::Await(inner) => self.await_expr(inner, expected, e.span),
            ExprKind::Background(call) => self.handle(call),
            ExprKind::Else(inner, fallback) => self.else_expr(inner, fallback),
        }
    }

    /// A function or method name where a function is expected.
    fn typed_function(&mut self, e: &Expr, expected: Option<&Ty>) -> Option<Val> {
        let expected = expected.and_then(Expected::of)?;
        self.function_value(e, Want::Typed(expected))
    }

    fn string(&mut self, parts: &[StringPart], span: Span) -> Val {
        match parts {
            [] => return Val::new(EMPTY_TEXT, Ty::String),
            [StringPart::Lit(s)] => return Val::new(qstring(s), Ty::String),
            _ => {}
        }
        let vals = self.sequence(parts, span, |s, _, part| match part {
            StringPart::Lit(text) => Val::new(qstring(text), Ty::String),
            StringPart::Expr(e) => {
                let val = s.expr(e, None);
                match &val.ty {
                    Ty::String | Ty::Error => val,
                    Ty::Int | Ty::IntN(_) | Ty::Float | Ty::Float32 | Ty::Bool | Ty::Param(_) => {
                        let text = expr_text(e);
                        let what = format!("putting `{text}` into a string");
                        let why = format!("puts `{text}` into a string");
                        s.require(Kind::Printable, &val.ty, e.span, &what, &why);
                        Val::new(format!("cute::str({})", val.code), Ty::String)
                    }
                    Ty::Optional(_) => s.fail(format!("`{}` may be null", expr_text(e)), e.span),
                    t => {
                        let message = format!("cannot put a `{t}` into a string");
                        s.fail(message, e.span)
                    }
                }
            }
        });
        // Texts that may all be Qt's null string would make one.
        let written = parts.iter().any(|p| matches!(p, StringPart::Lit(t) if !t.is_empty()));
        let val = match vals.as_slice() {
            [only] => Val {
                lvalue: false,
                ..only.clone()
            },
            _ => {
                let codes: Vec<String> = vals.iter().map(Val::op).collect();
                Val::compound(codes.join(" + "), Ty::String)
            }
        };
        if written || val.ty == Ty::Error {
            return val;
        }
        Val::new(format!("cute::written({})", val.code), Ty::String)
    }

    fn self_value(&mut self, span: Span) -> Val {
        let Some(name) = self.ctx.self_ty.clone() else {
            return self.fail("`self` is only available inside a type", span);
        };
        let kind = self.sym.types.get(&name).map(|t| t.kind);
        let params = self.ctx.type_params.clone();
        let this = self.this();
        if kind == Some(TypeKind::Interface) {
            if std::mem::take(&mut self.member_of_self) {
                return Val::new(this, Ty::Interface(name));
            }
            let message = format!("a default method can only use the members of `{name}`, not `self` as a value");
            return self.fail(message, span);
        }
        if std::mem::take(&mut self.member_of_self) && kind == Some(TypeKind::Class) {
            let args = params.into_iter().map(Ty::Param).collect();
            return Val::new(this, Ty::Class(name, args));
        }
        match kind {
            Some(TypeKind::Struct) => Val::place(format!("(*{this})"), Ty::Struct(name)),
            Some(TypeKind::Class) => {
                if self.ctx.in_init {
                    return self.fail("`self` cannot be passed on before `init` has finished", span);
                }
                if self.ctx.in_deinit {
                    return self.fail("`self` cannot be passed on in `deinit`: it is being deleted", span);
                }
                let args = params.into_iter().map(Ty::Param).collect();
                Val::new(format!("cute::self({this})"), Ty::Class(name, args))
            }
            _ => Val::new(this, Ty::Object(name)),
        }
    }

    fn ident(&mut self, name: &str, span: Span) -> Val {
        if let Some(val) = self.lookup(name, span) {
            return val;
        }
        if let Some(owner) = self.ctx.self_ty.clone() {
            if let Some(field) = self.sym.field_of(&owner, name) {
                self.mark_field(&owner, span, true);
                let this = self.this();
                return self.read_field(
                    format!("{this}->"),
                    String::new(),
                    &field,
                    &field.ty,
                    span,
                    Some("this"),
                );
            }
            if !self.sym.methods_of(&owner, name).is_empty() {
                return self.fail(format!("`{name}` is a method; call it with `{name}()`"), span);
            }
            if !self.sym.signals_of(&owner, name).is_empty() {
                return self.fail(format!("`{name}` is a signal; emit it with `{name}()`"), span);
            }
        }
        if let Some(constant) = self.sym.consts.get(name).cloned() {
            return self.read_constant(&constant, span);
        }
        if self.sym.functions.contains_key(name) {
            return self.fail(format!("`{name}` is a function; call it with `{name}()`"), span);
        }
        if self.sym.is_scope(name) {
            return self.fail(format!("`{name}` is a type, not a value"), span);
        }
        self.fail(format!("undefined name `{name}`"), span)
    }

    fn read_constant(&mut self, constant: &ConstInfo, span: Span) -> Val {
        if self.job.is_some() {
            let mark = self.constant_mark(constant);
            if let Some(job) = &mut self.job {
                job.mark_ident(span, mark.clone());
                job.mark_member(span, mark);
            }
        }
        self.refs.push((span, constant.def));
        // One of a module that is used is declared by its header.
        if self.sym.is_own(constant.def) {
            self.declare_constant(constant);
        } else {
            self.note_use(&constant.name);
        }
        let code = format!("{}()", self.sym.constant_ref(&constant.name));
        Val::new(code, constant.ty.clone())
    }

    /// What reading a constant is, to a job: its first reader makes it, on its
    /// own thread.
    fn constant_mark(&self, constant: &ConstInfo) -> Mark {
        let name = resolve::local(&constant.name);
        let refused = |why: &str| Mark::Refused(format!("reads the constant `{name}`, {why}"));
        if !self.sym.is_own(constant.def) {
            return refused("of a used module, which is not analysed in a job");
        }
        match crate::background::blocked(self.sym, &constant.ty, crate::background::Where::Crossing) {
            Some(_) => refused(&format!("a `{}`, which threads cannot share", constant.ty)),
            None => Mark::Calls(crate::background::BodyKey::constant(&constant.name)),
        }
    }

    pub fn declare_constant(&mut self, constant: &ConstInfo) {
        let ty = self.cpp(&constant.ty);
        let name = cpp_name(resolve::local(&constant.name));
        let module = self.sym.ctx.module.as_deref();
        let api = module.map(|m| format!("CUTE_API_{m} ")).unwrap_or_default();
        let decl = format!("namespace {CONSTANTS} {{ {api}const {ty} &{name}(); }}");
        self.constants.insert(self.sym.constant_ref(&constant.name), decl);
    }

    /// `sender` is the C++ expression of the object when a binding may watch
    /// it, `None` when the path to it can change.
    fn read_field(
        &mut self,
        recv: String,
        base: String,
        field: &Rc<Field>,
        ty: &Ty,
        span: Span,
        sender: Option<&str>,
    ) -> Val {
        self.refs.push((span, field.def));
        self.check_private(field.is_private, &field.owner, &field.name, span);
        if is_self(&recv)
            && self
                .var_mut(&format!("self.{}", field.name))
                .is_some_and(|v| v.state.unset)
        {
            self.error(format!("`{}` is read before `init` sets it", field.name), span);
        }
        if self.deps.is_some() {
            self.watch(field, span, sender);
        }
        if field.kind == FieldKind::Prop {
            let mut code = format!("{recv}{}()", field.getter);
            if self.sym.types.get(&field.owner).is_some_and(|t| t.is_extern) {
                code = self.checked_from_qt(code, ty);
            }
            let val = Val::new(code, ty.clone());
            // The getter of a weak property already returns a raw pointer.
            return match &val.ty {
                Ty::Weak(n) => {
                    self.borrow = Borrow::default();
                    Val {
                        ty: Ty::Object(n.clone()).optional(),
                        ..val
                    }
                }
                _ => val,
            };
        }
        if field.ref_kind == RefKind::Child {
            let read = if ty.non_null().is_some() { "data" } else { "get" };
            let mut val = Val::new(format!("{recv}{}.{read}()", field.getter), ty.clone());
            val.child_of_self = recv.strip_suffix("->").is_some_and(|r| r == "this" || r == SELF);
            return val;
        }
        let ty = match field.ref_kind {
            RefKind::Owned => Ty::Owned(Box::new(ty.clone())),
            _ => ty.clone(),
        };
        let mut code = format!("{recv}{}", field.getter);
        if field.ty.has_param() {
            // A field of a generic class that holds what `T` is.
            code = self.element(code, &ty);
        }
        // An object moves such a field out as it goes, after its `owned` ones,
        // and a `deinit` that this runs may reach back through a `weak`
        // reference. The field then holds nothing.
        // The same for a struct that an object holds in a field.
        if field.ref_kind == RefKind::Plain && matches!(ty, Ty::Class(..)) && self.can_be_let_go(&field.owner) {
            code = format!("cute::there({code})");
        }
        let val = Val::place(code, ty);
        let owner = field.ref_kind == RefKind::Owned || field.ty.owns_elements();
        if owner {
            self.borrow.add(&Borrow::field(&field.name, &base));
        }
        let mut val = self.read(val);
        val.skips_dead = field.child_elements;
        if owner {
            val.field = Some(field.clone());
            val.base = base;
        }
        val
    }

    /// The value of a property of Qt as its setter takes it.
    fn field_to_qt(&mut self, code: String, field: &Field) -> String {
        if self.sym.types.get(&field.owner).is_some_and(|t| t.is_extern) {
            self.plain_for_qt(code, &field.ty)
        } else {
            code
        }
    }

    fn watch(&mut self, field: &Rc<Field>, span: Span, sender: Option<&str>) {
        let is_object = field.ty.object().is_some();
        if self
            .sym
            .types
            .get(&field.owner)
            .is_some_and(|t| t.kind == TypeKind::Struct)
        {
            // Part of a value; the property the value came from is watched.
            return;
        }
        let text = self.sym.files[span.file].text[span.start..span.end].to_string();
        if self.sym.is_interface(&field.owner) {
            let message = format!(
                "a binding cannot read `{}.{}`: an interface property has no notify signal",
                field.owner, field.name
            );
            self.error(message, span);
            return;
        }
        match (&field.notify, field.kind) {
            (Some(signal), FieldKind::Prop) => match sender {
                Some(sender) => {
                    let class = self.use_type(&field.owner);
                    let dep = Dep {
                        sender: sender.to_string(),
                        signal: self.signal_ref(&field.owner, signal, &class),
                    };
                    if let Some(deps) = self.deps.as_mut().filter(|d| !d.contains(&dep)) {
                        deps.push(dep);
                    }
                }
                // A step before this one has said what is wrong with the path.
                None if self.errors.iter().any(|d| {
                    (d.span.file, d.span.start) == (span.file, span.start) && d.message.ends_with("no change signal")
                }) => {}
                None => self.error(
                    format!("binding reads `{text}` through a reference that can change"),
                    span,
                ),
            },
            // Objects created once with their owner are a stable path.
            _ if is_object && field.ref_kind == RefKind::Child => {}
            (_, FieldKind::Let) => {}
            _ => self.error(format!("binding reads `{text}`, which has no change signal"), span),
        }
    }

    /// A path made of `self`, children and `owned let` objects keeps naming the
    /// same object.
    fn stable_sender(&self, e: &Expr) -> bool {
        self.stable_object(e).is_some()
    }

    /// Records the `child var` steps of the path `e` that a binding reads
    /// through: giving one another object would not move the binding to it.
    fn note_bound_through(&mut self, e: &Expr, at: Span) {
        let field = match &e.kind {
            ExprKind::Ident(..) => self.own_field(e),
            ExprKind::Member { obj, name, .. } => {
                self.note_bound_through(obj, at);
                let owner = self.stable_object(obj);
                owner.and_then(|c| self.sym.field_of(&c, &name.text))
            }
            _ => None,
        };
        if let Some(f) = field.filter(|f| f.ref_kind == RefKind::Child && f.kind == FieldKind::Var) {
            self.bound_through.push((f.owner.clone(), f.name.clone(), at));
        }
    }

    /// The class of the object that such a path names. Every step is checked.
    fn stable_object(&self, e: &Expr) -> Option<String> {
        let field = match &e.kind {
            ExprKind::SelfExpr => return self.ctx.self_ty.clone(),
            ExprKind::Ident(..) => self.own_field(e)?,
            ExprKind::Member { obj, name, .. } => self.sym.field_of(&self.stable_object(obj)?, &name.text)?,
            _ => return None,
        };
        let fixed = match field.ref_kind {
            RefKind::Child => true,
            // `init`, which may set such a `let`, is over when bindings start.
            RefKind::Owned => field.kind == FieldKind::Let,
            _ => false,
        };
        match fixed && field.ty.non_null().is_none() {
            true => field.ty.object().map(str::to_string),
            false => None,
        }
    }

    /// The symbol table entry behind a value, and how its member types map to
    /// this particular value (type arguments filled in).
    fn member_owner(&self, ty: &Ty) -> (Option<String>, TypeMap) {
        let (name, args): (String, Vec<Ty>) = match ty {
            Ty::String => ("String".into(), vec![]),
            Ty::List(t) => ("List".into(), vec![(**t).clone()]),
            Ty::Set(t) => ("Set".into(), vec![(**t).clone()]),
            Ty::Map(k, v) => ("Map".into(), vec![(**k).clone(), (**v).clone()]),
            Ty::Range => ("Range".into(), vec![]),
            Ty::Flags(_) => ("Flags".into(), vec![]),
            Ty::Struct(n) | Ty::Object(n) | Ty::Interface(n) => (n.clone(), vec![]),
            Ty::Owned(t) if t.object().is_some() => (t.object().unwrap_or_default().into(), vec![]),
            Ty::Class(n, args) => (n.clone(), args.clone()),
            _ => return (None, Box::new(Ty::clone)),
        };
        let params = self
            .sym
            .types
            .get(&name)
            .map(|t| t.type_params.clone())
            .unwrap_or_default();
        let subst: HashMap<String, Ty> = params.into_iter().zip(args).collect();
        let map = move |t: &Ty| {
            t.map(&|t| match t {
                Ty::Param(p) => subst.get(p).cloned(),
                _ => None,
            })
        };
        (Some(name), Box::new(map))
    }

    /// `parent.findChild<Class>(..)`, or with `?.` when `optional`.
    fn find_child(&mut self, parent: &Expr, optional: bool, args: &[Arg], class: &TypeRef) -> Val {
        let val = self.expr(parent, None);
        if val.ty == Ty::Error {
            return val;
        }
        if optional {
            return self.optional_chain(val, parent, |s, inner| s.child_of(inner, parent, args, class));
        }
        let val = self.require_non_null(val, parent);
        if val.ty == Ty::Error {
            return val;
        }
        self.child_of(val, parent, args, class)
    }

    fn child_of(&mut self, val: Val, parent: &Expr, args: &[Arg], class: &TypeRef) -> Val {
        let from = val.ty.object().map(str::to_string);
        let Some(from) = from.filter(|name| self.sym.is_qobject(name)) else {
            let message = format!(
                "`findChild` looks among the children of a QObject; `{}` is not one",
                val.ty
            );
            return self.fail(message, parent.span);
        };
        let to = match self.sym.resolve(class, &self.ctx.type_params) {
            Ok(Ty::Object(name)) if self.sym.is_qobject(&name) => name,
            Ok(other) => {
                return self.fail(format!("`findChild` finds a QObject, not a `{other}`"), class.span);
            }
            Err(d) => {
                self.errors.push(d);
                return Val::error();
            }
        };
        if let Some(t) = self.sym.types.get(&to) {
            self.refs.push((class.span, t.def));
        }
        let object = self.coerce(val, &Ty::Object(from).optional(), parent.span);
        let named: Vec<Val> = args.iter().map(|a| self.expr_as(&a.value, &Ty::String)).collect();
        if args.len() > 1 || args.iter().any(|a| a.name.is_some()) {
            let span = args.last().map_or(class.span, |a| a.value.span);
            return self.fail("`findChild` takes at most the object name", span);
        }
        let cpp = self.use_type(&to);
        let name = named.first().map_or_else(String::new, |v| v.code.clone());
        self.effects += 1;
        Val {
            code: format!("cute::pointer({})->findChild<{cpp}*>({name})", object.code),
            ty: Ty::Object(to).optional(),
            atom: true,
            lvalue: false,
            ..object
        }
    }

    /// `obj as? Class`, which is `qobject_cast`. The result is the object it
    /// was given, or `null`, so it is borrowed from the same owner.
    fn checked_cast(&mut self, obj: &Expr, class: &TypeRef, span: Span) -> Val {
        if let ExprKind::Call(callee, args) = &obj.kind {
            match &callee.kind {
                ExprKind::Member {
                    obj: parent,
                    name,
                    optional,
                } if name.text == FIND_CHILD => {
                    return self.find_child(parent, *optional, args, class);
                }
                _ => {}
            }
        }
        let val = self.expr(obj, None);
        if val.ty == Ty::Error {
            return val;
        }
        let from = val.ty.object().map(str::to_string);
        // A QObject by `qobject_cast`, another polymorphic class by `dynamic_cast`.
        let polymorphic = |name: &String| {
            self.sym.is_qobject(name) || self.sym.is_plain(name) || self.sym.ancestors(name).iter().any(|t| t.subclass)
        };
        let Some(from) = from.filter(polymorphic) else {
            let mut message = format!("`as?` casts a QObject to a subclass; `{}` is not one", val.ty);
            if let Ty::Interface(name) = val.ty.non_null().unwrap_or_else(|| val.ty.clone()) {
                message = format!(
                    "`as?` cannot cast a value of the interface `{name}`, which may be a `class`: \
                     say what you need as a method of `{name}`"
                );
            }
            return self.fail(message, obj.span);
        };
        let to = match self.sym.resolve(class, &self.ctx.type_params) {
            Ok(Ty::Object(name)) => name,
            Ok(other) => {
                return self.fail(format!("`as?` needs a subclass of `{from}`, not `{other}`"), class.span);
            }
            Err(d) => {
                self.errors.push(d);
                return Val::error();
            }
        };
        if self.sym.upcast_distance(&from, &to).is_some() {
            let message = format!("this is already a `{to}`; `as?` is for a subclass of `{from}`");
            return self.fail(message, span);
        }
        if self.sym.upcast_distance(&to, &from).is_none() {
            return self.fail(format!("a `{from}` is never a `{to}`"), class.span);
        }
        if let Some(t) = self.sym.types.get(&to) {
            self.refs.push((class.span, t.def));
        }
        let from_class = from.clone();
        let pointer = self.coerce(val, &Ty::Object(from).optional(), obj.span);
        if pointer.ty == Ty::Error {
            return pointer;
        }
        let cpp = self.use_type(&to);
        let cast = if self.sym.is_qobject(&to) && self.sym.is_qobject(&from_class) {
            "qobject_cast"
        } else {
            "dynamic_cast"
        };
        Val {
            code: format!("{cast}<{cpp}*>(cute::pointer({}))", pointer.code),
            ty: Ty::Object(to).optional(),
            atom: true,
            lvalue: false,
            ..pointer
        }
    }

    fn require_non_null(&mut self, val: Val, e: &Expr) -> Val {
        match val.ty.non_null() {
            None => val,
            Some(inner) => {
                self.error(format!("`{}` may be null", expr_text(e)), e.span);
                Val { ty: inner, ..val }
            }
        }
    }

    /// The receiver of a member. `a?.b.c` is reported once: `?.` covers the one
    /// member or call after it.
    fn receiver_non_null(&mut self, val: Val, e: &Expr) -> Val {
        if val.ty.non_null().is_none() || !ends_optionally(e) {
            return self.require_non_null(val, e);
        }
        let message = format!(
            "`{}` may be null: `?.` covers one step, so write `?.` again after it",
            expr_text(e)
        );
        self.fail(message, e.span)
    }

    /// `Qt`, `QIODevice`, `Shape`: a dotted path that names a type, not a value.
    fn scope_path(&self, e: &Expr) -> Option<String> {
        let path = match &e.kind {
            ExprKind::Ident(name, _) if !self.is_local(name) => {
                let own = self.ctx.self_ty.as_ref();
                if own.is_some_and(|t| self.sym.field_of(t, name).is_some()) {
                    return None;
                }
                name.clone()
            }
            ExprKind::Member { obj, name, .. } => format!("{}.{}", self.scope_path(obj)?, name.text),
            _ => return None,
        };
        let known = self.sym.is_scope(&path);
        // `Qt.AlignmentFlag` needs `Qt` to resolve even when it is no type.
        known.then_some(path)
    }

    fn member(&mut self, obj: &Expr, name: &Name, optional: bool, span: Span) -> Val {
        if let Some(scope) = self.scope_path(obj) {
            return self.scope_member(&scope, name, span);
        }
        self.member_of_self = matches!(obj.kind, ExprKind::SelfExpr);
        let recv = self.expr(obj, None);
        if recv.ty == Ty::Error {
            return recv;
        }
        if optional {
            return self.optional_chain(recv, obj, |s, inner| s.member_of(inner, obj, name, span));
        }
        let recv = self.receiver_non_null(recv, obj);
        if recv.ty == Ty::Error {
            return recv;
        }
        self.member_of(recv, obj, name, span)
    }

    fn member_of(&mut self, recv: Val, obj: &Expr, name: &Name, span: Span) -> Val {
        let recv = self.through_constraint(recv, &name.text);
        let (class, map) = self.member_owner(&recv.ty);
        if let Some(class) = &class {
            if let Some(field) = self.sym.field_of(class, &name.text) {
                self.mark_field(class, span, false);
                let ty = map(&field.ty);
                // The field goes with an object that only this expression
                // keeps, and a later statement may still read it.
                let recv = match &recv.ty {
                    Ty::Owned(_) | Ty::Class(..) => self.keep_temporary(recv),
                    _ => recv,
                };
                let sender = self.stable_sender(obj).then(|| match recv.ty {
                    // `connect` takes a plain pointer.
                    Ty::Owned(_) => format!("{}.get()", recv.op()),
                    _ => recv.code.clone(),
                });
                if (field.ref_kind == RefKind::Owned || field.ty.owns_elements()) && self.sym.owns(&recv.ty) {
                    let anchor = self.anchor(obj);
                    self.borrow.add(&anchor);
                }
                if self.deps.is_some() && sender.is_some() {
                    self.note_bound_through(obj, span);
                }
                let whole = if self.deps.is_some() { span } else { name.span };
                return self.read_field(recv.dot(), base_text(obj), &field, &ty, whole, sender.as_deref());
            }
            if !self.sym.methods_of(class, &name.text).is_empty() {
                let message = format!("`{0}` is a method; call it with `{0}()`", name.text);
                return self.fail(message, name.span);
            }
            if !self.sym.signals_of(class, &name.text).is_empty() {
                let message = format!("`{}` is a signal; use `on`, `.connect` or `await`", name.text);
                return self.fail(message, name.span);
            }
        }
        let meant = class.map_or_else(String::new, |c| self.sym.did_you_mean(&c, &name.text, false));
        self.fail(format!("`{}` has no member `{}`{meant}", recv.ty, name.text), name.span)
    }

    /// `a?.b`: runs `then` on the non-null value and yields null otherwise.
    fn optional_chain(&mut self, recv: Val, obj: &Expr, then: impl FnOnce(&mut Self, Val) -> Val) -> Val {
        let Some(inner) = recv.ty.non_null() else {
            return self.fail(format!("`{}` is never null; use `.`", expr_text(obj)), obj.span);
        };
        let tmp = self.fresh();
        let is_std = matches!(&recv.ty, Ty::Optional(t) if !t.is_pointer());
        self.emit(format!("auto &&{tmp} = {};", recv.code));
        if !recv.lvalue {
            self.keep(&tmp, &recv.ty);
        }
        let code = match is_std {
            true if is_generic(&recv.ty) => format!("cute::held({tmp})"),
            true => format!("(*{tmp})"),
            false => tmp.clone(),
        };
        let mut inner = Val::place(code, inner);
        inner.borrow = recv.borrow.clone();
        let (lines, val) = self.capture(|s| then(s, inner));
        if val.ty == Ty::Error {
            return val;
        }
        if val.ty == Ty::Unit {
            self.emit(format!("if ({tmp}) {{"));
            self.buf.extend(lines);
            self.emit(format!("{};", val.code));
            self.emit("}");
            return Val::new("", Ty::Unit);
        }
        let val = match &val.ty {
            Ty::Owned(t) if val.lvalue => {
                let t = (**t).clone();
                self.coerce(val, &t, obj.span)
            }
            t if val.lvalue && t.owns_elements() => {
                let view = t.view_of_owned().unwrap_or(Ty::Error);
                self.coerce(val, &view, obj.span)
            }
            _ => self.widen(val),
        };
        let ty = match &val.ty {
            Ty::Owned(t) => Ty::Owned(Box::new(t.clone().optional())),
            t => t.clone().optional(),
        };
        let out = self.fresh();
        let cpp = self.cpp(&ty);
        self.emit(format!("{cpp} {out}{{}};"));
        self.emit(format!("if ({tmp}) {{"));
        self.buf.extend(lines);
        self.emit(format!("{out} = {};", val.code));
        self.emit("}");
        if ty.is_owner() {
            Val::new(format!("std::move({out})"), ty)
        } else {
            Val::new(out, ty)
        }
    }

    fn scope_member(&mut self, scope: &str, name: &Name, span: Span) -> Val {
        if let Some(info) = self.sym.enums.get(scope).filter(|e| !e.is_extern) {
            let Some(case) = info.cases.iter().find(|c| c.name == name.text) else {
                return self.fail(format!("`{scope}` has no case `{}`", name.text), name.span);
            };
            self.refs.push((name.span, case.def));
            if let Some(job) = &mut self.job {
                job.mark_member(span, Mark::Scoped);
            }
            if !case.fields.is_empty() {
                return self.fail(format!("`{}` needs its values: `{}(...)`", name.text, name.text), span);
            }
            let ty = Ty::Enum(scope.to_string());
            let cpp = self.use_enum(scope);
            return if info.is_plain() {
                Val::new(format!("{cpp}::{}", cpp_name(&name.text)), ty)
            } else {
                Val::new(format!("{cpp}{{{cpp}::{}{{}}}}", case_name(scope, &name.text)), ty)
            };
        }
        if let Some(info) = self.sym.constant(scope, &name.text) {
            let (enum_name, def) = (info.name.clone(), info.def);
            self.refs.push((name.span, def));
            if let Some(job) = &mut self.job {
                job.mark_member(span, Mark::Scoped);
            }
            let code = self.enum_constant(&enum_name, &name.text);
            return Val::new(code, Ty::QtEnum(enum_name));
        }
        self.fail(format!("`{scope}` has no member `{}`", name.text), name.span)
    }

    fn index(&mut self, obj: &Expr, index: &Expr) -> Val {
        let mut types = None;
        let mut is_map = false;
        let mut is_owned = false;
        let to_change = std::mem::take(&mut self.to_change);
        let vals = self.sequence(&[obj, index], obj.span, |s, i, e| {
            if i == 1 {
                let key = types.as_ref().map_or(Ty::Error, |(key, _): &(Ty, Ty)| key.clone());
                return s.expr_as(e, &key);
            }
            s.to_change = to_change;
            let recv = s.expr(e, None);
            s.to_change = false;
            let recv = s.require_non_null(recv, e);
            let owned = recv.ty.owns_elements();
            let recv = if owned { s.keep_temporary(recv) } else { recv };
            let view = recv.ty.view_of_owned();
            types = match view.as_ref().unwrap_or(&recv.ty) {
                Ty::List(t) => Some((Ty::Int, (**t).clone())),
                Ty::String => Some((Ty::Int, Ty::String)),
                Ty::Struct(n) if n == "QByteArray" => Some((Ty::Int, Ty::Int)),
                Ty::Map(k, v) => Some(((**k).clone(), v.clone().optional())),
                Ty::Error => None,
                t => {
                    let message = format!("cannot index a `{t}`");
                    s.error(message, obj.span);
                    None
                }
            };
            is_map = matches!(recv.ty, Ty::Map(..));
            is_owned = owned;
            recv
        });
        let Some((_, ty)) = types else { return Val::error() };
        let mut vals = vals;
        // The element may be reached twice; the index is computed once.
        if to_change && may_have_effects(index) {
            self.spill(&mut vals[1]);
        }
        let func = if is_map {
            "lookup"
        } else if to_change {
            "item"
        } else {
            "at"
        };
        let code = if is_owned {
            format!("{}.{func}({})", vals[0].op(), vals[1].code)
        } else {
            format!("cute::{func}({}, {})", vals[0].code, vals[1].code)
        };
        let val = Val::new(self.element(code, &ty), ty);
        self.read(val)
    }

    /// `flags.testFlag(Enum.value)`.
    fn test_flag(&mut self, recv: Val, flag: Ty, args: &[Arg], span: Span) -> Val {
        let [only] = args else {
            return self.fail("`testFlag` takes one flag", span);
        };
        let value = self.expr_as(&only.value, &flag);
        self.mark_call(Mark::Safe);
        Val::new(format!("{}testFlag({})", recv.dot(), value.code), Ty::Bool)
    }

    fn binary(&mut self, op: &'static str, l: &Expr, r: &Expr, span: Span) -> Val {
        if op == "&&" || op == "||" {
            let left = self.expr_as(l, &Ty::Bool);
            let (setup, right) = self.capture(|s| s.expr_as(r, &Ty::Bool));
            if setup.is_empty() {
                // Mixing the two without parentheses draws a warning.
                return Val::compound(format!("{} {op} {}", left.op(), right.op()), Ty::Bool);
            }
            let tmp = self.fresh();
            self.emit(format!("bool {tmp} = {};", left.code));
            self.emit(format!("if ({}{tmp}) {{", if op == "&&" { "" } else { "!" }));
            self.buf.extend(setup);
            self.emit(format!("{tmp} = {};", right.code));
            self.emit("}");
            return Val::new(tmp, Ty::Bool);
        }
        let show = self.is_shown(span);
        // `r == Ok(6)`, `list == [Ok(6)]`: the type of an `Ok` or `Err` comes
        // from the other side.
        let equality = op == "==" || op == "!=";
        let untyped = [l, r].map(|e| equality && self.takes_type(e));
        let mut first = Ty::Error;
        let mut vals = self.sequence(&[l, r], l.span, |s, i, e| {
            let val = if untyped[i] && !untyped[1 - i] {
                let other = if i == 0 { s.probe(r) } else { first.clone() };
                match s.result_ctor(e) {
                    Some(name) => s.compared_result(name, e, other),
                    None => s.expr(e, Some(&other)),
                }
            } else {
                s.expr(e, None)
            };
            if i == 0 {
                first = val.ty.clone();
            }
            val
        });
        let (right, left) = (
            vals.pop().unwrap_or_else(Val::error),
            vals.pop().unwrap_or_else(Val::error),
        );
        if left.ty == Ty::Error || right.ty == Ty::Error {
            return Val::error();
        }
        match op {
            "==" | "!=" => self.equality(op, left, right, span, show),
            "<" | "<=" | ">" | ">=" => {
                let (mut left, mut right) = (self.widen(left), self.widen(right));
                let numeric = |t: &Ty| matches!(t, Ty::Int | Ty::Float);
                let extern_value = matches!(&left.ty, Ty::Struct(n) if self.sym.types[n].ops.ordered);
                // What a type parameter needs for it, the caller provides.
                let of_param = left.ty == right.ty && matches!(left.ty, Ty::Param(_)) && self.ctx.owner.is_some();
                if of_param {
                    let what = format!("`{op}`");
                    let why = format!("orders values with `{op}`");
                    self.require(Kind::Comparable, &left.ty, span, &what, &why);
                }
                if numeric(&left.ty) && numeric(&right.ty)
                    || of_param
                    || left.ty == right.ty && (left.ty == Ty::String || extern_value)
                {
                    self.show(show, Some(&mut left), Some(&mut right));
                    let right = if left.code == right.code {
                        format!("cute::id({})", right.code)
                    } else {
                        right.op()
                    };
                    return Val::compound(format!("{} {op} {right}", left.op()), Ty::Bool);
                }
                self.fail(format!("cannot compare `{}` with `{}`", left.ty, right.ty), span)
            }
            _ => self.arithmetic(op, left, right, span),
        }
    }

    /// Whether `e` has no type of its own: an `Ok` or `Err`, or a list or map
    /// literal whose type would be taken from one.
    fn takes_type(&self, e: &Expr) -> bool {
        match &e.kind {
            ExprKind::Array(items) => {
                items.iter().any(|i| matches!(i.kind, ExprKind::Null))
                    || items.first().is_some_and(|i| self.takes_type(i))
            }
            ExprKind::Map(entries) => entries.first().is_some_and(|(_, v)| self.takes_type(v)),
            _ => self.result_ctor(e).is_some(),
        }
    }

    /// `Ok` or `Err`, when `e` makes a `Result` with one of them.
    fn result_ctor(&self, e: &Expr) -> Option<&'static str> {
        let ExprKind::Call(callee, _) = &e.kind else {
            return None;
        };
        let ExprKind::Ident(name, _) = &callee.kind else {
            return None;
        };
        let name = ["Ok", "Err"].into_iter().find(|n| n == name)?;
        let owner = self.ctx.self_ty.as_deref();
        let member =
            owner.is_some_and(|o| !self.sym.methods_of(o, name).is_empty() || !self.sym.signals_of(o, name).is_empty());
        (!self.is_local(name) && !member).then_some(name)
    }

    /// An `Ok(..)` or `Err(..)` compared with a value of type `other`. It takes
    /// that type, but only borrows: a comparison never takes an object over.
    fn compared_result(&mut self, name: &str, e: &Expr, other: Ty) -> Val {
        let expected = match other.non_null().unwrap_or_else(|| other.clone()) {
            Ty::Result(ok, err) => {
                let part = if name == "Ok" { &ok } else { &err };
                if part.is_unique() {
                    let message =
                        format!("`{name}(..)` cannot be compared with a `{other}`, which owns its value; use `match`");
                    return self.fail(message, e.span);
                }
                Ty::Result(ok, err)
            }
            Ty::Error => Ty::Error,
            _ => {
                let message = format!("cannot compare `{other}` with `{name}(..)`, which is a `Result`");
                return self.fail(message, e.span);
            }
        };
        self.expr(e, Some(&expected))
    }

    fn equality(&mut self, op: &str, left: Val, right: Val, span: Span, show: bool) -> Val {
        // `x == null`
        for (value, other) in [(&left, &right), (&right, &left)] {
            if other.ty == Ty::Null {
                if value.ty.non_null().is_none() {
                    let message = format!("a `{}` is never null", value.ty);
                    return self.fail(message, span);
                }
                let mut value = value.clone();
                if other.code == right.code {
                    self.show(show, Some(&mut value), None);
                } else {
                    self.show(show, None, Some(&mut value));
                }
                let not = if op == "==" { "!" } else { "" };
                let code = if is_generic(&value.ty) {
                    format!("{not}static_cast<bool>({})", value.code)
                } else if value.ty.object().is_some() || value.ty.non_null().is_some_and(|t| t.is_pointer()) {
                    format!("{} {op} nullptr", value.op())
                } else {
                    format!("{not}{}.has_value()", value.op())
                };
                return Val::compound(code, Ty::Bool);
            }
        }
        let borrow = |s: &mut Self, v: Val| match &v.ty {
            t if t.owns_elements() => {
                let view = t.view_of_owned().unwrap_or(Ty::Error);
                s.borrowed_view(v, &view)
            }
            Ty::Owned(t) => {
                let t = (**t).clone();
                s.coerce(v, &t, span)
            }
            _ => s.widen(v),
        };
        let (mut left, mut right) = (borrow(self, left), borrow(self, right));
        let (l, r) = (left.ty.clone(), right.ty.clone());
        let related = |a: &Ty, b: &Ty| match (a.object(), b.object()) {
            (Some(a), Some(b)) => self.sym.upcast_distance(a, b).is_some() || self.sym.upcast_distance(b, a).is_some(),
            _ => false,
        };
        for t in [&l, &r] {
            if !self.sym.comparable(t) {
                let mut message = format!("values of `{t}` cannot be compared");
                if let Ty::Result(ok, err) = t.non_null().unwrap_or_else(|| (*t).clone()) {
                    for (case, part) in [("Ok", *ok), ("Err", *err)] {
                        if part != Ty::Unit && !self.sym.comparable(&part) {
                            message += &format!(", because its `{case}` value is a `{part}`, which cannot be");
                            break;
                        }
                    }
                }
                return self.fail(message, span);
            }
        }
        for t in [&l, &r] {
            let what = format!("`{op}`");
            let why = format!("compares values with `{op}`");
            self.require(Kind::Equatable, t, span, &what, &why);
        }
        if left.code == right.code {
            self.show(show, Some(&mut left), Some(&mut right));
            // `a == a` is allowed here, but draws a C++ warning.
            let same = format!("{} {op} cute::id({})", left.op(), right.code);
            return Val::compound(same, Ty::Bool);
        }
        if related(&l, &r) || l == r {
            self.show(show, Some(&mut left), Some(&mut right));
            return Val::compound(format!("{} {op} {}", left.op(), right.op()), Ty::Bool);
        }
        let (mut left, mut right) = if self.cost(&r, &l, true).is_some() {
            let right = self.coerce(right, &l, span);
            (left, right)
        } else if self.cost(&l, &r, true).is_some() {
            (self.coerce(left, &r, span), right)
        } else {
            return self.fail(format!("cannot compare `{l}` with `{r}`"), span);
        };
        self.show(show, Some(&mut left), Some(&mut right));
        Val::compound(format!("{} {op} {}", left.op(), right.op()), Ty::Bool)
    }

    fn arithmetic(&mut self, op: &str, left: Val, right: Val, span: Span) -> Val {
        if left.ty.owns_elements() || right.ty.owns_elements() {
            let message = format!("`{op}` would copy a list that owns objects; move them with `append`");
            return self.fail(message, span);
        }
        let (mut left, mut right) = (self.widen(left), self.widen(right));
        // Adding flags gives another number as soon as two share a bit.
        let flag = |ty: &Ty| match ty {
            Ty::Flags(n) | Ty::QtEnum(n) => self.sym.enums.get(n).is_some_and(|e| e.flags.is_some()),
            _ => false,
        };
        if op == "+" && (flag(&left.ty) || flag(&right.ty)) {
            return self.fail("combine flags with `|`, not `+`", span);
        }
        // `Qt.UserRole + 1`: a Qt enum next to an integer counts as that integer.
        if matches!(op, "+" | "-" | "*" | "/" | "%") {
            if matches!(left.ty, Ty::QtEnum(_)) && right.ty == Ty::Int {
                left = self.coerce(left, &Ty::Int, span);
            } else if matches!(right.ty, Ty::QtEnum(_)) && left.ty == Ty::Int {
                right = self.coerce(right, &Ty::Int, span);
            }
        }
        let ty = match (&left.ty, &right.ty, op) {
            (Ty::Error, ..) | (_, Ty::Error, _) => return Val::error(),
            (Ty::Int, Ty::Int, "+" | "-" | "*") => Ty::Int,
            // Division by zero must stop with a message, not with undefined behaviour.
            (Ty::Int, Ty::Int, "/" | "%") => {
                let func = if op == "/" { "div" } else { "mod" };
                return Val::new(format!("cute::{func}({}, {})", left.code, right.code), Ty::Int);
            }
            (Ty::Int | Ty::Float, Ty::Int | Ty::Float, "+" | "-" | "*" | "/") => Ty::Float,
            (Ty::String, Ty::String, "+") => Ty::String,
            (Ty::List(a), Ty::List(b), "+") if a == b => left.ty.clone(),
            (Ty::QtEnum(a) | Ty::Flags(a), Ty::QtEnum(b) | Ty::Flags(b), "|" | "&") if a == b => {
                let has_flags = self.sym.enums.get(a).is_some_and(|e| e.flags.is_some());
                if !has_flags {
                    return self.fail(format!("values of `{a}` cannot be combined"), span);
                }
                let flags = Ty::Flags(a.clone());
                let left = self.coerce(left, &flags, span);
                return Val::compound(format!("{} {op} {}", left.op(), right.op()), flags);
            }
            // Qt value types bring their own operators (`QPoint + QPoint`).
            (Ty::Struct(a), b, "+") if *b == left.ty && self.sym.types[a].ops.add => left.ty.clone(),
            (Ty::Struct(a), b, "-") if *b == left.ty && self.sym.types[a].ops.sub => left.ty.clone(),
            (a, b, _) => {
                let message = format!("`{op}` does not work on `{a}` and `{b}`");
                return self.fail(message, span);
            }
        };
        Val::compound(format!("{} {op} {}", left.op(), right.op()), ty)
    }

    fn coalesce(&mut self, l: &Expr, r: &Expr, expected: Option<&Ty>) -> Val {
        let mut left = self.expr(l, None);
        // What cannot be copied moves out of the local that has it.
        let move_only = self.sym.is_move_only(&left.ty);
        if left.lvalue && (move_only || matches!((&left.ty, expected), (Ty::Owned(_), Some(Ty::Owned(_))))) {
            let ty = left.ty.clone();
            left = self.move_out(left, ty, l.span);
        }
        let Some(inner) = left.ty.non_null() else {
            if left.ty == Ty::Error {
                return left;
            }
            return self.fail(format!("`{}` is never null", expr_text(l)), l.span);
        };
        let inner = match inner {
            Ty::Owned(t) if left.lvalue => *t,
            t => t.widened(),
        };
        let tmp = self.fresh();
        self.emit(format!("auto &&{tmp} = {};", left.code));
        let (setup, right) = self.capture(|s| s.expr(r, Some(&inner)));
        let jumps = right.ty == Ty::Never;
        if right.ty == Ty::Null {
            return self.fail("the value after `??` is always null", r.span);
        }
        // `a ?? b` stays nullable when `b` is.
        let ty = if right.ty.non_null().is_some() {
            inner.clone().optional()
        } else {
            inner.clone()
        };
        let is_std = matches!(&left.ty, Ty::Optional(t) if !t.is_pointer());
        let present = match &inner {
            _ if is_generic(&left.ty) => Val::new(format!("cute::held({tmp})"), inner.clone()),
            _ if move_only => Val::new(format!("std::move(*{tmp})"), inner.clone()),
            _ if is_std => Val::new(format!("*{tmp}"), inner.clone()),
            Ty::Owned(_) => Val::new(format!("std::move({tmp})"), inner.clone()),
            _ if matches!(left.ty, Ty::Owned(_)) => Val::new(format!("{tmp}.get()"), inner.clone()),
            _ => Val::new(tmp.clone(), inner.clone()),
        };
        let (more, right) = self.capture(|s| s.coerce(right, &ty, r.span));
        let kept = left.borrow.clone();
        self.slot(Some(ty.clone()), |s, sink| {
            let Sink::Slot(i) = sink else { return false };
            let out = s.slots[i].name.clone();
            let present = s.coerce(present, &ty, l.span);
            s.fill_slot(i, &ty, &kept, l.span);
            s.fill_slot(i, &ty, &right.borrow, r.span);
            s.emit(format!("if ({tmp}) {{"));
            s.emit(format!("{out} = {};", present.code));
            s.emit("} else {");
            s.buf.extend(setup);
            s.buf.extend(more);
            if !jumps {
                s.emit(format!("{out} = {};", right.code));
            }
            s.emit("}");
            false
        })
    }

    fn array(&mut self, items: &[Expr], expected: Option<&Ty>, span: Span) -> Val {
        let expected = expected.map(Ty::without_null);
        if let Some(list) = expected.filter(|t| t.owns_elements() && !items.is_empty()) {
            return self.owned_literal(items, list, span);
        }
        let (mut elem, is_set) = match expected {
            Some(Ty::List(t)) => (Some((**t).clone()), false),
            Some(Ty::Set(t)) => (Some((**t).clone()), true),
            _ => (None, false),
        };
        if items.is_empty() {
            return Val::new("{}", Ty::EmptyList);
        }
        let gives = std::mem::take(&mut self.gives_elements);
        let is_null = |e: &&Expr| matches!(e.kind, ExprKind::Null);
        if elem.is_none() && items.iter().any(|i| is_null(&i)) {
            // `[1, null]` is a list of `Int?`.
            if let Some(value) = items.iter().find(|i| !is_null(i)) {
                elem = match self.probe(value).widened() {
                    Ty::Error | Ty::LocalFn(_) => None,
                    Ty::Owned(t) => Some(t.optional()),
                    t => Some(t.optional()),
                };
            }
        }
        let vals = self.sequence(items, span, |s, _, item| {
            let mut val = s.expr(item, elem.as_ref());
            if gives {
                s.check_item_given(item, &val);
            }
            if let Ty::Owned(t) = val.ty.clone().widened() {
                if gives {
                    if let ExprKind::Ident(name, _) = &item.kind {
                        s.kept_by_receiver(name, 0);
                    }
                    val = Val::new(format!("{}.release()", val.op()), *t);
                }
            }
            let ty = match elem.clone() {
                Some(t) => t,
                None => {
                    let t = s.inferred(&val, TEMPORARY, item.span);
                    elem = Some(t.clone());
                    t
                }
            };
            if matches!(ty, Ty::LocalFn(_)) && s.is_param_value(&val.code) {
                let message = s.cannot_keep(&val.code, &ty);
                s.error(message, item.span);
                return Val::error();
            }
            if matches!(ty, Ty::Task(_) | Ty::LocalFn(_)) {
                let hint = if matches!(ty, Ty::LocalFn(_)) {
                    "closures"
                } else {
                    "async calls; `await` them first"
                };
                s.error(format!("a list cannot hold {hint}"), item.span);
                return Val::error();
            }
            if matches!(ty, Ty::Owned(_)) {
                s.error(owned::UNTYPED_LIST, item.span);
                return Val::error();
            }
            s.coerce(val, &ty, item.span)
        });
        let elem = elem.unwrap_or(Ty::Error);
        if elem == Ty::Unit {
            return self.fail("list elements have no value", span);
        }
        let ty = if is_set {
            Ty::Set(Box::new(elem))
        } else {
            Ty::List(Box::new(elem))
        };
        let codes: Vec<String> = vals.into_iter().map(|v| v.code).collect();
        let cpp = self.cpp(&ty);
        Val::new(format!("{cpp}{{{}}}", codes.join(", ")), ty)
    }

    fn map(&mut self, entries: &[(Expr, Expr)], expected: Option<&Ty>) -> Val {
        if entries.is_empty() {
            return Val::new("{}", Ty::EmptyMap);
        }
        let expected = expected.map(Ty::without_null);
        if let Some(map) = expected.filter(|t| t.owns_elements()) {
            return self.owned_map_literal(entries, map);
        }
        let mut types: [Option<Ty>; 2] = match expected {
            Some(Ty::Map(k, v)) => [Some((**k).clone()), Some((**v).clone())],
            _ => [None, None],
        };
        let flat: Vec<&Expr> = entries.iter().flat_map(|(k, v)| [k, v]).collect();
        let vals = self.sequence(&flat, flat[0].span, |s, i, item| {
            let val = s.expr(item, types[i % 2].as_ref());
            let ty = match types[i % 2].clone() {
                Some(t) => t,
                None => {
                    let t = s.inferred(&val, TEMPORARY, item.span);
                    types[i % 2] = Some(t.clone());
                    t
                }
            };
            if ty.is_local_fn() {
                return s.fail("a map cannot hold closures; write its type: `[K: fn(...)]`", item.span);
            }
            s.coerce(val, &ty, item.span)
        });
        let [key, value] = types.map(|t| Box::new(t.unwrap_or(Ty::Error)));
        let ty = Ty::Map(key, value);
        let pairs: Vec<String> = vals
            .chunks(2)
            .map(|kv| format!("{{{}, {}}}", kv[0].code, kv[1].code))
            .collect();
        let cpp = self.cpp(&ty);
        Val::new(format!("{cpp}{{{}}}", pairs.join(", ")), ty)
    }

    // ----- errors and async -----

    /// A result to take apart. One that owns an object has to be moved.
    fn taken(&mut self, e: &Expr) -> Val {
        let val = self.expr(e, None);
        if val.lvalue && self.is_unique(&val.ty) {
            let ty = val.ty.clone();
            return self.move_out(val, ty, e.span);
        }
        val
    }

    fn result_operand(&mut self, inner: &Expr, what: &str) -> Option<(String, Ty, Ty)> {
        let val = self.taken(inner);
        let Ty::Result(t, e) = val.ty.clone() else {
            if !matches!(val.ty, Ty::Error | Ty::Never) {
                let message = match val.ty {
                    Ty::Task(_) => format!("`{}` must be awaited first", expr_text(inner)),
                    ref t => format!("{what} needs a `Result`, found `{t}`"),
                };
                self.error(message, inner.span);
            }
            return None;
        };
        let tmp = self.fresh();
        self.emit(format!("auto {tmp} = {};", val.code));
        Some((tmp, *t, *e))
    }

    fn try_expr(&mut self, inner: &Expr, span: Span) -> Val {
        if self.ctx.in_handler && !self.ctx.typed_closure {
            return self.fail("`?` cannot propagate out of a handler", span);
        }
        if self.ctx.in_closure && !self.ctx.typed_closure {
            return self.fail("`?` cannot propagate out of a closure", span);
        }
        let Some((tmp, ok, err)) = self.result_operand(inner, "`?`") else {
            return Val::error();
        };
        let Some(Ty::Result(_, target)) = self.ctx.ret.clone() else {
            return self.fail("`?` needs a function that returns a `Result`", span);
        };
        let error = self.coerce(Val::new(format!("std::move({tmp}).error()"), err), &target, span);
        let word = if self.ctx.is_async { "co_return" } else { "return" };
        self.emit(format!("if ({tmp}.isErr()) {word} cute::Err{{{}}};", error.code));
        if ok == Ty::Unit {
            return Val::new("", Ty::Unit);
        }
        let code = self.element(format!("std::move({tmp}).value()"), &ok);
        self.read(Val::new(code, ok))
    }

    fn else_expr(&mut self, inner: &Expr, fallback: &Block) -> Val {
        let Some((tmp, ok, _)) = self.result_operand(inner, "`else`") else {
            self.capture(|s| s.block(fallback, Sink::Discard));
            return Val::error();
        };
        self.slot(Some(ok.clone()), |s, sink| {
            let Sink::Slot(i) = sink else { return false };
            let out = s.slots[i].name.clone();
            s.emit(format!("if ({tmp}.isOk()) {{"));
            if ok != Ty::Unit {
                s.emit(format!("{out} = std::move({tmp}).value();"));
            }
            s.emit("} else {");
            s.block(fallback, sink);
            s.emit("}");
            false
        })
    }

    fn await_expr(&mut self, inner: &Expr, expected: Option<&Ty>, span: Span) -> Val {
        self.acts.direct = true;
        if self.ctx.in_stops {
            return self.fail("`assert stops` cannot `await`", span);
        }
        // A closure is `async` only when its type says so.
        if self.ctx.in_handler || !self.ctx.is_async {
            return self.fail("`await` is only allowed directly inside an `async fn`", span);
        }
        self.uses_async = true;
        // What an awaited signal of Qt or QML carries holds plain pointers.
        let mut raw = false;
        let (code, ty) = if let Some((sender, signal)) = self.signal_operand(inner) {
            let ty = match signal.params.as_slice() {
                [only] => only.ty.clone(),
                _ => Ty::Unit,
            };
            raw = self.raw_signal(&signal);
            (self.wait_for(&sender, &signal, &ty), ty)
        } else if let ExprKind::Background(call) = &inner.kind {
            match self.background_result(call) {
                Some(job) => job,
                None => return Val::error(),
            }
        } else {
            // The awaited call gives what is expected here, so a generic one
            // can infer from it.
            let outer = self.awaited.replace(inner.span);
            let val = self.expr(inner, expected);
            self.awaited = outer;
            match val.ty.clone() {
                Ty::Job(result) => self.await_job(&val.code, *result),
                Ty::Stream(_, result) => self.await_job(&val.code, *result),
                // The result is moved out of the task, so it can be awaited once.
                Ty::Task(t) if val.lvalue => {
                    let ty = val.ty.clone();
                    (self.move_out(val, ty, inner.span).code, *t)
                }
                Ty::Task(t) => (val.code, *t),
                Ty::Error => return val,
                // `await a?.f()`: waits only when there is something to call.
                Ty::Optional(t) if matches!(*t, Ty::Task(_)) && !val.lvalue => {
                    let Ty::Task(t) = *t else { return Val::error() };
                    return self.await_optional(&val.code, *t);
                }
                t => {
                    return self.fail(
                        format!("`await` needs an async call or a signal, found `{t}`"),
                        inner.span,
                    )
                }
            }
        };
        if let (Ty::Optional(_), true) = (&ty, code.ends_with(FLATTEN)) {
            let code = code.trim_end_matches(FLATTEN);
            let tmp = self.fresh();
            self.emit(format!("auto {tmp} = (co_await {code}).value_or(std::nullopt);"));
            self.check_guard();
            self.after_await();
            return Val::new(format!("std::move({tmp})"), ty);
        }
        if ty == Ty::Unit {
            self.emit(format!("co_await {code};"));
            self.check_guard();
            self.after_await();
            return Val::new("", Ty::Unit);
        }
        let tmp = self.fresh();
        self.emit(format!("auto {tmp} = co_await {code};"));
        self.check_guard();
        self.after_await();
        if let Ty::Weak(class) = &ty {
            // A `weak T?` type argument: read it as `T?`.
            let class = self.use_type(class);
            Val::new(format!("static_cast<{class} *>({tmp})"), ty.optional())
        } else if ty.is_owner() || matches!(ty, Ty::Result(..)) {
            Val::new(format!("std::move({tmp})"), ty)
        } else if raw {
            let code = self.checked_from_qt(tmp, &ty);
            Val::new(code, ty)
        } else {
            Val::new(tmp, ty)
        }
    }

    /// What `co_await` is given for one emission of a signal of `sender`.
    fn wait_for(&mut self, sender: &str, signal: &Signal, ty: &Ty) -> String {
        // The wait ends when one of the objects the function works on goes.
        let guard = if self.ctx.guarded { ", cute_guard" } else { "" };
        if !self.sym.is_interface(&signal.owner) {
            let class = self.use_type(&signal.owner);
            let reference = self.signal_ref(&signal.owner, &signal.name, &class);
            return format!("cute::wait({sender}, {reference}{guard})");
        }
        // Through an interface the object connects the slot itself. The copy
        // keeps an object that the value took over until it has emitted.
        let cpp = match ty {
            Ty::Unit => "void".to_string(),
            ty => self.cpp(ty),
        };
        let name = &signal.name;
        format!(
            "cute::emission<{cpp}>({sender}->cute_object(), [cute_s = {sender}](auto cute_slot) \
             {{ return cute_s->cute_on_{name}(cute_s->cute_object(), cute_slot); }}{guard})"
        )
    }

    /// The result of the task in `task`, or null when there is none.
    fn await_optional(&mut self, task: &str, ty: Ty) -> Val {
        let ty = match ty {
            Ty::Unit => Ty::Unit,
            ty if ty.non_null().is_some() => ty,
            ty => ty.optional(),
        };
        let mut out = String::new();
        if ty != Ty::Unit {
            out = self.fresh();
            let cpp = self.cpp(&ty);
            self.emit(format!("{cpp} {out}{{}};"));
        }
        let to = match out.is_empty() {
            true => String::new(),
            false => format!("{out} = "),
        };
        self.emit(format!("if ({task}) {{"));
        self.emit(format!("{to}co_await std::move(*{task});"));
        self.check_guard();
        self.emit("}");
        self.after_await();
        if ty.is_owner() || matches!(ty, Ty::Result(..)) {
            out = format!("std::move({out})");
        }
        Val::new(out, ty)
    }

    /// Whether a variable in scope runs code of the program when it ends.
    /// The object `code` as it leaves a body. A result that is a plain pointer
    /// (an `async fn`, a slot, an invokable, an override) is not checked by the
    /// caller, so what a `deinit` of a local can delete as the body ends is
    /// looked at again then. A closure checks its result where it is used.
    fn watched_return(&mut self, ty: &Ty, code: &str) -> String {
        let plain = self.ctx.is_async || !self.ctx.checked_ret;
        // A list that QML gets holds plain pointers, which the caller checks
        // as little as a single one.
        if self.ctx.raw_ret && matches!(ty, Ty::List(t) | Ty::Map(_, t) if t.object().is_some()) {
            if !self.ctx.in_closure && self.locals_run_code() {
                self.ctx.returning = true;
                return format!("cute_returning.keep_each({code})");
            }
            return code.to_string();
        }
        match ty.object().map(str::to_string) {
            Some(object) if plain && !self.ctx.in_closure && !ty.is_owner() && self.locals_run_code() => {
                self.ctx.returning = true;
                let class = self.use_type(&object);
                format!("cute_returning.keep(static_cast<{class} *>({code}))")
            }
            _ => code.to_string(),
        }
    }

    fn locals_run_code(&self) -> bool {
        let mut vars = self.scopes.iter().flat_map(|s| &s.vars);
        vars.any(|v| self.drop_runs_code(&v.ty, &mut HashSet::new()))
    }

    /// Whether a field of `owner` can be empty because an object that is being
    /// deleted let go of it: `owner` is an object, or a struct that an object
    /// holds, directly or in another struct.
    fn can_be_let_go(&self, owner: &str) -> bool {
        fn holds(sym: &Symbols, ty: &Ty, owner: &str, seen: &mut HashSet<String>) -> bool {
            match ty {
                Ty::Optional(t) => holds(sym, t, owner, seen),
                Ty::Struct(name) => {
                    let fields = sym.types.get(name).map(|t| &t.fields);
                    name == owner
                        || seen.insert(name.clone())
                            && fields.into_iter().flatten().any(|f| holds(sym, &f.ty, owner, seen))
                }
                _ => false,
            }
        }
        let Some(info) = self.sym.types.get(owner).filter(|t| !t.is_extern) else {
            return false;
        };
        match info.kind {
            TypeKind::Object => true,
            TypeKind::Struct => {
                let mut objects = self.sym.types.values().filter(|t| t.kind == TypeKind::Object);
                objects.any(|t| {
                    t.fields
                        .iter()
                        .any(|f| holds(self.sym, &f.ty, owner, &mut HashSet::new()))
                })
            }
            _ => false,
        }
    }

    fn check_guard(&mut self) {
        self.effects += 1;
        if self.ctx.guarded {
            self.emit(GUARD_CHECK);
        }
    }

    // ----- signals -----

    /// `obj.sig` or, inside an object, `sig`; lowers the sender.
    fn signal_operand(&mut self, e: &Expr) -> Option<(String, Rc<Signal>)> {
        match &e.kind {
            ExprKind::Ident(name, _) if !self.is_local(name) => {
                let owner = self.ctx.self_ty.clone()?;
                let signal = self.sym.signals_of(&owner, name).first().cloned()?;
                self.refs.push((e.span, signal.def));
                if let Some(job) = &mut self.job {
                    job.mark_ident(e.span, Mark::Safe);
                }
                Some((self.this().to_string(), signal))
            }
            ExprKind::Member {
                obj,
                name,
                optional: false,
            } => {
                if self.scope_path(obj).is_some() {
                    return None;
                }
                let mut ty = self.probe(obj);
                // A constrained `T` has the signals of its interfaces.
                let bound = self.bound_of(&ty, &name.text);
                if let Some(interface) = &bound {
                    ty = Ty::Interface(interface.clone());
                }
                let interface = match ty.non_null().as_ref().unwrap_or(&ty) {
                    Ty::Interface(n) => Some(n.clone()),
                    _ => None,
                };
                let owner = interface.clone().or_else(|| ty.object().map(str::to_string))?;
                let signal = self.sym.signals_of(&owner, &name.text).first().cloned()?;
                if self.sym.field_of(&owner, &name.text).is_some() {
                    return None;
                }
                let sender = self.expr(obj, None);
                let mut sender = self.require_non_null(sender, obj);
                if bound.is_some() {
                    sender.code = format!("cute::via({})", sender.code);
                }
                // The connection is made through the value, which is read twice.
                if interface.is_some() && !matches!(obj.kind, ExprKind::Ident(..)) {
                    self.spill(&mut sender);
                }
                self.refs.push((name.span, signal.def));
                if let Some(job) = &mut self.job {
                    job.mark_member(e.span, Mark::Safe);
                }
                let code = if matches!(sender.ty, Ty::Owned(_)) {
                    format!("{}.get()", sender.op())
                } else {
                    sender.code
                };
                Some((code, signal))
            }
            _ => None,
        }
    }

    /// Pointer to the signal member function, disambiguated when overloaded.
    pub fn signal_ref(&mut self, owner: &str, name: &str, class: &str) -> String {
        let overloads = self.sym.signals_of(owner, name);
        let is_extern = self.sym.types.get(owner).is_some_and(|t| t.is_extern);
        let cpp = if self.is_adapted_signal(owner, name) {
            crate::qml::signal_name(name)
        } else {
            member_name(name, is_extern)
        };
        let member = format!("&{class}::{cpp}");
        // Qt's own names are used as they are; only user names are escaped.
        // A method with the signal's name also makes `&C::name` ambiguous.
        if overloads.len() > 1 || self.sym.types.get(owner).is_some_and(|t| t.methods.contains_key(name)) {
            let params: Vec<String> = overloads
                .first()
                .map(|s| s.params.iter().map(|p| self.cpp(&p.ty)).collect())
                .unwrap_or_default();
            return format!("qOverload<{}>({member})", params.join(", "));
        }
        member
    }

    fn is_adapted_signal(&self, owner: &str, name: &str) -> bool {
        let key = (owner.to_string(), name.to_string());
        self.qml.is_some_and(|q| q.signals.contains_key(&key))
    }

    /// Lowers an `on` block to a `connect` call.
    pub fn handler(&mut self, h: &Handler) -> Option<String> {
        let operand = match &h.sender {
            None => Expr {
                kind: ExprKind::Ident(h.signal.text.clone(), Vec::new()),
                span: h.signal.span,
            },
            Some(sender) => Expr {
                span: sender.span.to(h.signal.span),
                kind: ExprKind::Member {
                    obj: Box::new(sender.clone()),
                    name: h.signal.clone(),
                    optional: false,
                },
            },
        };
        let Some((sender, signal)) = self.signal_operand(&operand) else {
            self.unknown_signal(h.sender.as_ref(), &h.signal);
            return None;
        };
        let params: Vec<(Name, Option<TypeRef>)> = h.args.iter().map(|a| (a.clone(), None)).collect();
        let body = Expr {
            span: h.body.span,
            kind: ExprKind::Block(h.body.clone()),
        };
        self.connect(
            &sender,
            h.sender.as_ref(),
            &signal,
            &params,
            &body,
            h.context.as_ref(),
            h.span,
        )
    }

    /// Lowers a handler on a tree child, whose C++ name is already known.
    pub fn child_handler(&mut self, h: &Handler, child: &str, class: &str) -> Option<String> {
        if let Some(sender) = &h.sender {
            self.error("a handler in a tree is for a signal of its own object", sender.span);
            return None;
        }
        let Some(signal) = self.sym.signals_of(class, &h.signal.text).first().cloned() else {
            self.error(format!("`{class}` has no signal `{}`", h.signal.text), h.signal.span);
            return None;
        };
        self.refs.push((h.signal.span, signal.def));
        let params: Vec<(Name, Option<TypeRef>)> = h.args.iter().map(|a| (a.clone(), None)).collect();
        let body = Expr {
            span: h.body.span,
            kind: ExprKind::Block(h.body.clone()),
        };
        self.connect(child, None, &signal, &params, &body, h.context.as_ref(), h.span)
    }

    fn unknown_signal(&mut self, sender: Option<&Expr>, name: &Name) {
        let owner = match sender {
            None => self.ctx.self_ty.clone(),
            Some(e) => {
                let val = self.expr(e, None);
                match val.ty.object() {
                    _ if val.ty == Ty::Error => return,
                    Some(o) => Some(o.to_string()),
                    None => Some(val.ty.to_string()),
                }
            }
        };
        let message = match owner {
            Some(o) => format!("`{o}` has no signal `{}`", name.text),
            None => format!("`on` needs a sender: `on object.{}`", name.text),
        };
        self.error(message, name.span);
    }

    #[allow(clippy::too_many_arguments)]
    fn connect(
        &mut self,
        sender: &str,
        sender_expr: Option<&Expr>,
        signal: &Rc<Signal>,
        params: &[(Name, Option<TypeRef>)],
        body: &Expr,
        context: Option<&Expr>,
        span: Span,
    ) -> Option<String> {
        if params.len() > signal.params.len() {
            self.error(
                format!(
                    "signal `{}` has {} parameters, but the handler takes {}",
                    signal.name,
                    signal.params.len(),
                    params.len()
                ),
                span,
            );
            return None;
        }
        let mut allowed = Vec::new();
        for e in [sender_expr, context].into_iter().flatten() {
            if let ExprKind::Ident(name, _) = &e.kind {
                if let Some(var) = self.var_mut(name) {
                    allowed.push(var.cname.clone());
                }
            }
        }
        let mut links = None;
        let own_destroyed = signal.name == "destroyed" && matches!(sender, "this" | SELF | "cute_self.get()");
        if own_destroyed && self.is_object_method() {
            self.error("`destroyed` is emitted after the fields are gone; use `deinit`", span);
        }
        let receiver = match context {
            Some(e) => {
                let val = self.expr(e, None);
                let val = self.require_non_null(val, e);
                if val.ty != Ty::Error && !val.ty.object().is_some_and(|o| self.sym.is_qobject(o)) {
                    self.error(format!("the context must be a QObject, found `{}`", val.ty), e.span);
                    return None;
                }
                let has_links = val
                    .ty
                    .object()
                    .is_some_and(|o| self.sym.types.get(o).is_some_and(|t| !t.is_extern));
                if has_links {
                    links = Some(format!("{}cute_links", val.dot()));
                }
                if matches!(val.ty, Ty::Owned(_)) {
                    format!("{}.get()", val.op())
                } else {
                    val.code
                }
            }
            None if self.self_is_qobject() => {
                links = Some(format!("{}->cute_links", self.this()));
                self.this().to_string()
            }
            None if self.sym.is_interface(&signal.owner) => format!("{sender}->cute_object()"),
            None => sender.to_string(),
        };
        let types: Vec<Ty> = signal.params.iter().map(|p| p.ty.clone()).collect();
        self.raw_handler = self.raw_signal(signal);
        let other = |e: &Expr| !matches!(e.kind, ExprKind::SelfExpr);
        let sends = self.self_is_qobject() && sender != "this" && sender != SELF;
        self.weak_handler = sends && context.is_some_and(other);
        let lambda = self.closure(params, body, Some(&types), Some(allowed), None);
        let connect = if self.sym.is_interface(&signal.owner) {
            // Qt lets a handler take fewer arguments; `std::function` does not.
            let code = if params.len() < types.len() {
                format!("cute::first_args<{}>({})", params.len(), lambda.code)
            } else {
                lambda.code
            };
            format!("{sender}->cute_on_{}({receiver}, {code})", signal.name)
        } else {
            let class = self.use_type(&signal.owner);
            let reference = self.signal_ref(&signal.owner, &signal.name, &class);
            let sender = self.watched_sender(sender, signal, &reference);
            let connect = self.connect_function(signal);
            format!("{connect}({sender}, {reference}, {receiver}, {})", lambda.code)
        };
        Some(match links {
            Some(links) => format!("{links}.add({connect})"),
            None => connect,
        })
    }

    /// The sender of a connection. A signal of Qt that sends items says
    /// nothing about who has them, so the first handler connected to it is
    /// preceded by one that ties each item to the sender, if the item says
    /// that it is in it, as a method that returns it would.
    pub(super) fn watched_sender(&self, sender: &str, signal: &Signal, reference: &str) -> String {
        let is_extern = self.sym.types.get(&signal.owner).is_some_and(|t| t.is_extern);
        if is_extern && signal.params.iter().any(|p| self.item_class(&p.ty).is_some()) {
            format!("cute::watch_sent(cute::pointer({sender}), {reference})")
        } else {
            sender.to_string()
        }
    }

    /// A handler may let go of the sender. A method of the program that emits a
    /// signal checks for that; what Qt does after one of its own signals does not.
    pub(super) fn connect_function(&self, signal: &Signal) -> &'static str {
        let is_extern = self.sym.types.get(&signal.owner).is_some_and(|t| t.is_extern);
        if is_extern && signal.name != "destroyed" {
            "cute::connect"
        } else {
            "QObject::connect"
        }
    }

    /// Whether `self` is a QObject: what Qt's connections and watches need.
    fn self_is_qobject(&self) -> bool {
        self.ctx.self_ty.as_ref().is_some_and(|t| self.sym.is_qobject(t))
    }

    fn is_object_method(&self) -> bool {
        self.ctx
            .self_ty
            .as_ref()
            .and_then(|t| self.sym.types.get(t))
            .is_some_and(|t| t.kind == TypeKind::Object)
    }

    // ----- calls -----

    fn call(&mut self, callee: &Expr, args: &[Arg], expected: Option<&Ty>, span: Span) -> Val {
        let outer = std::mem::replace(&mut self.call_at, span);
        let val = self.dispatch_call(callee, args, expected, span);
        self.call_at = outer;
        val
    }

    fn dispatch_call(&mut self, callee: &Expr, args: &[Arg], expected: Option<&Ty>, span: Span) -> Val {
        match &callee.kind {
            ExprKind::Ident(name, type_args) => self.call_name(name, type_args, args, expected, callee.span, span),
            ExprKind::Member { obj, name, optional } => {
                if name.text == "connect" {
                    if let Some((sender, signal)) = self.signal_operand(obj) {
                        return self.connect_call(obj, &sender, &signal, args, span);
                    }
                }
                if let ExprKind::Super = obj.kind {
                    return self.super_call(name, args, span);
                }
                if let Some(scope) = self.scope_path(obj) {
                    return self.scope_call(&scope, name, args, span);
                }
                if *optional {
                    let value = self.probe(obj).non_null().filter(is_value);
                    let class = value.and_then(|t| self.member_owner(&t).0);
                    if class.is_some_and(|c| self.sym.changes_receiver(&c, &name.text, args.len())) {
                        return self.optional_change(obj, name, args, span);
                    }
                    let recv = self.expr(obj, None);
                    if recv.ty == Ty::Error {
                        return recv;
                    }
                    return self.optional_method(recv, obj, name, args, span);
                }
                self.value_call(obj, name, args, span)
            }
            _ => {
                let val = self.expr(callee, None);
                self.call_value(val, args, callee)
            }
        }
    }

    fn single_arg<'b>(&mut self, name: &str, args: &'b [Arg], span: Span) -> Option<&'b Expr> {
        match args {
            [Arg { name: None, value }] => Some(value),
            _ => {
                self.error(format!("`{name}` takes one argument"), span);
                None
            }
        }
    }

    fn call_name(
        &mut self,
        name: &str,
        type_args: &[TypeRef],
        args: &[Arg],
        expected: Option<&Ty>,
        at: Span,
        span: Span,
    ) -> Val {
        let generic = self.sym.functions.get(name).is_some_and(|f| !f.generics.is_empty());
        let takes_types = !self.is_local(name) && (generic || self.sym.types.contains_key(name));
        if !type_args.is_empty() && !takes_types {
            for a in args {
                self.expr(&a.value, None);
            }
            return self.fail(
                format!("`{name}` takes no type arguments; put spaces around `<` to compare"),
                at,
            );
        }
        if self.is_local(name) {
            let Some(val) = self.lookup(name, at) else {
                return Val::error();
            };
            let callee = Expr {
                kind: ExprKind::Ident(name.to_string(), Vec::new()),
                span: at,
            };
            return self.call_value(val, args, &callee);
        }
        if let Some(owner) = self.ctx.self_ty.clone() {
            let methods = self.sym.methods_of(&owner, name);
            if !methods.is_empty() {
                let this = self.this();
                if self.deps.is_some() {
                    return self.untracked_call(name, at);
                }
                // The method hides the function; say so where only the
                // function would take these arguments.
                let fits = methods.iter().any(|m| m.takes(args.len()));
                if !fits && self.sym.functions.get(name).is_some_and(|f| f.takes(args.len())) {
                    let message = format!(
                        "`{owner}.{name}` does not take {} arguments, and it hides the function `{name}`; rename one of them",
                        args.len()
                    );
                    return self.fail(message, at);
                }
                if !self.ctx.type_params.is_empty() {
                    let types = self.ctx.type_params.iter().cloned().map(Ty::Param).collect();
                    self.record_use(Body::member(&owner, name), types, at);
                }
                return self.invoke(format!("{this}->"), &methods, name, args, &Ty::clone, at, span);
            }
            let signals = self.sym.signals_of(&owner, name);
            if !signals.is_empty() {
                let this = self.this();
                return self.emit_signal(format!("{this}->"), &signals, args, at);
            }
            if self
                .sym
                .field_of(&owner, name)
                .is_some_and(|f| f.ty.signature().is_some())
            {
                let callee = Expr {
                    kind: ExprKind::Ident(name.to_string(), Vec::new()),
                    span: at,
                };
                let val = self.expr(&callee, None);
                return self.call_value(val, args, &callee);
            }
        }
        if let Some(mut f) = self.sym.functions.get(name).cloned() {
            let mut chosen = None;
            if let Some(others) = self.sym.other_versions.get(name).filter(|_| f.is_extern) {
                let versions: Vec<_> = std::iter::once(f).chain(others.iter().cloned()).collect();
                let candidates: Vec<_> = versions.iter().map(|v| v.params.clone()).collect();
                let Some((index, vals)) = self.choose(&candidates, args, name, true, at) else {
                    return Val::error();
                };
                f = versions[index].clone();
                chosen = Some(vals);
            }
            if f.is_test && !self.ctx.may_assert {
                let why = if self.ctx.in_test {
                    "it cannot be called from a handler, because Qt cannot unwind through one"
                } else {
                    "only test code can call it"
                };
                self.error(format!("`{name}` is a test helper; {why}"), at);
            }
            self.refs.push((at, f.def));
            self.mark_call(crate::background::callee_mark(self.sym, &f, name));
            if !f.generics.is_empty() {
                return self.generic_call(name, &f, type_args, args, expected, at);
            }
            self.effects += 1;
            self.acts.calls.insert(name.to_string());
            let Some(vals) = chosen.or_else(|| self.arguments(&f.params, args, name, f.is_extern, at)) else {
                return Val::error();
            };
            self.after_call(name, at);
            self.may_take(&self.borrow.clone());
            self.returned_from(name, &f.ret, "");
            let code = if f.is_extern {
                self.headers.extend(f.header.clone());
                let call = format!("::{name}({})", join_codes(&vals));
                if f.view {
                    format!("cute::owned_text({call})")
                } else {
                    call
                }
            } else {
                format!("{}({})", self.function_ref(name), join_codes(&vals))
            };
            let (code, ret) = if f.is_async {
                (code, Ty::Task(Box::new(f.ret.clone())))
            } else if f.raw_return {
                (code, f.ret.clone())
            } else {
                (self.checked_result(code, &f.ret), f.ret.clone())
            };
            return Val::new(code, ret);
        }
        if self.sym.types.contains_key(name) {
            let val = self.construct(name, type_args, args, expected, at, span);
            self.after_call(name, at);
            return val;
        }
        self.builtin(name, args, expected, at, span)
    }

    fn builtin(&mut self, name: &str, args: &[Arg], expected: Option<&Ty>, at: Span, span: Span) -> Val {
        if matches!(
            name,
            "cancelled" | "print" | "abs" | "min" | "max" | "Int" | "Float" | "Ok" | "Err"
        ) {
            self.mark_call(Mark::Safe);
        }
        match name {
            "cancelled" => {
                if !args.is_empty() {
                    return self.fail("`cancelled` takes no arguments", span);
                }
                self.uses_jobs = true;
                Val::new("cute::cancelled()", Ty::Bool)
            }
            "print" => {
                let Some(arg) = self.single_arg(name, args, span) else {
                    return Val::error();
                };
                let val = self.expr_as(arg, &Ty::String);
                Val::new(format!("cute::print({})", val.code), Ty::Unit)
            }
            "sleep" => {
                let Some(arg) = self.single_arg(name, args, span) else {
                    return Val::error();
                };
                let val = self.expr_as(arg, &Ty::Int);
                self.uses_async = true;
                Val::new(format!("cute::sleep({})", val.code), Ty::Task(Box::new(Ty::Unit)))
            }
            "abs" => {
                let Some(arg) = self.single_arg(name, args, span) else {
                    return Val::error();
                };
                let val = self.expr(arg, None);
                let val = self.widen(val);
                match val.ty {
                    Ty::Int | Ty::Float | Ty::Error => Val::new(format!("cute::abs({})", val.code), val.ty),
                    t => self.fail(format!("`abs` needs a number, found `{t}`"), arg.span),
                }
            }
            "min" | "max" => {
                let [a, b] = args else {
                    return self.fail(format!("`{name}` takes two arguments"), span);
                };
                let vals = self.sequence(&[&a.value, &b.value], a.value.span, |s, _, e| {
                    let val = s.expr(e, None);
                    s.widen(val)
                });
                let ty = match (&vals[0].ty, &vals[1].ty) {
                    (Ty::Error, _) | (_, Ty::Error) => return Val::error(),
                    (Ty::Int, Ty::Int) => Ty::Int,
                    (Ty::Int | Ty::Float, Ty::Int | Ty::Float) => Ty::Float,
                    (Ty::String, Ty::String) => Ty::String,
                    (l @ Ty::Param(_), r) if l == r && self.ctx.owner.is_some() => {
                        let what = format!("`{name}`");
                        let why = format!("calls `{name}` on its values");
                        self.require(Kind::Comparable, l, span, &what, &why);
                        l.clone()
                    }
                    (l, r) => {
                        let message = format!("`{name}` does not work on `{l}` and `{r}`");
                        return self.fail(message, span);
                    }
                };
                let cpp = self.cpp(&ty);
                Val::new(format!("cute::{name}<{cpp}>({})", join_codes(&vals)), ty)
            }
            "Int" | "Float" => {
                let Some(arg) = self.single_arg(name, args, span) else {
                    return Val::error();
                };
                let val = self.expr(arg, None);
                let ty = if name == "Int" { Ty::Int } else { Ty::Float };
                match &val.ty {
                    Ty::Error => val,
                    t if t.is_int() || t.is_float() => {
                        let func = if t.is_float() && ty == Ty::Int {
                            "cute::truncate"
                        } else {
                            ""
                        };
                        let cpp = self.cpp(&ty);
                        let func = if func.is_empty() {
                            format!("static_cast<{cpp}>")
                        } else {
                            func.into()
                        };
                        Val::new(format!("{func}({})", val.code), ty)
                    }
                    Ty::QtEnum(_) if ty == Ty::Int => Val::new(format!("static_cast<qint64>({})", val.code), ty),
                    Ty::String => self.fail(format!("use `.to{name}()` to parse a `String`"), arg.span),
                    t => {
                        let message = format!("cannot convert `{t}` to `{name}`");
                        self.fail(message, arg.span)
                    }
                }
            }
            "Ok" | "Err" => {
                let expected = match expected.map(Ty::without_null) {
                    Some(Ty::Result(t, e)) => Some(((**t).clone(), (**e).clone())),
                    Some(Ty::Error) => None,
                    _ => {
                        for a in args {
                            self.expr(&a.value, None);
                        }
                        return self.fail(format!("the type of this `{name}` is not known here"), span);
                    }
                };
                let Some((ok, err)) = expected else {
                    return Val::error();
                };
                let part = if name == "Ok" { ok.clone() } else { err.clone() };
                let ty = Ty::Result(Box::new(ok), Box::new(err));
                let cpp = self.cpp(&ty);
                if part == Ty::Unit && args.is_empty() {
                    return Val::new(format!("{cpp}(cute::{name}{{std::monostate{{}}}})"), ty);
                }
                let Some(arg) = self.single_arg(name, args, span) else {
                    return Val::error();
                };
                let val = self.expr_as(arg, &part);
                Val::new(format!("{cpp}(cute::{name}{{{}}})", val.code), ty)
            }
            _ => {
                for a in args {
                    self.expr(&a.value, None);
                }
                if name == "assert" {
                    return self.fail(testing::ASSERT_PLACE, at);
                }
                if SIZED_INTS.iter().any(|(n, _)| *n == name) {
                    let message = format!(
                        "`{name}` is a type, not a function: an `Int` converts to `{name}` by itself where one is \
                         expected, as in `let x: {name} = value`"
                    );
                    return self.fail(message, at);
                }
                if name == "Float32" {
                    let message = "`Float32` is a type, not a function: a number converts to `Float32` by itself \
                                   where one is expected, as in `let x: Float32 = value`";
                    return self.fail(message, at);
                }
                self.fail(format!("undefined name `{name}`"), at)
            }
        }
    }

    fn untracked_call(&mut self, name: &str, span: Span) -> Val {
        self.fail(
            format!("a binding cannot call `{name}`: there is no signal for when its result changes"),
            span,
        )
    }

    fn emit_signal(&mut self, recv: String, signals: &[Rc<Signal>], args: &[Arg], at: Span) -> Val {
        self.acts.direct = true;
        if let Some(signal) = signals.first().filter(|s| self.sym.is_interface(&s.owner)) {
            let message = format!(
                "only the object that implements `{}` emits `{}`",
                signal.owner, signal.name
            );
            return self.fail(message, at);
        }
        let signal = signals
            .iter()
            .find(|s| s.params.len() == args.len())
            .unwrap_or(&signals[0])
            .clone();
        self.refs.push((at, signal.def));
        self.mark_call(match self.sym.types.get(&signal.owner) {
            Some(t) if t.is_extern && !t.background => Mark::Refused(format!(
                "emits `{}`, a signal of Qt that is not marked safe there",
                signal.name
            )),
            _ => Mark::Safe,
        });
        self.effects += 1;
        self.check_private(signal.is_private, &signal.owner, &signal.name, at);
        if signal.qt_only {
            return self.fail(format!("only Qt can emit `{}`", signal.name), at);
        }
        let is_extern = self.sym.types.get(&signal.owner).is_some_and(|t| t.is_extern);
        match self.arguments(&signal.params, args, &signal.name, is_extern, at) {
            Some(mut vals) => {
                if self.raw_signal(&signal) {
                    self.pass_raw(&mut vals, &signal.params);
                }
                // An adapted signal has a method that emits both of its forms.
                let (keyword, name) = if self.is_adapted_signal(&signal.owner, &signal.name) {
                    ("", crate::qml::emit_name(&signal.name))
                } else {
                    ("Q_EMIT ", member_name(&signal.name, is_extern))
                };
                Val::new(format!("{keyword}{recv}{name}({})", join_codes(&vals)), Ty::Unit)
            }
            None => Val::error(),
        }
    }

    /// Qt's signals, and in a program that runs QML all others too, pass plain
    /// pointers in containers.
    pub fn raw_signal(&self, signal: &Signal) -> bool {
        self.sym.uses_qml || self.sym.types.get(&signal.owner).is_some_and(|t| t.is_extern)
    }

    fn connect_call(&mut self, obj: &Expr, sender: &str, signal: &Rc<Signal>, args: &[Arg], span: Span) -> Val {
        // Delivery is direct between objects of one thread.
        self.mark_call(Mark::Safe);
        let Some(arg) = self.single_arg("connect", args, span) else {
            return Val::error();
        };
        let ExprKind::Closure(params, body) = &arg.kind else {
            return self.connect_value(sender, signal, arg, span);
        };
        let sender_expr = match &obj.kind {
            ExprKind::Member { obj, .. } => Some(&**obj),
            _ => None,
        };
        match self.connect(sender, sender_expr, signal, params, body, None, span) {
            Some(code) => Val::new(code, Ty::Struct("Connection".into())),
            None => Val::error(),
        }
    }

    fn super_call(&mut self, name: &Name, args: &[Arg], span: Span) -> Val {
        let base = self
            .ctx
            .self_ty
            .as_ref()
            .and_then(|t| self.sym.types.get(t))
            .and_then(|t| t.base.clone());
        let Some(base) = base else {
            return self.fail("`super` is only available inside an `object`", span);
        };
        if name.text == "init" {
            return self.super_init(&base, args, span);
        }
        let methods = self.sym.methods_of(&base, &name.text);
        if methods.is_empty() {
            let meant = self.sym.did_you_mean(&base, &name.text, true);
            return self.fail(format!("`{base}` has no method `{}`{meant}", name.text), name.span);
        }
        let this = self.this();
        let class = self.use_type(&base);
        self.invoke(
            format!("{this}->{class}::"),
            &methods,
            &name.text,
            args,
            &Ty::clone,
            name.span,
            span,
        )
    }

    /// `super.init(...)` becomes the base class initialiser of the constructor.
    fn super_init(&mut self, base: &str, args: &[Arg], span: Span) -> Val {
        if self.super_init_at != Some(span) {
            // One error is enough.
            self.base_args = Some(String::new());
            return self.fail("`super.init` must be the first statement of `init`", span);
        }
        // What the base does is part of creating the derived type.
        self.mark_call(Mark::Safe);
        let inits = self.inits_of(base);
        let mut candidates: Vec<Vec<ParamInfo>> = inits.iter().map(|i| i.params.clone()).collect();
        let Some(is_extern) = self.sym.types.get(base).map(|t| t.is_extern) else {
            // The declaration reports the unknown base.
            self.base_args = Some(String::new());
            return Val::error();
        };
        let this_uses = self.this_uses;
        // The parent goes to the base even when the call does not mention it.
        let mut args = args.to_vec();
        let takes_parent = candidates.iter().flatten().any(|p| p.parent);
        for param in candidates.iter_mut().flatten() {
            // Who owns the new object was decided where it is created.
            param.parent = false;
        }
        let given = args.iter().any(|a| {
            let is_parent = |e: &Expr| matches!(&e.kind, ExprKind::Ident(n, _) if n == "parent");
            is_parent(&a.value) || a.name.as_ref().is_some_and(|n| n.text == "parent")
        });
        if takes_parent && !given && self.is_local("parent") {
            let name = Name {
                text: "parent".into(),
                span,
            };
            args.push(Arg {
                value: Expr {
                    kind: ExprKind::Ident("parent".into(), Vec::new()),
                    span,
                },
                name: Some(name),
            });
        }
        let args = &args;
        let (setup, chosen) = self.capture(|s| s.choose(&candidates, args, "super.init", is_extern, span));
        let Some((index, mut vals)) = chosen else {
            return Val::error();
        };
        if is_extern {
            self.pass_raw(&mut vals, &inits[index].params);
        }
        if inits[index].argv {
            self.base_args = Some("cute::argc(), cute::argv()".into());
            return Val::new("", Ty::Unit);
        }
        if self.sym.is_command(base) {
            for (val, param) in vals.iter_mut().zip(&inits[index].params) {
                if param.parent {
                    val.code = held_by_parent(&val.code);
                }
            }
        }
        let args = join_codes(&vals);
        if !setup.is_empty() || self.this_uses != this_uses {
            let message = "arguments of `super.init` can only use parameters, in expressions without blocks";
            return self.fail(message, span);
        }
        // In the body of the constructor, where the object is one.
        for (val, param) in vals.iter().zip(&inits[index].params).filter(|(_, p)| p.uses) {
            let pointer = self.plain_pointer(&val.code, &param.ty);
            self.emit(format!("cute::uses(this, {pointer});"));
        }
        self.base_args = Some(args);
        Val::new("", Ty::Unit)
    }

    fn scope_call(&mut self, scope: &str, name: &Name, args: &[Arg], span: Span) -> Val {
        if let Some(info) = self.sym.enums.get(scope).filter(|e| !e.is_extern) {
            let Some(case) = info.cases.iter().find(|c| c.name == name.text).cloned() else {
                return self.fail(format!("`{scope}` has no case `{}`", name.text), name.span);
            };
            self.refs.push((name.span, case.def));
            self.mark_call(Mark::Scoped);
            let params: Vec<ParamInfo> = case
                .fields
                .iter()
                .map(|(name, ty)| ParamInfo {
                    name: name.clone(),
                    ty: ty.clone(),
                    default: None,
                    optional: false,
                    transfer: false,
                    releases: false,
                    parent: false,
                    by_ref: false,
                    only_called: false,
                    uses: false,
                    pass: Default::default(),
                })
                .collect();
            let plain = info.is_plain();
            let Some(vals) = self.arguments(&params, args, &name.text, false, name.span) else {
                return Val::error();
            };
            if plain {
                return self.fail(format!("`{}` has no values", name.text), span);
            }
            let cpp = self.use_enum(scope);
            let code = format!(
                "{cpp}{{{cpp}::{}{{{}}}}}",
                case_name(scope, &name.text),
                join_codes(&vals)
            );
            return Val::new(code, Ty::Enum(scope.to_string()));
        }
        // `Test` is the built-in one only where there are tests.
        if scope == "Test" && name.text == "spy" && self.sym.types.get(scope).is_some_and(|t| t.is_extern) {
            return self.spy_call(args, span);
        }
        // `QFileDevice.Permissions()` is the value with no flag set.
        let nested = format!("{scope}.{}", name.text);
        let flags_of = |e: &&EnumInfo| e.flags.as_deref() == Some(nested.as_str());
        if let Some((of, _)) = self.sym.enums.iter().find(|(_, e)| flags_of(e)) {
            if !args.is_empty() {
                return self.fail(
                    format!("`{nested}()` takes no arguments; combine flags with `|`"),
                    name.span,
                );
            }
            let ty = Ty::Flags(of.clone());
            self.mark_call(Mark::Safe);
            let cpp = self.cpp_local(&ty);
            return Val::new(format!("{cpp}()"), ty);
        }
        // `QTextEdit.ExtraSelection()` makes a value of a nested type.
        if self.sym.types.contains_key(&nested) {
            return self.construct(&nested, &[], args, None, name.span, span);
        }
        let methods: Vec<Rc<Method>> = self
            .sym
            .methods_of(scope, &name.text)
            .into_iter()
            .filter(|m| m.is_static)
            .collect();
        if methods.is_empty() {
            for a in args {
                self.expr(&a.value, None);
            }
            return self.fail(format!("`{scope}` has no static function `{}`", name.text), name.span);
        }
        let class = self.use_type(scope);
        // The type's name is not a value that is read.
        self.mark_call(Mark::Scoped);
        self.invoke(
            format!("{class}::"),
            &methods,
            &name.text,
            args,
            &Ty::clone,
            name.span,
            span,
        )
    }

    /// `obj.name(args)` where `obj` is a value.
    fn value_call(&mut self, obj: &Expr, name: &Name, args: &[Arg], span: Span) -> Val {
        if let Some(val) = self.collection_change(obj, name, args, span) {
            return val;
        }
        let before = self.checkpoint();
        let effects = self.effects;
        self.member_of_self = matches!(obj.kind, ExprKind::SelfExpr);
        let (setup, mut recv) = self.capture(|s| s.expr(obj, None));
        let ty = recv.ty.clone();
        if is_value(&ty) && !matches!(obj.kind, ExprKind::SelfExpr) {
            let (class, _) = self.member_owner(&ty);
            if class.is_some_and(|c| self.sym.changes_receiver(&c, &name.text, args.len())) {
                self.roll_back(before);
                return self.change_value(obj, name, args, span);
            }
        }
        self.buf.extend(setup);
        if recv.ty != Ty::Error && ends_optionally(obj) && recv.ty.non_null().is_some() {
            recv = self.receiver_non_null(recv, obj);
        }
        if recv.ty == Ty::Error {
            for a in args {
                if !matches!(a.value.kind, ExprKind::Closure(..)) {
                    self.expr(&a.value, None);
                }
            }
            return recv;
        }
        let mut recv = self.require_non_null(recv, obj);
        // The arguments may change or replace the value the method works on.
        let acts = self.effects != effects || args.iter().any(|a| may_have_effects(&a.value));
        let fixed = matches!(obj.kind, ExprKind::SelfExpr)
            || self
                .own_field(obj)
                .is_some_and(|f| f.in_tree || f.kind == FieldKind::Let);
        let is_owner = matches!(recv.ty, Ty::Owned(_)) && recv.field.is_none();
        // An interface value may have borrowed its object, whatever holds it.
        let is_any = matches!(recv.ty, Ty::Interface(_));
        let is_borrowed = recv.ty.object().is_some() && !is_owner || is_any;
        if acts && !args.is_empty() && (!fixed || is_any) {
            self.spill(&mut recv);
            // The receiver is checked after its arguments had their effect.
            self.hold_args = is_borrowed;
        }
        let since = self.replaced.len();
        let raw = self.borrows_raw(&recv.ty).then(|| self.borrow.clone());
        let own = self.replaces_of(&recv.ty, &name.text);
        let awaits = self.awaits;
        let unwaitable = self.unwaitable(&recv.ty);
        let val = self.method_call(recv, obj, name, args, span);
        self.keeper = None;
        self.hold_args = false;
        if unwaitable && awaits != self.awaits {
            self.held_over_await(obj.span);
        }
        if let Some(borrow) = raw.filter(|_| !own) {
            self.still_valid(&borrow, since, obj.span);
        }
        val
    }

    /// `a?.b(args)`. The arguments run after `a` was found not to be null, and
    /// may delete what it refers to or clear the field that holds it.
    fn optional_method(&mut self, mut recv: Val, obj: &Expr, name: &Name, args: &[Arg], span: Span) -> Val {
        let inner = recv.ty.non_null();
        let acts = inner.is_some() && args.iter().any(|a| may_have_effects(&a.value));
        // A copy refers to the same object, or keeps the same instance alive.
        let refers = inner.is_some_and(|t| matches!(t, Ty::Object(_) | Ty::Class(..) | Ty::Interface(_)))
            || matches!(&recv.ty, Ty::Owned(_));
        // For a nullable object: what reads it at the call, and stops there
        // if the arguments deleted it.
        let mut checked = None;
        if acts && refers {
            if let Ty::Owned(t) = recv.ty.clone() {
                recv = self.coerce(recv, &t, obj.span);
            }
            match recv.ty.non_null() {
                // Checked at the call: a nullable object would be read as a
                // pointer before the arguments run.
                Some(object @ Ty::Object(_)) if self.is_guarded(&recv.ty) => {
                    let (tmp, cpp) = (self.fresh(), self.cpp_local(&object.optional()));
                    self.emit(format!("{cpp} {tmp} = {};", recv.code));
                    checked = Some(format!("{tmp}.value()"));
                    recv.code = tmp;
                }
                _ => self.spill(&mut recv),
            }
        }
        // An element is read through a reference, which the arguments may
        // leave dangling by growing the list: the method gets a copy.
        let changed = recv.code.contains("cute::item(");
        if acts && !refers && !recv.lvalue && !changed && reads_reference(&recv.code) {
            self.spill(&mut recv);
        }
        // A value may be changed by the method, so it is reached again after
        // the arguments, and checked.
        let again = checked.or((acts && !refers && (recv.lvalue || changed)).then(|| {
            let what = self.null_message(obj, obj.span);
            format!("cute::unwrap({}, {what})", recv.code)
        }));
        let out = self.optional_chain(recv, obj, |s, mut inner| {
            if let Some(again) = again {
                inner.code = again;
            }
            s.hold_args = acts;
            s.method_call(inner, obj, name, args, span)
        });
        self.hold_args = false;
        out
    }

    /// Whether the method itself is what may replace fields.
    fn replaces_of(&self, ty: &Ty, method: &str) -> bool {
        let class = self.member_owner(ty).0.unwrap_or_default();
        self.sym.methods_of(&class, method).iter().any(|m| !m.is_extern)
    }

    fn method_call(&mut self, recv: Val, obj: &Expr, name: &Name, args: &[Arg], span: Span) -> Val {
        let recv = self.through_constraint(recv, &name.text);
        if recv.ty == Ty::Error {
            return recv;
        }
        if let Ty::Flags(flags) = &recv.ty {
            if name.text == "testFlag" {
                let flag = Ty::QtEnum(flags.clone());
                return self.test_flag(recv, flag, args, span);
            }
        }
        if matches!(recv.ty, Ty::Result(..)) && matches!(name.text.as_str(), "isOk" | "isErr") {
            if let Some(arg) = args.first() {
                return self.fail(format!("`{}` takes no arguments", name.text), arg.value.span);
            }
            self.mark_call(Mark::Safe);
            return Val::new(format!("{}{}()", recv.dot(), name.text), Ty::Bool);
        }
        if matches!(recv.ty, Ty::Job(_) | Ty::Stream(..) | Ty::Sink(_)) {
            return self.job_method(recv, name, args, span);
        }
        // Reading an owned list or map is reading a borrowed look at it.
        if recv.ty.owns_elements() {
            if !owned::reads(&name.text) {
                return self.fail(owned::unknown_change(&recv.ty, &name.text), name.span);
            }
            let view = recv.ty.view_of_owned().unwrap_or(Ty::Error);
            let recv = self.keep_temporary(recv);
            let recv = self.borrowed_view(recv, &view);
            return self.method_call(recv, obj, name, args, span);
        }
        if let Ty::List(elem) = &recv.ty {
            let compares = [
                "contains",
                "indexOf",
                "lastIndexOf",
                "startsWith",
                "endsWith",
                "removeAll",
                "removeOne",
            ];
            if compares.contains(&name.text.as_str()) {
                let what = format!("`{}`", name.text);
                let why = format!("calls `{}`", name.text);
                self.require(Kind::Equatable, elem, name.span, &what, &why);
            }
        }
        if matches!(name.text.as_str(), "map" | "filter" | "sorted") {
            self.elements = self.source_of(obj, &recv.ty);
        }
        // `x.keep(f)`, or `x.ops.append(f)` for a list, set or map in `x`.
        self.keeper = match &obj.kind {
            ExprKind::Member { obj: owner, .. } if matches!(recv.ty, Ty::List(_) | Ty::Set(_) | Ty::Map(..)) => {
                self.held_by(owner)
            }
            _ => self.held_by(obj),
        };
        if matches!(name.text.as_str(), "map" | "filter" | "sorted") {
            let variable = |a: &Arg| matches!(a.value.kind, ExprKind::Ident(..) | ExprKind::Member { .. });
            self.acts.direct |= args.iter().any(variable);
        }
        let collection = self.collection_call(&recv, name, args, span);
        self.elements = None;
        if let Some(val) = collection {
            self.mark_call(Mark::Safe);
            return val;
        }
        let (class, map) = self.member_owner(&recv.ty);
        let class = class.unwrap_or_default();
        let compares = matches!(
            name.text.as_str(),
            "contains" | "indexOf" | "lastIndexOf" | "removeAll" | "removeOne" | "count" | "startsWith" | "endsWith"
        );
        if let Ty::List(elem) = &recv.ty {
            if compares && !args.is_empty() && self.sym.carries_fn(elem) {
                let message = format!("values of `{elem}` cannot be compared");
                return self.fail(message, name.span);
            }
        }
        let is_reference = recv.ty.object().is_some() || matches!(recv.ty, Ty::Class(..));
        if is_value(&recv.ty)
            && !matches!(obj.kind, ExprKind::SelfExpr)
            && is_place(obj)
            && self.sym.changes_receiver(&class, &name.text, args.len())
            && self.local_root(obj).is_none()
        {
            self.acts.writes = true;
        }
        let grows = matches!(name.text.as_str(), "append" | "prepend" | "reserve");
        let methods = self.sym.methods_of(&class, &name.text);
        if methods.is_empty() {
            let signals = self.sym.signals_of(&class, &name.text);
            if !signals.is_empty() {
                return self.emit_signal(recv.dot(), &signals, args, name.span);
            }
            if self
                .sym
                .field_of(&class, &name.text)
                .is_some_and(|f| map(&f.ty).signature().is_some())
            {
                let callee = Expr {
                    kind: ExprKind::Member {
                        obj: Box::new(obj.clone()),
                        name: name.clone(),
                        optional: false,
                    },
                    span: obj.span.to(name.span),
                };
                let val = self.member_of(recv, obj, name, callee.span);
                return self.call_value(val, args, &callee);
            }
            let message = if name.text == "findChild" && self.sym.is_qobject(&class) {
                "`findChild` needs the class: `x.findChild<QPushButton>(\"name\")`".to_string()
            } else if self.sym.field_of(&class, &name.text).is_some() {
                format!("`{}` is a property, not a method", name.text)
            } else if let (Ty::Float | Ty::Float32, "toInt") = (&recv.ty, name.text.as_str()) {
                format!("`{}` has no method `toInt`; write `Int(x)`", recv.ty)
            } else {
                let meant = self.sym.did_you_mean(&class, &name.text, true);
                format!("`{}` has no method `{}`{meant}", recv.ty, name.text)
            };
            return self.fail(message, name.span);
        }
        if is_reference && self.deps.is_some() {
            return self.untracked_call(&name.text, name.span);
        }
        if let Ty::Class(n, types) = &recv.ty {
            if !types.is_empty() {
                self.record_use(Body::member(n, &name.text), types.clone(), name.span);
            }
        }
        let protected = methods.iter().all(|m| m.is_protected);
        if protected && !matches!(obj.kind, ExprKind::SelfExpr) {
            let message = format!("`{}` is protected; only `self` can call it", name.text);
            return self.fail(message, name.span);
        }
        // Transfer of the receiver: remember it when the new parent is `self`.
        if methods[0].transfer_self && matches!(args, [Arg { value, .. }] if matches!(value.kind, ExprKind::SelfExpr)) {
            if let ExprKind::Ident(root, _) = &obj.kind {
                if let Some(var) = self.var_mut(root) {
                    var.child_of_self = true;
                }
            }
        }
        if let (true, [arg], ExprKind::Ident(root, _)) = (methods[0].transfer_self, args, &obj.kind) {
            let parent = self.probe(&arg.value);
            let is_owned = self.var_mut(root).is_some_and(|v| matches!(v.ty, Ty::Owned(_)));
            if is_owned && (parent.object().is_some() && parent.non_null().is_none()) {
                // The new parent keeps it alive, so the name stays usable.
                let outer = std::mem::take(&mut self.borrow);
                self.capture(|s| s.expr(&arg.value, None));
                let depth = std::mem::replace(&mut self.borrow, outer).depth();
                let val = self.invoke(recv.dot(), &methods, &name.text, args, &*map, name.span, span);
                self.kept_by_receiver(root, depth);
                return val;
            }
        }
        // Removing what may run a `deinit` changes more than the container, also
        // one that is a field of `self` in a struct.
        let container = matches!(recv.ty, Ty::List(_) | Ty::Map(..) | Ty::Set(_));
        let drops = container
            && !methods.iter().all(|m| m.is_const)
            && !matches!(name.text.as_str(), "append" | "prepend" | "reserve")
            && self.drop_runs_code(&recv.ty, &mut HashSet::new());
        self.acts.direct |= drops;
        // The methods of Qt that would run it in the middle of their work.
        let held = match name.text.as_str() {
            "clear" => Some("cute::clear_held"),
            "remove" => Some("cute::remove_held"),
            "removeAll" => Some("cute::remove_all_held"),
            "removeOne" => Some("cute::remove_one_held"),
            _ => None,
        };
        let held = held
            .filter(|_| drops && self.local_root(obj).is_none_or(|root| root == "self"))
            .map(str::to_string);
        if let Some(func) = methods[0].call.clone().or(held) {
            let m = methods[0].clone();
            self.mark_call(crate::background::callee_mark(self.sym, &m, &name.text));
            self.effects += usize::from(!m.is_const || m.acts);
            // Removing from a list can drop what it held. A function that is
            // passed by name or in a variable is code from elsewhere.
            self.acts.direct |= !m.is_const && runs_on_drop(&recv.ty)
                || args.iter().any(|a| !matches!(a.value.kind, ExprKind::Closure(..)))
                    && m.params.iter().any(|p| p.ty.signature().is_some());
            let params: Vec<ParamInfo> = m.params.iter().map(|p| map_param(p, &*map)).collect();
            let Some(vals) = self.arguments(&params, args, &name.text, true, name.span) else {
                return Val::error();
            };
            self.keep_arguments(obj, args, m.is_const, grows, &recv.ty, span);
            let mut codes = vec![recv.code];
            codes.extend(vals.into_iter().map(|v| v.code));
            let mut code = format!("{func}({})", codes.join(", "));
            let ret = map(&m.ret);
            if m.ret.has_param() {
                code = self.element(code, &ret);
            }
            return self.read(Val::new(code, ret));
        }
        let receiver = self.own_receiver(&recv, obj, &name.text, args, &methods);
        let val = self.invoke(receiver.dot(), &methods, &name.text, args, &*map, name.span, span);
        if self.sym.owns(&recv.ty) {
            // The result may be something the receiver owns.
            let anchor = self.anchor(obj);
            self.borrow.add(&anchor);
        }
        self.keep_arguments(obj, args, methods.iter().all(|m| m.is_const), grows, &recv.ty, span);
        if recv.ty.holds_generic() {
            if let ExprKind::Ident(root, _) = &obj.kind {
                for a in args {
                    self.share_group(root, &a.value);
                }
            }
        }
        val
    }

    /// A container or generic class may hold on to the objects it was given.
    fn keep_arguments(&mut self, obj: &Expr, args: &[Arg], is_const: bool, grows: bool, ty: &Ty, span: Span) {
        let given = std::mem::take(&mut self.given);
        let container = matches!(ty, Ty::List(_) | Ty::Map(..) | Ty::Set(_) | Ty::Class(..));
        if container && !is_const && (ty.holds_object() || self.sym.carries_interface(ty)) {
            // Said of the argument, when that is what is wrong.
            let temporary = args.iter().find(|a| self.is_new_object(&a.value));
            match temporary.filter(|_| matches!(ty, Ty::Class(..)) && given.depth() == TEMPORARY) {
                Some(arg) => {
                    let message = format!(
                        "`{}` is deleted at the end of its statement, and `{}`, an instance of a class, may keep it: keep it in a `let` first",
                        expr_text(&arg.value),
                        expr_text(obj)
                    );
                    self.error(message, arg.value.span);
                }
                None => self.stored_in(obj, &given, span),
            }
        }
        if grows && !matches!(ty, Ty::Class(..)) {
            for a in args {
                self.kept_in(&a.value, obj);
            }
        }
        if !matches!(ty, Ty::Class(..)) && !is_const && !grows && self.sym.owns(ty) {
            if let Some(key) = self.storage_key(obj) {
                self.invalidate(&key, &expr_text(obj), None);
            }
        }
    }

    /// `map`, `filter`, `sorted` and `join`, which take closures or depend on
    /// the element type.
    fn collection_call(&mut self, recv: &Val, name: &Name, args: &[Arg], span: Span) -> Option<Val> {
        let elem = match &recv.ty {
            Ty::List(t) | Ty::Set(t) => (**t).clone(),
            Ty::Range => Ty::Int,
            _ => return None,
        };
        let is_list = matches!(recv.ty, Ty::List(_));
        // What a closure is given for an element.
        let read = as_read(&elem);
        let closure = |s: &mut Self, types: &[Ty], what: &str| {
            let arg = s.single_arg(what, args, span)?;
            let val = match &arg.kind {
                ExprKind::Closure(params, body) if params.len() == types.len() => {
                    s.closure(params, body, Some(types), None, None)
                }
                ExprKind::Closure(..) => {
                    s.error(
                        format!("`{what}` needs a closure with {} parameters", types.len()),
                        arg.span,
                    );
                    return None;
                }
                _ => match s.function_value(arg, Want::Elements(types)) {
                    Some(val) => val,
                    None => {
                        s.acts.direct = true;
                        s.expr(arg, None)
                    }
                },
            };
            match val.ty.clone() {
                Ty::Fn(sig) | Ty::LocalFn(sig) => Some((val.code, *sig.ret, arg.span)),
                Ty::Error => None,
                t => {
                    s.error(format!("`{what}` needs a closure, found `{t}`"), arg.span);
                    None
                }
            }
        };
        let val = match name.text.as_str() {
            "map" => match closure(self, &[read], "map") {
                Some((_, Ty::Unit, at)) => self.fail("the closure for `map` returns nothing", at),
                Some((code, Ty::Owned(t), at)) => self.map_owned(recv, code, *t, at),
                Some((_, Ty::LocalFn(_), at)) => self.fail("a list cannot hold closures", at),
                Some((code, ret, _)) => {
                    let element = self.cpp_element(&ret);
                    Val::new(
                        format!("cute::map<{element}>({}, {code})", recv.code),
                        Ty::List(Box::new(ret)),
                    )
                }
                None => Val::error(),
            },
            "filter" => match closure(self, std::slice::from_ref(&read), "filter") {
                Some((code, Ty::Bool, _)) => {
                    Val::new(format!("cute::filter({}, {code})", recv.code), Ty::List(Box::new(elem)))
                }
                Some((_, ret, at)) => self.fail(format!("the closure for `filter` returns `{ret}`, not `Bool`"), at),
                None => Val::error(),
            },
            "sorted" if is_list && args.is_empty() => match elem {
                Ty::Param(_) if self.ctx.owner.is_some() => {
                    self.require(Kind::Comparable, &elem, name.span, "`sorted`", "sorts its values");
                    Val::new(format!("cute::sorted({})", recv.code), recv.ty.clone())
                }
                Ty::Int | Ty::IntN(_) | Ty::Float | Ty::Float32 | Ty::String | Ty::Error => {
                    Val::new(format!("cute::sorted({})", recv.code), recv.ty.clone())
                }
                t => self.fail(format!("`{t}` has no order; use `sorted(|a, b| ...)`"), name.span),
            },
            "sorted" if is_list => match closure(self, &[read.clone(), read], "sorted") {
                Some((code, Ty::Bool, _)) => Val::new(format!("cute::sorted({}, {code})", recv.code), recv.ty.clone()),
                Some((_, ret, at)) => self.fail(format!("the closure for `sorted` returns `{ret}`, not `Bool`"), at),
                None => Val::error(),
            },
            // The elements of a weak list that are still there.
            "live" if is_list && matches!(read, Ty::Optional(ref t) if matches!(**t, Ty::Object(_))) => {
                if !args.is_empty() {
                    return Some(self.fail("`live` takes no arguments", name.span));
                }
                let object = read.non_null()?;
                Val::new(format!("cute::live({})", recv.code), Ty::List(Box::new(object)))
            }
            "join" if is_list => {
                if !matches!(elem, Ty::String | Ty::Error) {
                    return Some(self.fail(
                        format!("`join` needs a list of `String`, found `{}`", recv.ty),
                        name.span,
                    ));
                }
                let sep = match args {
                    [] => Val::new(EMPTY_TEXT, Ty::String),
                    _ => {
                        let arg = self.single_arg("join", args, span)?;
                        self.expr_as(arg, &Ty::String)
                    }
                };
                Val::new(format!("cute::join({}, {})", recv.code, sep.code), Ty::String)
            }
            _ => return None,
        };
        Some(val)
    }

    /// `recv.` for a call of `method`, made `const` for a `const` method of a
    /// Qt value: see `cute::read` in the runtime.
    fn read_receiver(&self, recv: String, method: &Method, ret: &Ty) -> String {
        // The methods of the built-in types go through functions that take
        // them `const`, or have no other overload.
        let value = !["String", "List", "Set", "Map", "Range"].contains(&&*method.owner)
            && self
                .sym
                .types
                .get(&method.owner)
                .is_some_and(|t| t.kind == TypeKind::Struct);
        let called = method.is_extern && method.is_const && !method.is_static && method.call.is_none();
        // An iterator that Qt hands out for changing: the binding spells the
        // type that only the non-`const` overload returns.
        let iterates = matches!(ret, Ty::Struct(name) if name.ends_with("terator"));
        match recv.strip_suffix('.') {
            Some(object) if called && value && iterates => match reads_reference(object) {
                true => format!("cute::writable({object})."),
                false => recv,
            },
            Some(object) if called && value => {
                let read = if method.view { "read_only" } else { "read" };
                format!("cute::{read}({object}).")
            }
            _ => recv,
        }
    }

    /// Picks an overload, converts the arguments and builds the call.
    #[allow(clippy::too_many_arguments)]
    fn invoke(
        &mut self,
        recv: String,
        methods: &[Rc<Method>],
        name: &str,
        args: &[Arg],
        map: &dyn Fn(&Ty) -> Ty,
        at: Span,
        _span: Span,
    ) -> Val {
        let candidates: Vec<Vec<ParamInfo>> = methods
            .iter()
            .map(|m| m.params.iter().map(|p| map_param(p, map)).collect())
            .collect();
        let is_extern = methods[0].is_extern;
        let Some((index, mut vals)) = self.choose(&candidates, args, name, is_extern, at) else {
            return Val::error();
        };
        let method = methods[index].clone();
        self.mark_call(crate::background::callee_mark(self.sym, &method, name));
        // The connection an omitted name stands for is nobody's own.
        if method.named_in_job && args.len() < method.params.len() {
            let shown = format!("{}.{name}", resolve::local(&method.owner));
            self.mark_call(Mark::Refused(format!(
                "calls `{shown}` without a connection name, which replaces the default connection"
            )));
        }
        if self.sym.starts_thread(&method) {
            self.refuse_thread(at);
        }
        if method.raw_lists {
            // The built-in containers, whose parameters are `T`, take checked ones.
            self.pass_raw(&mut vals, &method.params);
        }
        for (val, param) in vals.iter_mut().zip(&method.params).filter(|(_, p)| p.releases) {
            self.release(&mut val.code, &param.ty);
        }
        // Cute code, also when the method is Qt's and overridden.
        let cute = !method.is_extern || method.is_const && self.sym.const_overrides.contains(name);
        if cute {
            self.after_call(name, at);
            // Which body a call on a struct reaches is known.
            let owner = self.sym.types.get(&method.owner);
            self.acts.calls.insert(match owner {
                Some(t) if t.kind == TypeKind::Struct => format!("{}.{name}", method.owner),
                _ => name.to_string(),
            });
        } else {
            // A `const` method only reads, and a method of a value of Qt
            // reaches no object unless it is given a function.
            let value = self
                .sym
                .types
                .get(&method.owner)
                .is_some_and(|t| t.kind == TypeKind::Struct);
            let calls_back = method.params.iter().any(|p| p.ty.signature().is_some());
            self.acts.direct |= calls_back || !method.is_const && !value;
        }
        let takes = matches!(method.loan, Loan::Releases | Loan::ReleasesSelf | Loan::ReleasesAll);
        if method.loan == Loan::HandsBack && matches!(name, "removeItem" | "removeChild") {
            if let [Arg { value, .. }] = args {
                if let ExprKind::Ident(item, _) = &value.kind {
                    self.removes = Some((at, item.clone(), name.to_string()));
                }
            }
        }
        if cute || takes || method.ret_ownership != Ownership::Borrowed {
            self.may_take(&self.borrow.clone());
        }
        let mut released = method.params.iter().zip(args).filter(|(p, _)| p.releases);
        if released.any(|(_, a)| !self.is_new_object(&a.value)) {
            self.may_receive(&self.borrow.clone());
        }
        if cute || !method.is_const {
            self.effects += 1;
        }
        self.refs.push((at, method.def));
        self.check_private(method.is_private, &method.owner, name, at);
        if is_self(&recv) && !method.is_extern && self.ctx.in_init {
            let vars = self.scopes.iter().flat_map(|s| &s.vars);
            if let Some(field) = vars.into_iter().find(|v| v.state.unset).map(|v| v.name.clone()) {
                let field = field.trim_start_matches("self.");
                let hint = self.child_hint(field);
                let message = format!("`{name}` is called before `init` sets `{field}`{hint}");
                self.error(message, at);
            }
        }
        let key = (method.owner.clone(), name.to_string());
        let cpp = if method.is_async && self.sym.is_interface(&method.owner) {
            crate::emit::async_name(name)
        } else if self.qml.is_some_and(|q| q.methods.contains_key(&key)) {
            crate::qml::method_name(name)
        } else {
            member_name(name, method.is_extern)
        };
        let ret = map(&method.ret);
        let recv = self.read_receiver(recv, &method, &ret);
        // A static that `@call` sends to a function of the runtime.
        let mut code = match method.call.as_ref().filter(|_| method.is_static) {
            Some(function) => {
                self.headers.extend(method.header.clone());
                format!("{function}({})", join_codes(&vals))
            }
            None => self.extern_call(&recv, &cpp, &join_codes(&vals), &method, &ret),
        };
        // Qt's way up to what may be deleting this object.
        let up = ["parent", "parentWidget", "window", "nativeParentWidget"];
        if method.is_extern && up.contains(&name) && ret.object().is_some_and(|o| self.sym.is_qobject(o)) {
            let check = if ret.non_null().is_some() { "here" } else { "there" };
            code = format!("cute::{check}({code})");
        }
        if method.view {
            code = format!("cute::owned_text({code})");
        }
        if method.unconst {
            code = format!("cute::unconst({code})");
        }
        // `main` may already be running the loop, where `exec` returns at once.
        let application = ["QCoreApplication", "QGuiApplication", "QApplication"];
        if name == "exec" && method.is_extern && application.contains(&&*method.owner) && self.async_main() {
            self.uses_async = true;
            code = match recv.strip_suffix("->") {
                Some(object) => format!("(static_cast<void>({object}), cute::exec())"),
                None => "cute::exec()".into(),
            };
        }
        // Objects that come with the list go into an owned one, which takes
        // plain pointers.
        let owned_objects = method.ret_ownership != Ownership::Borrowed && ret.clone().owned_result().owns_elements();
        if method.raw_lists && !method.ret.has_param() && !method.is_async && !owned_objects {
            code = self.checked_from_qt(code, &ret);
        }
        if method.is_async {
            return Val::new(code, Ty::Task(Box::new(ret)));
        }
        if method.ret_ownership != Ownership::Borrowed {
            let deferred = if method.ret_ownership == Ownership::OwnedDeleteLater {
                ", true"
            } else {
                ""
            };
            // It may have belonged to QML; from here on C++ owns it.
            let qobject = ret.object().filter(|o| self.sym.uses_qml && self.sym.is_qobject(o));
            let mut code = match qobject.map(str::to_string) {
                Some(object) => {
                    self.uses_qml_runtime = true;
                    let class = self.use_type(&object);
                    format!("cute::reclaim<{class}>({code})")
                }
                None => code,
            };
            let ty = ret.owned_result();
            if let Some(object) = ty.owned_class().map(str::to_string) {
                let class = self.use_type(&object);
                if self.sym.uses_qml && self.sym.is_qobject(&object) {
                    self.uses_qml_runtime = true;
                    code = format!("cute::reclaim_all({code})");
                }
                return Val::new(format!("cute::own_all<{class}>({code})"), ty);
            }
            let cpp = self.cpp(&ty);
            return Val::new(format!("{cpp}({code}{deferred})"), ty);
        }
        if !method.is_extern {
            self.returned_from(
                name,
                &ret,
                recv.trim_end_matches("->")
                    .trim_start_matches("this")
                    .trim_start_matches(SELF)
                    .trim_start_matches("cute_self.get()"),
            );
        }
        let code = if method.ret.has_param() {
            // A generic method returns what `T` is.
            self.element(code, &ret)
        } else if method.raw_return {
            code
        } else {
            self.checked_result(code, &method.ret)
        };
        let val = Val::new(code, ret);
        self.read(val)
    }

    /// The class of an object that is not a QObject, also as a list's element.
    fn item_class(&self, ty: &Ty) -> Option<String> {
        let ty = match ty {
            Ty::List(element) => element,
            _ => ty,
        };
        let class = ty.object()?;
        (!self.sym.is_qobject(class)).then(|| class.to_string())
    }

    /// Records that a Qt call takes over the object or objects in `code`. An
    /// owner that is passed as it is releases; only a list can still hold some.
    fn take_over(&mut self, code: &mut String, ty: &Ty, borrowed: bool) {
        let (ty, list) = match ty.non_null().as_ref().unwrap_or(ty) {
            Ty::List(element) => ((**element).clone(), true),
            t => (t.clone(), false),
        };
        let Some(class) = ty.non_null().as_ref().unwrap_or(&ty).object().map(str::to_string) else {
            return;
        };
        // A command or a layout item cannot be asked who has it, so every call
        // that takes one is recorded.
        let kept = self
            .sym
            .ancestors(&class)
            .iter()
            .any(|a| a.name == "QUndoCommand" || a.name == "QLayoutItem")
            && !self.sym.is_qobject(&class);
        if borrowed || list || kept {
            let class = self.use_type(&class);
            *code = format!("cute::taken<{class}>({code})");
        }
    }

    /// Whether a Qt call that takes a value of this type moves items, which
    /// another owner's `clear()` then deletes.
    fn moves_items(&self, ty: &Ty) -> bool {
        let ty = ty.non_null().unwrap_or_else(|| ty.clone());
        let ty = match &ty {
            Ty::List(element) => element,
            _ => &ty,
        };
        let ty = ty.non_null().unwrap_or_else(|| ty.clone());
        ty.object().is_some_and(|class| {
            !self.sym.is_qobject(class) || self.sym.ancestors(class).iter().any(|a| a.name == "QGraphicsItem")
        })
    }

    /// Records that the item or items in `code` leave their owner.
    fn release(&mut self, code: &mut String, ty: &Ty) {
        if let Some(class) = self.item_class(ty) {
            let class = self.use_type(&class);
            *code = format!("cute::release<{class}>({code})");
        }
    }

    /// `recv->name(args)`, with what the bindings say about items: borrowed
    /// from the receiver, taken from it, or deleted by it. The lambdas evaluate
    /// the receiver once and before the arguments.
    fn extern_call(&mut self, recv: &str, name: &str, args: &str, method: &Method, ret: &Ty) -> String {
        let plain = format!("{recv}{name}({args})");
        let Some(receiver) = recv.strip_suffix("->") else {
            // Such as `load`, which gives the picture other data.
            let picture = recv.strip_suffix('.').filter(|_| !method.is_const && !method.is_static);
            return match picture.filter(|_| self.sym.is_picture(&Ty::Struct(method.owner.clone()))) {
                Some(picture) => format!(
                    "[&](auto &cute_r) -> decltype(auto) {{ const cute::Repainted cute_check(cute_r); \
                     return cute_r.{name}({args}); }}({picture})"
                ),
                None => plain,
            };
        };
        if method.owner == "QObject" && name == "deleteLater" {
            return format!("cute::delete_later(cute::pointer({receiver}))");
        }
        let around = |body: String| format!("[&](auto &&cute_r) {{ {body} }}({receiver})");
        // The only methods that keep what they are given take nothing else.
        if method.params.len() == 1 && method.params[0].uses {
            return format!(
                "[](auto &&cute_r, auto *cute_a) {{ return cute::uses_now(cute::pointer(cute_r), cute_a, \
                 [&] {{ return cute_r->{name}(cute_a); }}); }}({receiver}, {})",
                self.plain_pointer(args, &method.params[0].ty)
            );
        }
        let mut code = match method.loan {
            Loan::Lends | Loan::LendsKept if self.item_class(ret).is_some() => {
                let from = self.use_type(&method.owner);
                let kept = if method.loan == Loan::LendsKept { ", false" } else { "" };
                around(format!(
                    "return cute::lend<{from}{kept}>(cute::pointer(cute_r), cute_r->{name}({args}));"
                ))
            }
            Loan::ReleasesSelf => {
                let class = self.use_type(&method.owner);
                format!("cute::release<{class}>(cute::pointer({receiver}))->{name}({args})")
            }
            Loan::ReleasesAll => around(format!(
                "const cute::Releasing cute_releasing(cute::pointer(cute_r)); return cute_r->{name}({args});"
            )),
            Loan::Drops => {
                let call = format!(
                    "[](auto *cute_o, auto &&...cute_a) -> decltype(auto) {{ \
                     return cute_o->{name}(std::forward<decltype(cute_a)>(cute_a)...); }}"
                );
                let comma = if args.is_empty() { "" } else { ", " };
                around(format!(
                    "return cute::dropping<cute::drops::{name}>(cute::pointer(cute_r), {call}{comma}{args});"
                ))
            }
            Loan::HandsBack | Loan::HandsBackSelf => {
                let helper = match (method.owner.as_str(), method.name.as_str()) {
                    ("QGraphicsScene", _) => "remove_item",
                    ("QLayout", _) => "remove_layout_item",
                    ("QGraphicsItemGroup", _) => "remove_from_group",
                    ("QTreeWidgetItem", _) => "remove_child",
                    (_, "setGroup") => "set_group",
                    _ => "set_parent_item",
                };
                let receiver = match method.loan {
                    // The item moves, so the tie to whoever lent it goes.
                    Loan::HandsBackSelf => {
                        let class = self.use_type(&method.owner);
                        format!("cute::release<{class}>(cute::pointer(cute_r))")
                    }
                    _ => "cute::pointer(cute_r)".to_string(),
                };
                around(format!("return cute::{helper}({receiver}, {args});"))
            }
            Loan::Moves => {
                let helper = match method.name.as_str() {
                    "addToGroup" => "add_to_group",
                    _ => "create_item_group",
                };
                let call = format!("cute::{helper}(cute::pointer(cute_r), {args})");
                match method.name.as_str() {
                    "addToGroup" => around(format!("{call};")),
                    _ => {
                        let from = self.use_type(&method.owner);
                        around(format!("return cute::lend<{from}>(cute::pointer(cute_r), {call});"))
                    }
                }
            }
            Loan::Destroys => {
                let item = method
                    .params
                    .first()
                    .and_then(|p| p.ty.non_null().or(Some(p.ty.clone())));
                let class = item
                    .as_ref()
                    .and_then(Ty::object)
                    .map(|c| self.use_type(c))
                    .unwrap_or_default();
                around(format!(
                    "cute::check_not_painting(true); auto *cute_item = cute::taken<{class}>({args}); \
                     cute_r->{name}(cute_item); \
                     cute::Registry::instance().retire(cute_item);"
                ))
            }
            Loan::Clears => around(format!(
                "const cute::Clearing cute_clearing(cute::pointer(cute_r)); cute_r->{name}({args});"
            )),
            _ if args.contains("cute::moving(")
                && self.sym.ancestors(&method.owner).iter().any(|a| a.name == "QLayout") =>
            {
                let args = args.replace("cute::moving(", "cute::moving_into(cute::pointer(cute_r), ");
                around(format!("return cute_r->{name}({args});"))
            }
            _ if name == "removeSceneEventFilter" && method.owner == "QGraphicsItem" => {
                around(format!("cute::remove_filter(cute::pointer(cute_r), {args});"))
            }
            _ => plain,
        };
        let handed = matches!(method.loan, Loan::HandsBack | Loan::HandsBackSelf);
        if !handed && (method.loan == Loan::Releases || method.ret_ownership != Ownership::Borrowed) {
            self.release(&mut code, ret);
        }
        code
    }

    /// Converts the arguments of a call whose C++ signature has plain pointers.
    fn pass_raw(&mut self, vals: &mut [Val], params: &[ParamInfo]) {
        for (val, param) in vals.iter_mut().zip(params).filter(|(_, p)| !p.ty.has_param()) {
            val.code = self.plain_for_qt(std::mem::take(&mut val.code), &param.ty);
            // Qt overloads on the type of a pointer, which `nullptr` has none of.
            if val.code == "nullptr" {
                if let Some(Ty::Object(n)) = param.ty.non_null() {
                    val.code = format!("static_cast<{}*>(nullptr)", self.use_type(&n));
                }
            }
        }
    }

    /// `code`, a pointer or a checked reference to the object `ty` names, as
    /// a pointer.
    fn plain_pointer(&mut self, code: &str, ty: &Ty) -> String {
        match ty.non_null().as_ref().unwrap_or(ty).object() {
            Some(class) => format!("static_cast<{} *>({code})", self.use_type(class)),
            None => code.to_string(),
        }
    }

    /// Reads the plain pointer out of what a function of the module returns.
    fn checked_result(&mut self, code: String, ret: &Ty) -> String {
        match ret {
            _ if self.is_weak(ret) => format!("{code}.data()"),
            Ty::Object(n) => format!("static_cast<{}*>({code})", self.use_type(n)),
            _ => code,
        }
    }

    /// The result may be something that a field of the callee's object owns.
    fn returned_from(&mut self, name: &str, ret: &Ty, base: &str) {
        if !self.borrows_raw(ret) {
            // An object is checked at run time.
            return;
        }
        for field in self.sym.returns.get(name).cloned().unwrap_or_default() {
            self.borrow.add(&Borrow::field(&field, base));
        }
    }

    /// Which parameter each argument goes to, or why it does not fit.
    fn assign_args(params: &[ParamInfo], args: &[Arg], what: &str, span: Span) -> Result<Vec<usize>, Diagnostic> {
        let mut slots = Vec::new();
        for (i, arg) in args.iter().enumerate() {
            let index = match &arg.name {
                None if i >= params.len() => {
                    let n = params.len();
                    let plural = if n == 1 { "" } else { "s" };
                    let message = format!("`{what}` takes {n} argument{plural}, but {} were given", args.len());
                    return Err(Diagnostic::new(message, arg.value.span));
                }
                None if args[..i].iter().any(|a| a.name.is_some()) => {
                    return Err(Diagnostic::new("positional argument after a named one", arg.value.span));
                }
                None => i,
                Some(n) => match params.iter().position(|p| p.name == n.text) {
                    Some(index) => index,
                    None => {
                        let message = format!("`{what}` has no parameter `{}`", n.text);
                        return Err(Diagnostic::new(message, n.span));
                    }
                },
            };
            if slots.contains(&index) {
                let message = format!("`{}` is given twice", params[index].name);
                return Err(Diagnostic::new(message, arg.value.span));
            }
            slots.push(index);
        }
        match params
            .iter()
            .enumerate()
            .find(|(i, p)| !p.optional && !slots.contains(i))
        {
            Some((_, p)) if p.name.is_empty() => Err(Diagnostic::new(format!("missing argument for `{what}`"), span)),
            Some((_, p)) => Err(Diagnostic::new(
                format!("missing argument `{}` for `{what}`", p.name),
                span,
            )),
            None => Ok(slots),
        }
    }

    fn choose(
        &mut self,
        candidates: &[Vec<ParamInfo>],
        args: &[Arg],
        what: &str,
        is_extern: bool,
        span: Span,
    ) -> Option<(usize, Vec<Val>)> {
        let fitting: Vec<(usize, Vec<usize>)> = candidates
            .iter()
            .enumerate()
            .filter_map(|(i, params)| Some((i, Self::assign_args(params, args, what, span).ok()?)))
            .collect();
        match fitting.as_slice() {
            [] => {
                // Explain against the closest candidate.
                let closest = candidates
                    .iter()
                    .min_by_key(|params| params.len().abs_diff(args.len()))
                    .cloned()
                    .unwrap_or_default();
                self.arguments(&closest, args, what, is_extern, span);
                None
            }
            [(index, _)] => {
                let vals = self.arguments(&candidates[*index], args, what, is_extern, span)?;
                Some((*index, vals))
            }
            _ => {
                let receiver = std::mem::take(&mut self.borrow);
                let keeper = self.keeper.take();
                let vals = self.sequence(args, span, |s, i, a| {
                    let is_array = matches!(a.value.kind, ExprKind::Array(_));
                    let taken = fitting.iter().map(|(c, slots)| &candidates[*c][slots[i]]);
                    let list = taken
                        .filter(|p| is_array && p.transfer)
                        .find(|p| matches!(p.ty, Ty::List(_)));
                    s.gives_elements = list.is_some();
                    // A closure or function name needs a type to become one.
                    let names = matches!(
                        a.value.kind,
                        ExprKind::Closure(..) | ExprKind::Ident(..) | ExprKind::Member { .. }
                    );
                    let taken = fitting.iter().map(|(c, slots)| &candidates[*c][slots[i]]);
                    let function = taken
                        .filter(|p| names && p.ty.signature().is_some())
                        .map(|p| &p.ty)
                        .next();
                    // A new object is only taken over where an interface
                    // value is expected.
                    let taken = fitting.iter().map(|(c, slots)| &candidates[*c][slots[i]]);
                    let mut holders = taken.filter(|p| s.sym.carries_interface(&p.ty)).peekable();
                    let value = if holders.peek().is_some() {
                        let many = is_array || matches!(s.probe(&a.value), Ty::List(_));
                        holders
                            .find(|p| matches!(p.ty, Ty::List(_)) == many)
                            .filter(|_| is_array || !many)
                            .map(|p| &p.ty)
                    } else {
                        None
                    };
                    let mut taken = fitting.iter().map(|(c, slots)| &candidates[*c][slots[i]]);
                    if let Some(param) = taken.clone().next().filter(|_| taken.all(|p| p.pass.writes())) {
                        return s.out_argument(&a.value, param, what);
                    }
                    s.expr(&a.value, list.map(|p| &p.ty).or(function).or(value))
                });
                self.keeper = keeper;
                self.borrow = receiver;
                if vals.iter().any(|v| v.ty == Ty::Error) {
                    return None;
                }
                let best = fitting
                    .iter()
                    .filter_map(|(index, slots)| {
                        let params = &candidates[*index];
                        let costs = vals
                            .iter()
                            .zip(slots)
                            .map(|(v, s)| self.cost(&v.ty, &params[*s].ty, true));
                        let total: Option<u32> = costs.sum();
                        // Prefer the overload that leaves the fewest defaults.
                        Some((total?, params.len() - args.len(), *index, slots))
                    })
                    .min_by_key(|(cost, defaults, index, _)| (*cost, *defaults, *index));
                let Some((_, _, index, slots)) = best else {
                    let found: Vec<String> = vals.iter().map(|v| v.ty.to_string()).collect();
                    let list = found.join(", ");
                    match vals.iter().find(|v| v.ty.is_local_fn()) {
                        Some(v) => {
                            let message = self.cannot_keep(&v.code, &v.ty);
                            self.error(message, span);
                        }
                        None => self.error(format!("no version of `{what}` accepts ({list})"), span),
                    }
                    return None;
                };
                let vals = self.place_args(&candidates[index], args, vals, slots, what, is_extern, span)?;
                Some((index, vals))
            }
        }
    }

    fn arguments(
        &mut self,
        params: &[ParamInfo],
        args: &[Arg],
        what: &str,
        is_extern: bool,
        span: Span,
    ) -> Option<Vec<Val>> {
        let slots = match Self::assign_args(params, args, what, span) {
            Ok(slots) => slots,
            Err(diag) => {
                self.errors.push(diag);
                return None;
            }
        };
        let receiver = std::mem::take(&mut self.borrow);
        // Calls inside the arguments have receivers of their own.
        let keeper = self.keeper.take();
        let vals = self.sequence(args, span, |s, i, a| {
            let param = &params[slots[i]];
            if param.pass.writes() {
                return s.out_argument(&a.value, param, what);
            }
            s.gives_elements = param.transfer && matches!(a.value.kind, ExprKind::Array(_));
            // Qt takes a pointer to a value here, to change it.
            s.to_change = param.ty.object().is_some() && matches!(s.probe(&a.value), Ty::Struct(_));
            let val = s.expr(&a.value, Some(&param.ty));
            s.to_change = false;
            // A function that is called here, but was not written here: it may
            // do anything.
            s.acts.direct |= is_extern && param.ty.is_local_fn() && !matches!(a.value.kind, ExprKind::Closure(..));
            val
        });
        self.keeper = keeper;
        self.borrow = receiver;
        self.place_args(params, args, vals, &slots, what, is_extern, span)
    }

    /// The object of `name` got another owner, so the name stays usable.
    /// `place` now also holds the class instance that the variable `e` names.
    fn kept_in(&mut self, e: &Expr, place: &Expr) {
        let ExprKind::Ident(name, _) = &e.kind else { return };
        let Some(ty) = self.var_mut(name).map(|v| v.ty.clone()) else {
            return;
        };
        let source = self.source_of(place, &ty);
        if source.is_some() {
            self.set_source(name, source);
        }
    }

    fn kept_by_receiver(&mut self, name: &str, depth: usize) {
        let keeper = Borrow::of("", format!("`{name}`"), depth);
        if let Some(var) = self.var_mut(name) {
            var.state.borrow = keeper;
            var.state.kept = true;
        }
    }

    /// The variable that a function of Qt fills in.
    fn out_argument(&mut self, e: &Expr, param: &ParamInfo, what: &str) -> Val {
        let refused = format!("`{what}` fills in `{}`: pass a `var`", param.name);
        match self.target(e) {
            Some(Target::Place { code, ty, after }) if after.is_empty() => {
                if ty != param.ty {
                    let message = format!("`{what}` fills in a `{}`, but this variable is a `{ty}`", param.ty);
                    return self.fail(message, e.span);
                }
                Val::place(code, ty)
            }
            Some(_) => self.fail(refused, e.span),
            None => Val::error(),
        }
    }

    /// Orders converted arguments by parameter and fills in defaults.
    #[allow(clippy::too_many_arguments)]
    fn place_args(
        &mut self,
        params: &[ParamInfo],
        args: &[Arg],
        vals: Vec<Val>,
        slots: &[usize],
        what: &str,
        is_extern: bool,
        span: Span,
    ) -> Option<Vec<Val>> {
        let mut out: Vec<Option<Val>> = vec![None; params.len()];
        let mut failed = false;
        // `self.borrow` is what the receiver depends on. Arguments that are
        // given away do not count: from now on they belong to somebody else.
        let receiver = self.borrow.clone();
        let mut given = Borrow::default();
        let mut given_raw = Borrow::default();
        if let Some(keeper) = self.keeper.take() {
            for (val, slot) in vals.iter().zip(slots) {
                // An `async fn` has to mark what it only calls as `@stored`.
                let param = &params[*slot];
                if !param.ty.is_local_fn() && !param.only_called {
                    let place = format!("{what}(...)");
                    self.check_cycle(Some(&keeper), &val.strong, &place, span);
                }
            }
        }
        let mut anchors = Borrow::default();
        let vals = self.read_before_moves(params, vals, slots);
        for ((arg, val), slot) in args.iter().zip(vals).zip(slots) {
            let param = &params[*slot];
            if self.deps.is_some() && val.ty.object().is_some() {
                self.error("a binding cannot pass an object to a function", arg.value.span);
            }
            if param.parent && val.ty.non_null().is_some() {
                self.error("parent may be null, so ownership is unknown", arg.value.span);
                failed = true;
            }
            let mut val = val;
            if param.transfer && param.ty.object().is_none() {
                val = self.hand_over_list(&arg.value, val, what);
            }
            if param.transfer {
                self.check_still_owned(&arg.value, &val);
                if matches!(val.ty, Ty::Owned(_)) {
                    self.check_item_given(&arg.value, &val);
                }
            }
            let gives_away = param.ty.is_unique() || param.transfer && matches!(val.ty, Ty::Owned(_));
            if self.sym.owns(&val.ty) {
                anchors.add(&self.anchor(&arg.value));
            }
            if matches!(val.ty, Ty::LocalFn(_)) {
                self.after_closures(span);
            }
            if !gives_away {
                given.add(&val.borrow);
                if self.borrows_raw(&val.ty) {
                    given_raw.add(&val.borrow);
                }
            } else if param.transfer && val.lvalue {
                // The new parent keeps it alive, so the name stays usable.
                if let ExprKind::Ident(name, _) = &arg.value.kind {
                    self.kept_by_receiver(name, receiver.depth());
                }
            }
            let borrowed = !matches!(val.ty, Ty::Owned(_));
            // A refused variable has its message already.
            let refused = val.ty == Ty::Error;
            let null = matches!(arg.value.kind, ExprKind::Null);
            if param.pass == Pass::New && borrowed && !refused && !null {
                let message = format!("`{what}` keeps and deletes what it is given: pass a new object");
                self.error(message, arg.value.span);
            }
            let val = if param.transfer && matches!(val.ty, Ty::Owned(_)) {
                let ty = match &val.ty {
                    Ty::Owned(t) => (**t).clone(),
                    _ => Ty::Error,
                };
                let release = if param.pass == Pass::New {
                    "release_new"
                } else {
                    "release"
                };
                // Keep the reason for a mismatch: check against the object type.
                self.coerce(
                    Val::new(format!("{}.{release}()", val.op()), ty),
                    &param.ty,
                    arg.value.span,
                )
            } else if val.ty == param.ty && self.sym.is_move_only(&val.ty) {
                // The callee may empty the field whose value it was lent.
                let from_field = matches!(&arg.value.kind, ExprKind::Force(inner)
                    if !matches!(&inner.kind, ExprKind::Ident(name, _) if self.is_local(name)));
                if from_field {
                    let message = format!(
                        "a `{}` in an optional field cannot be passed on: the field may be emptied meanwhile",
                        val.ty
                    );
                    self.error(message, arg.value.span);
                }
                // Passed by reference: the caller keeps it.
                val
            } else {
                self.coerce(val, &param.ty, arg.value.span)
            };
            let mut val = val;
            // What is borrowed here may have an owner elsewhere, which has to
            // learn that Qt deletes the object from now on.
            if is_extern && param.transfer && !matches!(arg.value.kind, ExprKind::Null) && val.ty != Ty::Error {
                self.take_over(&mut val.code, &param.ty, borrowed);
                if self.moves_items(&param.ty) {
                    val.code = format!("cute::moving({})", val.code);
                }
            }
            failed |= val.ty == Ty::Error;
            if param.pass.writes() && !val.lvalue && !refused {
                self.fail(
                    format!("`{what}` fills in `{}`: pass a `var`", param.name),
                    arg.value.span,
                );
                failed = true;
            }
            val.code = match param.pass {
                Pass::Value | Pass::OutRef | Pass::New => val.code,
                Pass::CStr => format!("({}).toUtf8().constData()", val.code),
                Pass::Utf8 => format!("({}).toUtf8()", val.code),
                Pass::Format => format!("cute::number_format({})", val.code),
                Pass::Pointer => format!("cute::address({})", val.code),
                Pass::OrNull => format!("cute::or_null({})", val.code),
                Pass::Out => format!("&{}", val.code),
            };
            out[*slot] = Some(val);
        }
        // What the call writes must not be read before it: it has an effect.
        if slots.iter().any(|slot| params[*slot].pass.writes()) {
            self.effects += 1;
        }
        self.borrow.add(&given);
        self.borrow.add(&anchors);
        // A generic object among the arguments may keep the others.
        for arg in args {
            if let ExprKind::Ident(name, _) = &arg.value.kind {
                let ty = self.var_mut(name).map(|v| v.ty.clone());
                let keeps = ty.is_some_and(|t| {
                    matches!(t, Ty::Class(..)) && (t.holds_object() || self.sym.carries_interface(&t))
                });
                if keeps {
                    self.stored_in(&arg.value, &given, arg.value.span);
                }
            }
        }
        self.given = given;
        self.given_raw = given_raw;
        let last_given = out.iter().rposition(Option::is_some).map_or(0, |i| i + 1);
        let mut list = Vec::new();
        for (i, (val, param)) in out.into_iter().zip(params).enumerate() {
            match val {
                Some(v) => list.push(v),
                // C++ fills in trailing defaults of Qt functions.
                None if is_extern && i >= last_given => break,
                None => match &param.default {
                    Some(e) => list.push(self.default_value(e, &param.ty)),
                    None => {
                        let message = format!("`{what}` also needs `{}` when later arguments are given", param.name);
                        self.error(message, span);
                        failed = true;
                    }
                },
            }
        }
        if failed {
            None
        } else {
            Some(list)
        }
    }

    /// Defaults belong to the declaration, so they see no local names.
    pub fn default_value(&mut self, e: &Expr, ty: &Ty) -> Val {
        // It is part of the body that leaves the argument out.
        if let Some(job) = &mut self.job {
            job.defaults.push(e.clone());
        }
        let scopes = std::mem::take(&mut self.scopes);
        let ctx = std::mem::take(&mut self.ctx);
        let deps = self.deps.take();
        let val = self.expr_as(e, ty);
        self.scopes = scopes;
        self.ctx = ctx;
        self.deps = deps;
        val
    }

    // ----- construction -----

    /// The `init` signatures of a type; objects without one take a parent.
    pub fn inits_of(&self, name: &str) -> Vec<Rc<Init>> {
        let Some(info) = self.sym.types.get(name) else {
            return Vec::new();
        };
        if !info.inits.is_empty() || info.is_extern {
            return info.inits.clone();
        }
        let types = match info.kind {
            TypeKind::Object => self.implicit_parents(name),
            _ => Vec::new(),
        };
        let implicit = |params| {
            Rc::new(Init {
                params,
                implicit: false,
                argv: false,
                main: false,
            })
        };
        if types.is_empty() {
            return vec![implicit(Vec::new())];
        }
        let span = info.def;
        types
            .into_iter()
            .map(|ty| {
                implicit(vec![ParamInfo {
                    name: "parent".into(),
                    ty,
                    default: Some(Expr {
                        kind: ExprKind::Null,
                        span,
                    }),
                    optional: true,
                    transfer: false,
                    releases: false,
                    parent: true,
                    by_ref: false,
                    only_called: false,
                    uses: false,
                    pass: Default::default(),
                }])
            })
            .collect()
    }

    /// What an object without `init` takes as its parent: one type for each
    /// constructor of the base that needs nothing but a parent. A highlighter
    /// takes a `QObject` or a `QTextDocument`, and only the second attaches it.
    fn implicit_parents(&self, name: &str) -> Vec<Ty> {
        let base = self.sym.types.get(name).and_then(|t| t.base.as_deref());
        let mut out: Vec<Ty> = Vec::new();
        for init in base.map(|b| self.inits_of(b)).unwrap_or_default() {
            if !init.params.iter().all(|p| p.optional || p.parent) {
                continue;
            }
            // First, since the base gets it as its only argument: in
            // `QTimeLine(duration, parent)` it would be the duration.
            if let Some(p) = init.params.first().filter(|p| p.parent) {
                if !out.contains(&p.ty) {
                    out.push(p.ty.clone());
                }
            }
        }
        if out.is_empty() {
            out.extend(self.sym.parent_param_type(name));
        }
        out
    }

    fn construct(
        &mut self,
        name: &str,
        type_args: &[TypeRef],
        args: &[Arg],
        expected: Option<&Ty>,
        at: Span,
        span: Span,
    ) -> Val {
        let Some(info) = self.sym.types.get(name) else {
            return Val::error();
        };
        self.refs.push((at, info.def));
        if info.kind != TypeKind::Interface {
            let mark = crate::background::construction_mark(self.sym, name, info);
            self.mark_call(mark);
        }
        if info.kind != TypeKind::Struct {
            self.effects += 1;
            self.acts.direct = true;
        }
        match info.kind {
            TypeKind::Interface => {
                let message = format!("`{name}` is an interface: create a type that conforms to it");
                self.fail(message, at)
            }
            TypeKind::Struct if !info.is_extern => {
                let mut params = Vec::new();
                for f in &info.fields {
                    let default = f.default.clone();
                    params.push(ParamInfo {
                        name: f.name.clone(),
                        ty: f.ty.clone(),
                        optional: default.is_some(),
                        default,
                        transfer: false,
                        releases: false,
                        parent: false,
                        by_ref: false,
                        only_called: false,
                        uses: false,
                        pass: Default::default(),
                    });
                }
                let Some(mut vals) = self.arguments(&params, args, name, false, at) else {
                    return Val::error();
                };
                // A borrowed parameter is a wrapper around the pointer, and
                // C++ makes one conversion on the way into a `QPointer`, not two.
                for (val, param) in vals.iter_mut().zip(&params) {
                    if matches!(param.ty, Ty::Weak(_)) {
                        val.code = format!("{}({})", self.cpp(&param.ty), val.code);
                    }
                }
                let cpp = self.use_type(name);
                Val::new(format!("{cpp}{{{}}}", join_codes(&vals)), Ty::Struct(name.to_string()))
            }
            TypeKind::Struct => {
                let candidates: Vec<Vec<ParamInfo>> = info.inits.iter().map(|i| i.params.clone()).collect();
                if candidates.is_empty() {
                    let mut message = format!("`{name}` cannot be constructed");
                    if name == "Set" {
                        let element = type_args
                            .first()
                            .and_then(|t| self.sym.resolve(t, &self.ctx.type_params).ok());
                        let element = element.map_or_else(|| "T".to_string(), |t| t.to_string());
                        message = format!("`Set` cannot be constructed: write `var s: Set<{element}> = []`");
                    }
                    return self.fail(message, at);
                }
                // Qt's constructors from a number are ambiguous, so none is bound.
                if let ("QChar", [Arg { name: None, value }]) = (name, args) {
                    if self.probe(value).is_int() {
                        let message = "`QChar` is not made from one number: write `QChar(cell, row)`, as in \
                                       `QChar(233, 0)`, or use a string such as `\"\\u{E9}\"`";
                        return self.fail(message, at);
                    }
                }
                let Some((index, mut vals)) = self.choose(&candidates, args, name, true, at) else {
                    return Val::error();
                };
                self.pass_raw(&mut vals, &candidates[index]);
                if name == "String" && vals.is_empty() {
                    return Val::new(EMPTY_TEXT, Ty::String);
                }
                let cpp = self.use_type(name);
                // `String` is built in, although Qt's binding declares its constructors.
                let ty = match name {
                    "String" => Ty::String,
                    _ => Ty::Struct(name.to_string()),
                };
                Val::new(format!("{cpp}({})", join_codes(&vals)), ty)
            }
            TypeKind::Class => self.construct_class(name, type_args, args, expected, at),
            TypeKind::Object => self.construct_object(name, args, at, span),
        }
    }

    fn construct_class(
        &mut self,
        name: &str,
        type_args: &[TypeRef],
        args: &[Arg],
        expected: Option<&Ty>,
        at: Span,
    ) -> Val {
        let params = self.sym.types[name].type_params.clone();
        let init = self.inits_of(name).first().cloned();
        let Some(init) = init else { return Val::error() };
        let mut known: HashMap<String, Ty> = HashMap::new();
        if type_args.len() == params.len() {
            for (p, t) in params.iter().zip(type_args) {
                self.refer_to_params(t);
                let ty = self.sym.resolve(t, &self.ctx.type_params).unwrap_or_else(|d| {
                    self.errors.push(d);
                    Ty::Error
                });
                known.insert(p.clone(), ty);
            }
        } else if !type_args.is_empty() {
            return self.fail(format!("`{name}` takes {} type arguments", params.len()), at);
        } else if !params.is_empty() {
            let wanted = match expected {
                Some(Ty::Optional(t)) => Some(&**t),
                other => other,
            };
            if let Some(Ty::Class(n, list)) = wanted.filter(|t| matches!(t, Ty::Class(n, _) if n == name)) {
                debug_assert_eq!(n, name);
                known.extend(params.iter().cloned().zip(list.iter().cloned()));
            } else if let Ok(slots) = Self::assign_args(&init.params, args, name, at) {
                for (arg, slot) in args.iter().zip(slots) {
                    let found = match self.probe(&arg.value).widened() {
                        // A generic object refers to objects, it never owns them.
                        Ty::Owned(t) => *t,
                        t if t.owns_elements() => t.view_of_owned().unwrap_or(Ty::Error),
                        t => t,
                    };
                    unify(&init.params[slot].ty, &found, &mut known);
                }
            }
            if let Some(p) = params.iter().find(|p| !known.contains_key(*p)) {
                return self.fail(
                    format!("cannot infer `{p}`; write `{name}<...>(...)` with the type"),
                    at,
                );
            }
        }
        for (i, p) in params.iter().enumerate() {
            let arg = known[p].clone();
            if arg.is_owner() {
                return self.fail("a type argument cannot own objects", at);
            }
            if arg == Ty::Unit {
                return self.fail(format!("`{name}<Unit>` holds nothing"), at);
            }
            if self.sym.key_params(name).contains(&i) {
                if let Err(d) = self.sym.check_key(&arg, at) {
                    self.errors.push(d);
                    return Val::error();
                }
            }
        }
        let subst = known.clone();
        let map = move |t: &Ty| {
            t.map(&|t| match t {
                Ty::Param(p) => subst.get(p).cloned(),
                _ => None,
            })
        };
        let infos: Vec<ParamInfo> = init.params.iter().map(|p| map_param(p, &map)).collect();
        let Some(vals) = self.arguments(&infos, args, name, false, at) else {
            return Val::error();
        };
        let args: Vec<Ty> = params.iter().map(|p| known[p].clone()).collect();
        self.instances.push((name.to_string(), args.clone(), at));
        if !args.is_empty() {
            for member in ["init", "deinit"] {
                self.record_use(Body::member(name, member), args.clone(), at);
            }
        }
        let cpp = self.cpp_class(name, &args);
        Val::new(
            format!("std::make_shared<{cpp}>({})", join_codes(&vals)),
            Ty::Class(name.to_string(), args),
        )
    }

    /// Whether the generated `main` runs an `async fn main` on an application
    /// it creates itself. A test program has its own.
    fn async_main(&self) -> bool {
        self.sym.functions.get("main").is_some_and(|m| m.is_async) && !self.sym.testing
    }

    /// Using a Qt thread needs the mark `@unchecked`.
    pub fn refuse_thread(&mut self, span: Span) {
        if !self.ctx.unchecked {
            let message = unchecked_needed(&self.ctx.marker);
            self.error(message, span);
        }
    }

    fn construct_object(&mut self, name: &str, args: &[Arg], at: Span, span: Span) -> Val {
        if self.deps.is_some() {
            return self.fail("a binding cannot create objects", span);
        }
        let inits = self.inits_of(name);
        if inits.is_empty() || self.sym.types[name].is_abstract {
            return self.fail(format!("`{name}` is abstract and cannot be created"), at);
        }
        // Named arguments that no `init` knows are properties.
        let is_param = |n: &str| inits.iter().any(|i| i.params.iter().any(|p| p.name == n));
        let (for_init, props): (Vec<Arg>, Vec<Arg>) = args
            .iter()
            .cloned()
            .partition(|a| a.name.as_ref().is_none_or(|n| is_param(&n.text) || n.text == "parent"));
        if for_init
            .iter()
            .any(|a| a.name.as_ref().is_some_and(|n| !is_param(&n.text)))
        {
            return self.fail(format!("`{name}` has no `parent` parameter in its `init`"), at);
        }
        let candidates: Vec<Vec<ParamInfo>> = inits.iter().map(|i| i.params.clone()).collect();
        let is_extern = self.sym.types[name].is_extern;
        // Making an object of a marked class of one's own needs no mark.
        if is_extern && self.sym.is_qt_thread(name) {
            self.refuse_thread(at);
        }
        let Some((index, mut vals)) = self.choose(&candidates, &for_init, name, is_extern, at) else {
            return Val::error();
        };
        if !is_extern && self.async_main() && self.sym.ancestors(name).iter().any(|a| a.name == "QCoreApplication") {
            let message = format!(
                "`{name}` would be a second application object: a program with `async fn main` \
                 has one; construct `QApplication` or make `main` a plain `fn`"
            );
            return self.fail(message, at);
        }
        if is_extern {
            self.pass_raw(&mut vals, &candidates[index]);
        }
        let slots = Self::assign_args(&candidates[index], &for_init, name, at).unwrap_or_default();
        let parent = for_init
            .iter()
            .zip(slots)
            .find(|(_, slot)| candidates[index][*slot].parent)
            .map(|(arg, _)| &arg.value);
        let has_parent = parent.is_some_and(|p| !matches!(p.kind, ExprKind::Null));
        let child_of_self = parent.is_some_and(|p| matches!(p.kind, ExprKind::SelfExpr));
        let class = self.use_type(name);
        let mut used = Vec::new();
        for (val, param) in vals.iter_mut().zip(&candidates[index]).filter(|(_, p)| p.uses) {
            let tmp = self.fresh();
            let pointer = self.plain_pointer(&val.code, &param.ty);
            self.emit(format!("auto *{tmp} = {pointer};"));
            val.code = tmp.clone();
            used.push(tmp);
        }
        let argv = if inits[index].argv {
            // Qt wants the process's own argc and argv, which it may edit.
            for v in &vals {
                self.emit(format!("(void){};", v.op()));
            }
            "cute::argc(), cute::argv()".to_string()
        } else {
            join_codes(&vals)
        };
        let object = Ty::Object(name.to_string());
        let mut new = new_object(self.sym, name, &class, &argv);
        for tmp in &used {
            new = format!("cute::uses({new}, {tmp})");
        }
        let (code, ty) = if inits[index].argv && self.async_main() {
            self.uses_async = true;
            self.applications.insert(name.to_string());
            (format!("cute::application<{class}>()"), Ty::Owned(Box::new(object)))
        } else if has_parent {
            (new, object)
        } else {
            (format!("cute::own({new})"), Ty::Owned(Box::new(object)))
        };
        let mut val = Val::new(code, ty);
        if !props.is_empty() {
            let tmp = self.fresh();
            self.emit(format!("auto {tmp} = {};", val.code));
            for arg in &props {
                let Some(prop) = &arg.name else { continue };
                let Some(field) = self.sym.field_of(name, &prop.text) else {
                    self.error(format!("`{name}` has no property `{}`", prop.text), prop.span);
                    continue;
                };
                let Some(target) = self.field_target(format!("{tmp}->"), field.clone(), prop.span, false) else {
                    continue;
                };
                let value = self.expr_as(&arg.value, &field.ty);
                match target {
                    Target::Prop { recv, field } => {
                        let setter = field.setter.clone().unwrap_or_default();
                        let code = self.field_to_qt(value.code, &field);
                        self.emit(format!("{recv}{setter}({code});"));
                    }
                    Target::Place { code, .. } => self.emit(format!("{code} = {};", value.code)),
                    Target::Element { .. } => {}
                }
            }
            val.code = if has_parent { tmp } else { format!("std::move({tmp})") };
        }
        val.child_of_self = child_of_self;
        val
    }

    /// Fields a user type leaves without a value.
    fn has_no_zero(&self, field: &Field) -> bool {
        let ty = if field.ref_kind == RefKind::Owned {
            Ty::Owned(Box::new(field.ty.clone()))
        } else {
            field.ty.clone()
        };
        !has_zero(&ty) && ty != Ty::Error
    }
}

/// A checked pattern.
#[derive(Clone, Debug)]
enum Pat {
    Wild,
    Bind(Name),
    /// Compared with `==`; never makes a match exhaustive.
    Value(String),
    Case(String, Vec<Pat>),
    /// Sub-patterns of a value whose type is unknown.
    Unknown(Vec<Pat>),
    Invalid,
}

const NEVER_RUNS: &str = "this arm never runs: an earlier one matches the same values";

/// Whether every value that `later` matches is one that `earlier` matches.
fn covers(earlier: &Pat, later: &Pat) -> bool {
    match (earlier, later) {
        (Pat::Wild | Pat::Bind(_), _) => true,
        (Pat::Value(a), Pat::Value(b)) => a == b,
        (Pat::Case(a, xs), Pat::Case(b, ys)) => a == b && xs.iter().zip(ys).all(|(x, y)| covers(x, y)),
        _ => false,
    }
}

fn specialize(rows: &[Vec<Pat>], case: &str, arity: usize) -> Vec<Vec<Pat>> {
    rows.iter()
        .filter_map(|row| {
            let mut head = match &row[0] {
                Pat::Case(name, subs) if name == case => subs.clone(),
                Pat::Wild | Pat::Bind(_) => vec![Pat::Wild; arity],
                _ => return None,
            };
            head.extend_from_slice(&row[1..]);
            Some(head)
        })
        .collect()
}

fn show_case(name: &str, fields: &[String]) -> String {
    match (name, fields) {
        ("some", [only]) => only.clone(),
        (_, []) => name.to_string(),
        _ => format!("{name}({})", fields.join(", ")),
    }
}

/// A command that is given a parent command belongs to it, which Qt has no
/// way to say later: it is noted while the parent is passed to the base.
pub fn held_by_parent(parent: &str) -> String {
    format!("cute::held_by(static_cast<void *>(this), {parent})")
}

/// What follows the declaration of a picture that is a value.
pub fn painted(name: &str) -> String {
    format!("const cute::Painted<decltype({name})> cute_painted_{name}{{{name}}};")
}

/// The C++ expression that creates an object. One that is not a QObject is
/// created so that it records its deletion.
pub fn new_object(sym: &Symbols, name: &str, class: &str, arguments: &str) -> String {
    if sym.is_qobject(name) {
        format!("new {class}({arguments})")
    } else {
        format!("static_cast<{class} *>(new cute::tracked_t<{class}>({arguments}))")
    }
}

/// C++ struct for an enum case; it may not share the enum's own name.
pub fn case_name(enum_name: &str, case: &str) -> String {
    if case == enum_name {
        format!("{case}_")
    } else {
        cpp_name(case)
    }
}

fn member_name(name: &str, is_extern: bool) -> String {
    if is_extern {
        name.to_string()
    } else {
        cpp_name(name)
    }
}

fn join_codes(vals: &[Val]) -> String {
    let codes: Vec<&str> = vals.iter().map(|v| v.code.as_str()).collect();
    codes.join(", ")
}

fn map_param(p: &ParamInfo, map: &dyn Fn(&Ty) -> Ty) -> ParamInfo {
    ParamInfo {
        ty: map(&p.ty),
        ..p.clone()
    }
}

fn unify(pattern: &Ty, found: &Ty, known: &mut HashMap<String, Ty>) {
    match (pattern, found) {
        (Ty::Param(p), t) if !matches!(t, Ty::Error | Ty::Null | Ty::EmptyList | Ty::EmptyMap) => {
            // A class may keep what it is given.
            let t = t.map(&|t| match t {
                Ty::LocalFn(sig) => Some(Ty::Fn(sig.clone())),
                _ => None,
            });
            known.entry(p.clone()).or_insert(t);
        }
        (Ty::Fn(a) | Ty::LocalFn(a), Ty::Fn(b) | Ty::LocalFn(b)) => {
            for (x, y) in a.params.iter().zip(&b.params) {
                unify(x, y, known);
            }
            unify(&a.ret, &b.ret, known);
        }
        (Ty::List(a), Ty::List(b)) | (Ty::Set(a), Ty::Set(b)) | (Ty::Optional(a), Ty::Optional(b)) => {
            unify(a, b, known);
        }
        (Ty::Optional(a), b) => unify(a, b, known),
        (Ty::Map(a, b), Ty::Map(c, d)) | (Ty::Result(a, b), Ty::Result(c, d)) => {
            unify(a, c, known);
            unify(b, d, known);
        }
        (Ty::Class(a, xs), Ty::Class(b, ys)) if a == b => {
            for (x, y) in xs.iter().zip(ys) {
                unify(x, y, known);
            }
        }
        _ => {}
    }
}

/// `a?.b` or `a?.b()`, whose value is null when `a` is.
fn ends_optionally(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Member { optional, .. } => *optional,
        ExprKind::Call(callee, _) => ends_optionally(callee),
        _ => false,
    }
}

/// Short source-like text for messages.
pub fn expr_text(e: &Expr) -> String {
    match &e.kind {
        ExprKind::Ident(n, _) => n.clone(),
        ExprKind::SelfExpr => "self".into(),
        ExprKind::Member { obj, name, optional } => {
            format!("{}{}{}", expr_text(obj), if *optional { "?." } else { "." }, name.text)
        }
        ExprKind::Call(callee, _) => format!("{}()", expr_text(callee)),
        ExprKind::Index(obj, _) => format!("{}[...]", expr_text(obj)),
        ExprKind::Force(inner) => format!("{}!", expr_text(inner)),
        ExprKind::Cast(obj, _) => format!("{} as? ..", expr_text(obj)),
        _ => "this value".into(),
    }
}

/// An interface type, nullable or not.
fn is_interface(ty: &Ty) -> bool {
    matches!(ty.non_null().as_ref().unwrap_or(ty), Ty::Interface(_))
}

/// Whether the variable `name`, declared in `lines`, still exists at their end.
/// One of a closure does not: the closure is a single line of its statement.
fn in_scope(lines: &[String], name: &str) -> bool {
    let declares = |line: &String| {
        ["auto ", "auto &&"]
            .iter()
            .any(|k| line.starts_with(&format!("{k}{name} = ")))
    };
    let Some(at) = lines.iter().position(declares) else {
        return false;
    };
    let mut depth = 0;
    for line in &lines[at + 1..] {
        depth -= i32::from(line.starts_with('}'));
        if depth < 0 {
            return false;
        }
        depth += i32::from(line.ends_with('{'));
    }
    true
}

/// Why `inner!` does not apply to a value of type `ty`.
fn no_force(inner: &Expr, ty: &Ty) -> String {
    let what = expr_text(inner);
    match ty {
        Ty::Result(..) => {
            format!("`!` does not unwrap a `Result`: take `{what}` apart with `match`, or pass it on with `?`")
        }
        _ => format!("`{what}` is never null"),
    }
}
