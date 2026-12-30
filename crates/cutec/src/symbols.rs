//! Symbol tables for a whole module: the user's files plus the Qt bindings it
//! imports, in one representation.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::rc::Rc;

use crate::ast::*;
use crate::diag::{Diagnostic, SourceFile};
use crate::generics::Kind;
use crate::lower::{CONSTANTS, FUNCTIONS};
use crate::modules::{self, Context};
use crate::parser;
use crate::resolve;
use crate::types::{FnSig, Ty, SIZED_INTS};

mod constants;
mod interfaces;

/// Importable modules: name, binding file, modules it re-exports.
const MODULES: &[(&str, &str, &[&str])] = &[
    ("Qt.Core", "QtCore", &[]),
    ("Qt.Gui", "QtGui", &["Qt.Core"]),
    ("Qt.Widgets", "QtWidgets", &["Qt.Gui"]),
    ("Qt.Network", "QtNetwork", &["Qt.Core"]),
    ("Qt.Qml", "QtQml", &["Qt.Network"]),
    ("Qt.Quick", "QtQuick", &["Qt.Qml", "Qt.Gui"]),
    ("Qt.Sql", "QtSql", &["Qt.Core"]),
    ("Qt.Svg", "QtSvg", &["Qt.Gui"]),
    ("Qt.SvgWidgets", "QtSvgWidgets", &["Qt.Svg", "Qt.Widgets"]),
    ("Qt.PrintSupport", "QtPrintSupport", &["Qt.Widgets"]),
    ("Qt.Xml", "QtXml", &["Qt.Core"]),
    ("Qt.QuickControls2", "QtQuickControls2", &["Qt.Quick"]),
    ("Qt.QuickWidgets", "QtQuickWidgets", &["Qt.Quick", "Qt.Widgets"]),
    ("Qt.UiTools", "QtUiTools", &["Qt.Widgets"]),
    ("Qt.DBus", "QtDBus", &["Qt.Core"]),
    ("Qt.OpenGL", "QtOpenGL", &["Qt.Gui"]),
    ("Qt.OpenGLWidgets", "QtOpenGLWidgets", &["Qt.OpenGL", "Qt.Widgets"]),
    ("Qt.Help", "QtHelp", &["Qt.Widgets", "Qt.Sql"]),
];

fn unknown_module(name: &str) -> String {
    if name == "Qt" || name.starts_with("Qt.") {
        let modules: Vec<String> = MODULES.iter().map(|(m, ..)| format!("`{m}`")).collect();
        return format!("unknown Qt module `{name}`: the modules are {}", modules.join(", "));
    }
    format!("unknown module `{name}`; if it is one of yours, add its target to `USES`. Modules cannot import each other in a cycle")
}

/// Stands for "calls a function value" among the functions a body calls.
const VALUE_CALL: &str = "()";

/// Stands for code of a module that imports this one.
const OPEN: &str = "(open)";

/// Stands for the owned fields of that code, which have no names here: what an
/// overriding method returns may be one of them.
pub const FOREIGN_FIELD: &str = "(foreign)";

fn is_private_type(programs: &[&Program], name: &str) -> bool {
    let mut items = programs.iter().flat_map(|p| &p.items);
    items.any(|i| matches!(i, Item::Type(t) if t.is_private && t.name.text == name))
}

/// Built-in containers, conversions and helpers, written in binding syntax.
const PRELUDE: &str = "Cute";

#[derive(Clone, Debug)]
pub struct ParamInfo {
    pub name: String,
    pub ty: Ty,
    pub default: Option<Expr>,
    /// May be left out, even when the default has no Cute spelling.
    pub optional: bool,
    pub transfer: bool,
    /// An item passed here leaves whatever it was borrowed from.
    pub releases: bool,
    pub parent: bool,
    /// The new object, or the receiver, goes on using the argument, which Qt
    /// does not watch: it is not deleted before that object.
    pub uses: bool,
    /// Passed as `const T &` in C++; overrides must repeat it.
    pub by_ref: bool,
    /// A `@stored` parameter that the function only calls.
    pub only_called: bool,
    pub pass: Pass,
}

/// How a binding's parameter reaches C++, when not by value.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Pass {
    #[default]
    Value,
    /// `@cstr`: a `String` as `const char *`.
    CStr,
    /// `@utf8`: a `String` as the whole `QByteArray` of its UTF-8.
    Utf8,
    /// `@new`: a new object, not a borrowed one, since two that hold it would
    /// both delete it.
    New,
    /// `@format`: a `String` of one letter as the `char` of a number format.
    Format,
    /// `@nullable`: a `String?` or `QByteArray?` whose null Qt takes as its
    /// null text, which it treats unlike an empty one.
    OrNull,
    /// `@cptr`: the address of a value that is only read.
    Pointer,
    /// `@out`: the address of a variable that the function fills in.
    Out,
    /// `@outref`: a variable as a non-const reference.
    OutRef,
}

impl Pass {
    /// The argument has to be a variable.
    pub fn writes(self) -> bool {
        matches!(self, Pass::Out | Pass::OutRef)
    }

    fn of(attrs: &[Attr]) -> Pass {
        [
            ("cstr", Pass::CStr),
            ("utf8", Pass::Utf8),
            ("format", Pass::Format),
            ("new", Pass::New),
            ("cptr", Pass::Pointer),
            ("nullable", Pass::OrNull),
            ("out", Pass::Out),
            ("outref", Pass::OutRef),
        ]
        .into_iter()
        .find(|(name, _)| attr(attrs, name).is_some())
        .map_or(Pass::Value, |(_, pass)| pass)
    }
}

/// What an extern method does to the items, objects that are not QObjects,
/// that belong to its receiver.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Loan {
    None,
    /// `@lends`: the result goes when the receiver does, or on `clear()`.
    Lends,
    /// `@lends_kept`: the same, but `clear()` leaves the result alone.
    LendsKept,
    /// `@releases`: the result no longer belongs to the receiver.
    Releases,
    /// `@releases_self`: the receiver moves.
    ReleasesSelf,
    /// `@releases_all`: items leave in a way the result type does not show.
    ReleasesAll,
    /// `@clears`: deletes what `@lends` returned.
    Clears,
    /// `@drops`: deletes some of the items the receiver holds, such as a row.
    Drops,
    /// `@destroys`: deletes the item given as its one argument.
    Destroys,
    /// `@hands_back`: the argument is returned as `owned` when the call leaves
    /// it without an owner.
    HandsBack,
    /// `@hands_back_self`: the same for the receiver.
    HandsBackSelf,
    /// `@moves`: takes items that may be in another scene.
    Moves,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ownership {
    Borrowed,
    Owned,
    OwnedDeleteLater,
}

/// A type parameter of a function.
#[derive(Clone, Debug)]
pub struct Generic {
    pub name: String,
    pub constraints: Vec<Kind>,
    pub def: Span,
}

#[derive(Clone, Debug)]
pub struct Method {
    pub name: String,
    pub owner: String,
    pub is_extern: bool,
    /// Type parameters; only functions of the module have them.
    pub generics: Vec<Generic>,
    pub params: Vec<ParamInfo>,
    pub ret: Ty,
    pub ret_ownership: Ownership,
    pub is_async: bool,
    /// `test fn`.
    pub is_test: bool,
    pub is_invokable: bool,
    pub is_slot: bool,
    /// The C++ function returns an object as a plain pointer. Otherwise it
    /// returns a checked one, which also notices an object that a local of the
    /// function takes with it.
    pub raw_return: bool,
    /// Containers in the C++ signature hold plain pointers: Qt, or QML, or a
    /// method of Qt that this one overrides.
    pub raw_lists: bool,
    pub is_static: bool,
    pub is_const: bool,
    /// The binding's word on jobs: `@background` or `@main`. Without either
    /// the type's mark decides.
    pub job: Option<bool>,
    /// `@named_in_job`: a job may only call it with every argument written.
    pub named_in_job: bool,
    /// Changes something other than its receiver.
    pub acts: bool,
    pub is_virtual: bool,
    pub is_pure: bool,
    pub is_protected: bool,
    pub is_private: bool,
    pub transfer_self: bool,
    pub tree_child: bool,
    pub loan: Loan,
    /// C++ function called with the receiver as first argument.
    pub call: Option<String>,
    /// The result is a view or `const char *`, copied at once.
    pub view: bool,
    /// The C++ result is a pointer to const.
    pub unconst: bool,
    /// `@const_cast`: Qt passes its object parameters as pointers to const.
    pub const_cast: bool,
    /// The header of a free function of Qt.
    pub header: Option<String>,
    pub def: Span,
}

impl Method {
    /// Whether a call with `args` arguments fills the parameters.
    pub fn takes(&self, args: usize) -> bool {
        args <= self.params.len() && self.params[args..].iter().all(|p| p.default.is_some() || p.optional)
    }
}

#[derive(Clone, Debug)]
pub struct Field {
    pub name: String,
    pub owner: String,
    pub kind: FieldKind,
    /// For `child` and `owned` fields `ty` is the plain object type.
    pub ref_kind: RefKind,
    pub ty: Ty,
    pub getter: String,
    pub setter: Option<String>,
    pub notify: Option<String>,
    pub is_private: bool,
    /// Created by `as name` in a tree.
    pub in_tree: bool,
    /// `[child T]` or `[K: child T]`: the elements have the object as parent.
    pub child_elements: bool,
    pub default: Option<Expr>,
    pub def: Span,
}

#[derive(Clone, Debug)]
pub struct Signal {
    pub name: String,
    pub owner: String,
    pub params: Vec<ParamInfo>,
    pub is_private: bool,
    /// Qt reserves the right to emit it (`QTimer::timeout`).
    pub qt_only: bool,
    pub def: Span,
}

#[derive(Clone, Debug)]
pub struct Init {
    pub params: Vec<ParamInfo>,
    /// Usable as an implicit conversion, like `QVariant("x")`.
    pub implicit: bool,
    /// Takes `argc, argv` in C++.
    pub argv: bool,
    /// `@main` in a binding: not for a job, although the type is.
    pub main: bool,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Ops {
    pub eq: bool,
    pub hash: bool,
    pub ordered: bool,
    pub add: bool,
    pub sub: bool,
    /// `@move_only`: Qt deprecates or forbids copying it.
    pub move_only: bool,
}

#[derive(Clone, Debug)]
pub struct TypeInfo {
    pub name: String,
    pub cpp_name: String,
    pub kind: TypeKind,
    pub is_extern: bool,
    pub header: Option<String>,
    pub type_params: Vec<String>,
    pub base: Option<String>,
    /// The interfaces this type declares that it conforms to.
    pub interfaces: Vec<String>,
    /// Further C++ bases: `QWidget` is a `QPaintDevice` too.
    pub also: Vec<String>,
    /// Bindings only: cannot be created directly.
    pub is_abstract: bool,
    /// `@sealed`: no constructor that a subclass could call.
    pub is_sealed: bool,
    /// `@subclass`: a program may derive from it although it is not a QObject,
    /// because who deletes its objects is written down.
    pub subclass: bool,
    /// Bindings: a job may create it and call its non-static methods.
    pub background: bool,
    /// Bindings: a copy may be handed to another thread.
    pub sendable: bool,
    /// Pure virtual methods that have no Cute spelling.
    pub unmapped_pure: Vec<String>,
    /// Pure virtual methods this class overrides privately.
    pub implements: Vec<String>,
    pub fields: Vec<Rc<Field>>,
    pub methods: HashMap<String, Vec<Rc<Method>>>,
    pub signals: HashMap<String, Vec<Rc<Signal>>>,
    pub inits: Vec<Rc<Init>>,
    /// C++ operators of a bound value type; user structs compare by field.
    pub ops: Ops,
    pub def: Span,
}

impl TypeInfo {
    /// What a second declaration of a type of the bindings says of it: the
    /// prelude adds methods to a generated type and leaves the rest to it.
    fn extend(&mut self, t: &TypeDecl) {
        self.header = self.header.take().or_else(|| attr_value(&t.attrs, "cpp", "header"));
        self.background |= attr(&t.attrs, "background").is_some();
        self.sendable |= attr(&t.attrs, "sendable").is_some();
        self.is_abstract |= attr(&t.attrs, "abstract").is_some();
        self.is_sealed |= attr(&t.attrs, "sealed").is_some();
        self.subclass |= attr(&t.attrs, "subclass").is_some();
        self.ops.eq |= attr(&t.attrs, "eq").is_some();
        self.ops.hash |= attr(&t.attrs, "hash").is_some();
        self.ops.ordered |= attr(&t.attrs, "ordered").is_some();
        self.ops.add |= attr(&t.attrs, "add").is_some();
        self.ops.sub |= attr(&t.attrs, "sub").is_some();
        self.ops.move_only |= attr(&t.attrs, "move_only").is_some();
        self.also.extend(attr_values(&t.attrs, "also"));
    }
}

#[derive(Debug)]
pub struct ConstInfo {
    pub name: String,
    pub ty: Ty,
    pub def: Span,
}

#[derive(Clone, Debug)]
pub struct Case {
    pub name: String,
    pub fields: Vec<(String, Ty)>,
    pub def: Span,
}

#[derive(Clone, Debug)]
pub struct EnumInfo {
    pub name: String,
    pub is_extern: bool,
    pub header: Option<String>,
    pub scoped: bool,
    /// Name of the matching `QFlags` type.
    pub flags: Option<String>,
    pub cases: Vec<Case>,
    pub def: Span,
}

impl EnumInfo {
    /// No case has a payload.
    pub fn is_plain(&self) -> bool {
        self.cases.iter().all(|c| c.fields.is_empty())
    }
}

/// What `check_copies` does with a type written in a declaration: the
/// parameters it may name, and what would hold the value.
type Refuse<'a> = dyn FnMut(&Symbols, &TypeRef, &[Name], &str) + 'a;

#[derive(Default)]
pub struct Symbols {
    pub files: Vec<SourceFile>,
    /// The module being checked and the others it uses.
    pub ctx: Context,
    /// The program runs QML: a `@qml` object, or an import of a module with it.
    pub uses_qml: bool,
    /// The program is compiled for its tests: without `fn main`, and with
    /// methods that a test can override.
    pub testing: bool,
    pub types: HashMap<String, TypeInfo>,
    pub enums: HashMap<String, EnumInfo>,
    /// `QFlags` type name to enum name.
    pub flags: HashMap<String, String>,
    /// `(scope, case)` to enum name, for `Qt.AlignLeft`.
    constants: HashMap<(String, String), String>,
    /// Every first half of a key in `constants`.
    scopes: HashSet<String>,
    pub functions: HashMap<String, Rc<Method>>,
    /// The other versions of a function of Qt that takes several types.
    pub other_versions: HashMap<String, Vec<Rc<Method>>>,
    /// The constants of the module, `let name: T = value`.
    pub consts: HashMap<String, Rc<ConstInfo>>,
    /// The names of the `const` methods of Qt that are overridden.
    pub const_overrides: HashSet<String>,
    /// Methods of interfaces that have a body, as `(interface, method)`.
    pub defaults: HashSet<(String, String)>,
    /// Names that mean something else inside some class: nested Qt types and
    /// members of the module's own types.
    hidden: HashSet<String>,
    /// Classes that own objects, directly or through another class.
    owning: HashSet<String>,
    /// Classes that are not QObjects but are a base of one (`QLayoutItem`).
    qobject_bases: HashSet<String>,
    /// Functions of the module, by name, and the fields that calling them may
    /// replace or give away.
    pub replaces: HashMap<String, HashSet<String>>,
    /// Owned fields that the result of a function may come from.
    pub returns: HashMap<String, HashSet<String>>,
    /// Fields that calling a function value may replace: what any closure or
    /// function used as a value in the module replaces.
    pub value_effects: Vec<String>,
    /// Classes of which Qt hands out objects that it created itself, and
    /// their base classes.
    qt_made: HashSet<String>,
    /// Functions with an `owned` parameter.
    takers: HashSet<String>,
    /// All members are declared, so `is_hashable` can look at them.
    complete: bool,
    /// Key types met before that.
    keys: std::cell::RefCell<Vec<(Ty, Span)>>,
    /// Stored types with a generic class whose argument is an object. Whether
    /// they hold one is known once every class has its fields.
    stored: Vec<(Ty, Diagnostic)>,
    only_called: HashSet<Span>,
    pub errors: Vec<Diagnostic>,
}

pub fn attr<'a>(attrs: &'a [Attr], name: &str) -> Option<&'a Attr> {
    attrs.iter().find(|a| a.name == name)
}

fn attr_value(attrs: &[Attr], name: &str, label: &str) -> Option<String> {
    let attr = attr(attrs, name)?;
    attr.args.iter().find(|(l, _)| l == label).map(|(_, v)| v.clone())
}

/// First arguments of every `@name(...)` in the list.
fn attr_values(attrs: &[Attr], name: &str) -> Vec<String> {
    let named = attrs.iter().filter(|a| a.name == name);
    named.filter_map(|a| a.args.first()).map(|(_, v)| v.clone()).collect()
}

/// Whether a value of type `ty` holds one that `is` accepts. `stored` lists the
/// type parameters, by class and position, that a generic class keeps.
fn keeps(ty: &Ty, stored: &HashSet<(String, usize)>, is: &dyn Fn(&Ty) -> bool) -> bool {
    let holds = |t: &Ty| keeps(t, stored, is);
    is(ty)
        || match ty {
            Ty::List(t) | Ty::Set(t) | Ty::Optional(t) | Ty::Owned(t) => holds(t),
            Ty::Map(k, v) | Ty::Result(k, v) => holds(k) || holds(v),
            Ty::Class(n, args) => args
                .iter()
                .enumerate()
                .any(|(i, a)| stored.contains(&(n.clone(), i)) && holds(a)),
            _ => false,
        }
}

/// The C++ spelling of a canonical name, from anywhere: `::Models::Item`.
pub fn qualified_cpp(name: &str) -> String {
    match name.split_once('.') {
        Some((module, rest)) => format!("::{module}::{}", cpp_name(rest)),
        None => cpp_name(name),
    }
}

/// The C++ name a declaration has where it is declared.
pub fn decl_name(name: &str) -> String {
    cpp_name(resolve::local(name))
}

pub fn capitalize(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        Some(first) => first.to_ascii_uppercase().to_string() + chars.as_str(),
        None => String::new(),
    }
}

/// The closest of `names` to `word`: one that differs in case only, adds a
/// short ending (`trim`, `trimmed`), or is a typing mistake away.
fn nearest<'a>(word: &str, names: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    let allowed = (word.len() / 4).max(1);
    let score = |name: &str| {
        if name.eq_ignore_ascii_case(word) {
            return Some(0);
        }
        if word.len() < 3 {
            return None;
        }
        let distance = edit_distance(word, name);
        let longer = name.len().saturating_sub(word.len());
        (distance <= allowed || name.starts_with(word) && longer <= 3).then_some(distance)
    };
    names
        .filter_map(|name| score(name).map(|score| (score, name)))
        .min()
        .map(|(_, name)| name)
}

/// Letters to add, remove, replace or swap to turn `a` into `b`.
fn edit_distance(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut rows = vec![vec![0; b.len() + 1]; a.len() + 1];
    for (i, row) in rows.iter_mut().enumerate() {
        row[0] = i;
    }
    rows[0] = (0..=b.len()).collect();
    for i in 1..=a.len() {
        for j in 1..=b.len() {
            let replaced = rows[i - 1][j - 1] + usize::from(a[i - 1] != b[j - 1]);
            let mut best = replaced.min(rows[i - 1][j] + 1).min(rows[i][j - 1] + 1);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                best = best.min(rows[i - 2][j - 2] + 1);
            }
            rows[i][j] = best;
        }
    }
    rows[a.len()][b.len()]
}

/// C++ keywords and macros a Cute name could collide with.
pub fn cpp_name(name: &str) -> String {
    const RESERVED: &[&str] = &[
        "alignas",
        "alignof",
        "and",
        "asm",
        "auto",
        "bool",
        "case",
        "catch",
        "char",
        "char8_t",
        "char16_t",
        "char32_t",
        "compl",
        "concept",
        "const",
        "consteval",
        "constexpr",
        "constinit",
        "const_cast",
        "co_await",
        "co_return",
        "co_yield",
        "decltype",
        "default",
        "delete",
        "do",
        "double",
        "dynamic_cast",
        "emit",
        "explicit",
        "export",
        "final",
        "float",
        "foreach",
        "forever",
        "friend",
        "goto",
        "inline",
        "int",
        "long",
        "mutable",
        "namespace",
        "new",
        "noexcept",
        "not",
        "nullptr",
        "operator",
        "or",
        "private",
        "protected",
        "public",
        "register",
        "reinterpret_cast",
        "requires",
        "short",
        "signals",
        "signed",
        "sizeof",
        "slots",
        "static",
        "static_assert",
        "static_cast",
        "switch",
        "template",
        "this",
        "thread_local",
        "throw",
        "try",
        "typedef",
        "typeid",
        "typename",
        "union",
        "unsigned",
        "using",
        "virtual",
        "void",
        "volatile",
        "wchar_t",
        "xor",
        "main",
        "stdin",
        "stdout",
        "stderr",
        "errno",
        "NULL",
        "assert",
        "unix",
        "linux",
        "std",
        "cute",
        "bitand",
        "bitor",
        "not_eq",
        "and_eq",
        "or_eq",
        "xor_eq",
        "EOF",
        "BUFSIZ",
        "RAND_MAX",
        "EXIT_SUCCESS",
        "EXIT_FAILURE",
        "SEEK_SET",
        "SEEK_CUR",
        "SEEK_END",
        "INT_MAX",
        "INT_MIN",
        "M_PI",
        "M_E",
    ];
    if RESERVED.contains(&name) {
        format!("{name}_")
    } else {
        name.to_string()
    }
}

impl Symbols {
    /// Builds the tables for `programs`, whose sources are `files[..n]`.
    pub fn build(
        files: Vec<SourceFile>,
        programs: &mut [Program],
        bindings_dir: &Path,
        ctx: Context,
    ) -> Result<Symbols, String> {
        let mut sym = Symbols {
            files,
            ctx,
            ..Symbols::default()
        };
        let deps = sym.ctx.deps.clone();
        let mut externs = vec![sym.load_binding(bindings_dir, PRELUDE)?];
        let mut wanted = vec!["Qt.Core".to_string()];
        let used = modules::qt_imports(&deps);
        wanted.extend(sym.ctx.also.iter().cloned());
        for import in used.iter().chain(programs.iter().flat_map(|p| &p.imports)) {
            if MODULES.iter().any(|(name, ..)| *name == import.text) {
                wanted.push(import.text.clone());
            } else if !sym.ctx.direct.contains(&import.text) && sym.ctx.test_of.as_ref() != Some(&import.text) {
                sym.errors
                    .push(Diagnostic::new(unknown_module(&import.text), import.span));
            }
        }
        let tests = sym.files.iter().any(|f| f.is_test);
        if tests {
            externs.push(sym.load_binding(bindings_dir, "Test")?);
        }
        let mut loaded = HashSet::new();
        while let Some(module) = wanted.pop() {
            let Some((name, file, deps)) = MODULES.iter().find(|(name, ..)| *name == module) else {
                continue;
            };
            if loaded.insert(*name) {
                externs.push(sym.load_binding(bindings_dir, file)?);
                wanted.extend(deps.iter().map(|d| d.to_string()));
            }
        }
        externs.push(sym.load_binding(bindings_dir, "QtCoreExtra")?);
        if tests && loaded.contains("Qt.Widgets") {
            externs.push(sym.load_binding(bindings_dir, "TestWidgets")?);
        }
        if tests && loaded.contains("Qt.Quick") {
            externs.push(sym.load_binding(bindings_dir, "TestQml")?);
        }
        if sym.ctx.has_modules() {
            let scope = resolve::Scope {
                module: sym.ctx.module.as_deref(),
                direct: &sym.ctx.direct,
                test_of: sym.ctx.test_of.as_deref(),
                deps: deps.iter().map(|d| (d.name.as_str(), d.programs.as_slice())).collect(),
            };
            let errors = resolve::resolve(&scope, programs, &externs);
            sym.errors.extend(errors);
        }
        for program in programs.iter().chain(&externs) {
            sym.declare_names(program);
        }
        sym.take_imported();
        // Also what the modules used wrote: a name may be passed on into one.
        let all: Vec<&Program> = deps.iter().flat_map(|d| &d.programs).chain(programs.iter()).collect();
        sym.only_called = crate::callbacks::only_called(&all, sym.ctx.open());
        for program in programs.iter().chain(&externs) {
            sym.declare_members(program);
        }
        sym.complete = true;
        for (ty, span) in sym.keys.take() {
            if let Err(d) = sym.check_key(&ty, span) {
                sym.errors.push(d);
            }
        }
        sym.split_bases(programs);
        sym.check_stored();
        sym.check_hierarchy();
        sym.conform();
        sym.find_hidden(programs);
        sym.find_owning();
        sym.find_qobject_bases();
        sym.find_qt_made();
        sym.check_moc_types();
        sym.find_const_overrides();
        sym.find_replaced(&all);
        sym.check_public(programs);
        sym.check_marks(programs);
        sym.check_copies(programs);
        Ok(sym)
    }

    /// Whether a declaration is part of what is being compiled, not of a
    /// module that is used or of the bindings.
    pub fn is_own(&self, def: Span) -> bool {
        self.ctx.own.contains(&def.file)
    }

    /// The module that declares `name`, when it is another one.
    pub fn module_of(&self, name: &str) -> Option<&str> {
        let def = self.def_of(name)?;
        let found = self.ctx.deps.iter().find(|d| d.own.contains(&def.file));
        found.map(|d| d.name.as_str())
    }

    pub fn def_of(&self, name: &str) -> Option<Span> {
        let of_type = self.types.get(name).filter(|t| !t.is_extern).map(|t| t.def);
        of_type
            .or_else(|| self.enums.get(name).filter(|e| !e.is_extern).map(|e| e.def))
            .or_else(|| self.functions.get(name).filter(|f| !f.is_extern).map(|f| f.def))
            .or_else(|| self.consts.get(name).map(|c| c.def))
    }

    /// Whether `name` is private to a module that is used, so that no message
    /// here may say it.
    pub fn private_elsewhere(&self, name: &str) -> bool {
        let mut items = self.ctx.deps.iter().flat_map(|d| &d.programs).flat_map(|p| &p.items);
        items.any(|i| match i {
            Item::Fn(f) => f.is_private && f.name.text == name,
            Item::Type(t) => t.is_private && t.name.text == name,
            Item::Const(c) => c.is_private && c.name.text == name,
            _ => false,
        })
    }

    /// The module that file `index` is part of.
    pub fn file_module(&self, index: usize) -> Option<&str> {
        if self.ctx.own.contains(&index) {
            return self.ctx.module.as_deref();
        }
        let found = self.ctx.deps.iter().find(|d| d.own.contains(&index));
        found.map(|d| d.name.as_str())
    }

    /// The name of the files generated from file `index`, without the ending:
    /// `item`, or `Models.item` in a named module.
    pub fn output_stem(&self, index: usize) -> String {
        let path = std::path::Path::new(&self.files[index].path);
        let mut stem = path
            .file_stem()
            .map_or_else(|| "main".into(), |s| s.to_string_lossy().into_owned());
        // CMake's automoc and autouic read an include of `ui_*`, `moc_*` or
        // `qrc_*` as their own. `_cute_stem` in `CuteConfig.cmake` agrees.
        if ["ui_", "moc_", "qrc_"].iter().any(|p| stem.starts_with(p)) {
            stem = format!("cute_{stem}");
        }
        match self.file_module(index) {
            Some(module) => format!("{module}.{stem}"),
            None => stem,
        }
    }

    /// How C++ calls the function of the module or of a module it uses.
    pub fn function_ref(&self, name: &str) -> String {
        match name.split_once('.') {
            Some((module, rest)) => format!("::{module}::{FUNCTIONS}::{}", cpp_name(rest)),
            None => format!("{FUNCTIONS}::{}", cpp_name(name)),
        }
    }

    /// How C++ calls what gives the constant of this name.
    pub fn constant_ref(&self, name: &str) -> String {
        match name.split_once('.') {
            Some((module, rest)) => format!("::{module}::{CONSTANTS}::{}", cpp_name(rest)),
            None => format!("{CONSTANTS}::{}", cpp_name(name)),
        }
    }

    /// The `const` methods of Qt that a Cute type overrides. A call of one may
    /// run Cute code, which unlike Qt's own can change or delete things.
    fn find_const_overrides(&mut self) {
        let found = self.types.values().filter(|t| !t.is_extern).flat_map(|t| {
            let qt = self.ancestors(&t.name).into_iter().filter(|a| a.is_extern);
            let qt: Vec<&TypeInfo> = qt.collect();
            t.methods
                .keys()
                .filter(move |m| {
                    qt.iter()
                        .any(|a| a.methods.get(*m).is_some_and(|all| all.iter().any(|m| m.is_const)))
                })
                .cloned()
        });
        self.const_overrides = found.collect();
    }

    /// The declarations of the modules used, as their own checks left them.
    fn take_imported(&mut self) {
        for dep in self.ctx.deps.clone() {
            let own = |def: Span| dep.own.contains(&def.file);
            for (name, t) in dep.sym.types.iter().filter(|(_, t)| !t.is_extern && own(t.def)) {
                self.types.insert(name.clone(), t.clone());
                let defaults = dep.sym.defaults.iter().filter(|(i, _)| i == name);
                self.defaults.extend(defaults.cloned());
            }
            for (name, e) in dep.sym.enums.iter().filter(|(_, e)| !e.is_extern && own(e.def)) {
                self.enums.insert(name.clone(), e.clone());
            }
            for (name, f) in dep.sym.functions.iter().filter(|(_, f)| !f.is_extern && own(f.def)) {
                self.functions.insert(name.clone(), f.clone());
            }
            for (name, c) in dep.sym.consts.iter().filter(|(_, c)| own(c.def)) {
                self.consts.insert(name.clone(), c.clone());
            }
        }
    }

    /// `@unchecked` marks what may use Qt threads: an `object`, a method or a
    /// function. Elsewhere it would promise nothing.
    fn check_marks(&mut self, programs: &[Program]) {
        let mut wrong = Vec::new();
        let mut refuse = |attrs: &[Attr], span: Span| {
            if attr(attrs, "unchecked").is_some() {
                wrong.push(span);
            }
        };
        for item in programs.iter().flat_map(|p| &p.items) {
            match item {
                Item::Type(t) => {
                    if t.kind != TypeKind::Object {
                        refuse(&t.attrs, t.name.span);
                    }
                    for f in &t.fields {
                        refuse(&f.attrs, f.name.span);
                    }
                    for s in &t.signals {
                        refuse(&s.attrs, s.name.span);
                    }
                    for i in &t.inits {
                        refuse(&i.attrs, i.span);
                    }
                    for p in t.methods.iter().flat_map(|m| &m.params) {
                        refuse(&p.attrs, p.name.span);
                    }
                }
                Item::Enum(e) => refuse(&e.attrs, e.name.span),
                Item::Test(t) => refuse(&t.attrs, t.span),
                Item::Fn(f) => {
                    for p in &f.params {
                        refuse(&p.attrs, p.name.span);
                    }
                }
                Item::Const(_) => {}
            }
        }
        let message = "`@unchecked` goes on an `object`, a method or a function";
        self.errors
            .extend(wrong.into_iter().map(|at| Diagnostic::new(message, at)));
    }

    /// Where a declaration would make the program copy a value that cannot be.
    fn check_copies(&mut self, programs: &[Program]) {
        let mut wrong = Vec::new();
        // Fields, which may hold such a value but not in a `Result`.
        let mut results = Vec::new();
        let mut refuse = |sym: &Symbols, tr: &TypeRef, params: &[Name], what: &str| {
            let params: Vec<String> = params.iter().map(|p| p.text.clone()).collect();
            let Ok(ty) = sym.resolve(tr, &params) else { return };
            if sym.is_move_only(&ty) {
                let message = format!("{what} cannot be a `{ty}`, which cannot be copied");
                wrong.push(Diagnostic::new(message, tr.span));
            }
        };
        let function = |sym: &Symbols, refuse: &mut Refuse, f: &FnDecl, outer: &[Name], meta: bool| {
            let params: Vec<Name> = outer
                .iter()
                .chain(f.type_params.iter().map(|p| &p.name))
                .cloned()
                .collect();
            for p in &f.params {
                if f.is_async {
                    refuse(sym, &p.ty, &params, "a parameter of an `async fn`");
                } else if meta {
                    refuse(sym, &p.ty, &params, "a parameter of a slot or invokable method");
                }
            }
            if let Some(ret) = &f.ret {
                if f.is_async {
                    refuse(sym, ret, &params, "the result of an `async fn`");
                } else if meta {
                    refuse(sym, ret, &params, "the result of a slot or invokable method");
                }
            }
        };
        for item in programs.iter().flat_map(|p| &p.items) {
            match item {
                Item::Type(t) if !t.is_extern => {
                    for f in &t.fields {
                        if t.kind == TypeKind::Struct {
                            refuse(self, &f.ty, &t.type_params, "a field of a `struct`");
                        } else if f.kind == FieldKind::Prop {
                            refuse(self, &f.ty, &t.type_params, "a `prop`");
                        } else {
                            results.push((&f.ty, &t.type_params));
                        }
                    }
                    for p in t.signals.iter().flat_map(|s| &s.params) {
                        refuse(self, &p.ty, &t.type_params, "a parameter of a signal");
                    }
                    for m in &t.methods {
                        let meta = m.is_slot || attr(&m.attrs, "invokable").is_some();
                        function(self, &mut refuse, m, &t.type_params, meta);
                    }
                }
                Item::Enum(e) if !e.is_extern => {
                    for (_, ty) in e.cases.iter().flat_map(|c| &c.fields) {
                        refuse(self, ty, &[], "a value of an `enum` case");
                    }
                }
                Item::Fn(f) => function(self, &mut refuse, f, &[], false),
                Item::Const(c) => refuse(self, &c.ty, &[], "a constant"),
                _ => {}
            }
        }
        for (tr, params) in results {
            let params: Vec<String> = params.iter().map(|p| p.text.clone()).collect();
            let Ok(ty) = self.resolve(tr, &params) else { continue };
            let held = ty.non_null().unwrap_or_else(|| ty.clone());
            if matches!(held, Ty::Result(..)) && self.is_move_only(&held) {
                let message =
                    format!("a field cannot be a `{ty}`: what a `match` looks into could be replaced meanwhile");
                wrong.push(Diagnostic::new(message, tr.span));
            }
        }
        self.errors.extend(wrong);
    }

    /// A public declaration of a named module cannot show a private type: an
    /// importer could not write it.
    fn check_public(&mut self, programs: &[Program]) {
        if !self.ctx.open() {
            return;
        }
        for item in programs.iter().flat_map(|p| &p.items) {
            if let Item::Type(t) = item {
                if t.is_private && attr(&t.attrs, "qml").is_some() {
                    let message = format!(
                        "`{}` cannot be private: QML sees it under its name",
                        resolve::local(&t.name.text)
                    );
                    self.errors.push(Diagnostic::new(message, t.name.span));
                }
            }
        }
        let private: HashSet<String> = programs
            .iter()
            .flat_map(|p| &p.items)
            .filter_map(|i| match i {
                Item::Type(t) if t.is_private => Some(t.name.text.clone()),
                Item::Enum(e) if e.is_private => Some(e.name.text.clone()),
                _ => None,
            })
            .collect();
        if private.is_empty() {
            return;
        }
        fn named<'t>(ty: &'t Ty, out: &mut Vec<&'t str>) {
            match ty {
                Ty::Struct(n) | Ty::Enum(n) | Ty::Object(n) | Ty::Weak(n) | Ty::Interface(n) => out.push(n),
                Ty::Class(n, args) => {
                    out.push(n);
                    args.iter().for_each(|t| named(t, out));
                }
                Ty::List(t) | Ty::Set(t) | Ty::Optional(t) | Ty::Owned(t) | Ty::WeakClass(t) | Ty::Task(t) => {
                    named(t, out);
                }
                Ty::Job(t) | Ty::Sink(t) => named(t, out),
                Ty::Map(a, b) | Ty::Result(a, b) | Ty::Stream(a, b) => {
                    named(a, out);
                    named(b, out);
                }
                Ty::Fn(sig) | Ty::LocalFn(sig) => {
                    sig.params.iter().for_each(|t| named(t, out));
                    named(&sig.ret, out);
                }
                _ => {}
            }
        }
        // What a declaration shows, with where and what it is called.
        let mut shown: Vec<(Vec<String>, Span, String)> = Vec::new();
        let mut show = |types: &[&Ty], at: Span, what: String| {
            let mut names = Vec::new();
            types.iter().for_each(|t| named(t, &mut names));
            shown.push((names.into_iter().map(str::to_string).collect(), at, what));
        };
        let signature = |m: &Method| -> Vec<Ty> {
            let mut out: Vec<Ty> = m.params.iter().map(|p| p.ty.clone()).collect();
            out.push(m.ret.clone());
            out
        };
        for item in programs.iter().flat_map(|p| &p.items) {
            match item {
                Item::Const(c) if !c.is_private => {
                    if let Some(info) = self.consts.get(&c.name.text) {
                        let what = format!("public constant `{}`", c.name.text);
                        show(&[&info.ty], c.name.span, what);
                    }
                }
                Item::Fn(f) if !f.is_private => {
                    let Some(m) = self.functions.get(&f.name.text) else {
                        continue;
                    };
                    let what = format!("public function `{}`", f.name.text);
                    show(&signature(m).iter().collect::<Vec<_>>(), f.name.span, what.clone());
                    for g in &m.generics {
                        for k in &g.constraints {
                            if let Kind::Interface(i) = k {
                                let ty = Ty::Interface(i.to_string());
                                show(&[&ty], g.def, what.clone());
                            }
                        }
                    }
                }
                Item::Type(t) if !t.is_private => {
                    let Some(info) = self.types.get(&t.name.text) else {
                        continue;
                    };
                    let name = &t.name.text;
                    for f in info.fields.iter().filter(|f| !f.is_private) {
                        show(&[&f.ty], f.def, format!("public field `{name}.{}`", f.name));
                    }
                    for m in info.methods.values().flatten().filter(|m| !m.is_private) {
                        let what = format!("public method `{name}.{}`", m.name);
                        show(&signature(m).iter().collect::<Vec<_>>(), m.def, what);
                    }
                    for s in info.signals.values().flatten().filter(|s| !s.is_private) {
                        let types: Vec<&Ty> = s.params.iter().map(|p| &p.ty).collect();
                        show(&types, s.def, format!("public signal `{name}.{}`", s.name));
                    }
                    for init in &info.inits {
                        let types: Vec<&Ty> = init.params.iter().map(|p| &p.ty).collect();
                        show(&types, info.def, format!("`init` of public type `{name}`"));
                    }
                    for base in info.base.iter().chain(&info.interfaces) {
                        let ty = Ty::Object(base.clone());
                        show(&[&ty], info.def, format!("public type `{name}`"));
                    }
                }
                Item::Enum(e) if !e.is_private => {
                    let Some(info) = self.enums.get(&e.name.text) else {
                        continue;
                    };
                    for case in &info.cases {
                        let types: Vec<&Ty> = case.fields.iter().map(|f| &f.1).collect();
                        show(&types, case.def, format!("public enum `{}`", e.name.text));
                    }
                }
                _ => {}
            }
        }
        shown.sort_by_key(|(_, at, _)| (at.file, at.start));
        for (names, at, what) in shown {
            if let Some(name) = names.iter().find(|n| private.contains(*n)) {
                let message = format!("{what} uses `{name}`, which is private to this module");
                self.errors.push(Diagnostic::new(message, at));
            }
        }
    }

    fn load_binding(&mut self, dir: &Path, name: &str) -> Result<Program, String> {
        let path = dir.join(format!("{name}.qapi"));
        let text = std::fs::read_to_string(&path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        let file = SourceFile::new(path.display().to_string(), text);
        let program = parser::parse(&file.text, self.files.len()).map_err(|d| file.render(&d))?;
        self.files.push(file);
        Ok(program)
    }

    fn declare_names(&mut self, program: &Program) {
        for item in &program.items {
            match item {
                Item::Fn(_) | Item::Const(_) | Item::Test(_) => {}
                Item::Type(t) => {
                    if !t.is_extern {
                        self.check_type_name(&t.name);
                    }
                    if let Some(old) = self.types.get(&t.name.text) {
                        // Prelude types extend the generated ones.
                        if t.is_extern && !old.is_extern {
                            self.built_in(&t.name.text, old.def);
                        } else if !t.is_extern {
                            self.duplicate(&t.name);
                        } else if let Some(old) = self.types.get_mut(&t.name.text) {
                            old.extend(t);
                        }
                        continue;
                    }
                    if let Some(old) = self.enums.get(&t.name.text).map(|e| e.def) {
                        if t.is_extern {
                            self.built_in(&t.name.text, old);
                        } else {
                            self.duplicate(&t.name);
                        }
                        continue;
                    }
                    let name = t.name.text.clone();
                    let base = match (&t.base, t.kind, t.is_extern) {
                        (Some(b), ..) => Some(b.text.clone()),
                        (None, TypeKind::Object, false) => Some("QObject".to_string()),
                        _ => None,
                    };
                    let cpp = attr_value(&t.attrs, "cpp", "name").unwrap_or_else(|| name.replace('.', "::"));
                    self.types.insert(
                        name.clone(),
                        TypeInfo {
                            cpp_name: if t.is_extern { cpp } else { qualified_cpp(&name) },
                            name,
                            kind: t.kind,
                            is_extern: t.is_extern,
                            header: attr_value(&t.attrs, "cpp", "header"),
                            type_params: t.type_params.iter().map(|p| p.text.clone()).collect(),
                            base,
                            interfaces: Vec::new(),
                            also: attr_values(&t.attrs, "also"),
                            is_abstract: attr(&t.attrs, "abstract").is_some(),
                            is_sealed: attr(&t.attrs, "sealed").is_some(),
                            subclass: attr(&t.attrs, "subclass").is_some(),
                            background: t.is_extern && attr(&t.attrs, "background").is_some(),
                            sendable: t.is_extern && attr(&t.attrs, "sendable").is_some(),
                            unmapped_pure: attr_values(&t.attrs, "unmapped_pure"),
                            implements: attr_values(&t.attrs, "implements"),
                            fields: Vec::new(),
                            methods: HashMap::new(),
                            signals: HashMap::new(),
                            inits: Vec::new(),
                            ops: Ops {
                                eq: attr(&t.attrs, "eq").is_some(),
                                hash: attr(&t.attrs, "hash").is_some(),
                                ordered: attr(&t.attrs, "ordered").is_some(),
                                add: attr(&t.attrs, "add").is_some(),
                                sub: attr(&t.attrs, "sub").is_some(),
                                move_only: attr(&t.attrs, "move_only").is_some(),
                            },
                            def: t.name.span,
                        },
                    );
                }
                Item::Enum(e) => {
                    let name = e.name.text.clone();
                    if !e.is_extern {
                        self.check_type_name(&e.name);
                    }
                    let old = self.types.get(&name).map(|t| t.def);
                    if let Some(old) = old.or_else(|| self.enums.get(&name).map(|e| e.def)) {
                        if e.is_extern {
                            self.built_in(&name, old);
                        } else {
                            self.duplicate(&e.name);
                        }
                        continue;
                    }
                    let flags = attr_value(&e.attrs, "flags", "");
                    if let Some(f) = &flags {
                        self.flags.insert(f.clone(), name.clone());
                    }
                    if e.is_extern {
                        let scope = name.rsplit_once('.').map_or("", |(s, _)| s);
                        let scoped = attr(&e.attrs, "scoped").is_some();
                        self.scopes.insert(scope.to_string());
                        for case in &e.cases {
                            if !scoped {
                                let key = (scope.to_string(), case.name.text.clone());
                                self.constants.entry(key).or_insert_with(|| name.clone());
                            }
                            self.constants
                                .insert((name.clone(), case.name.text.clone()), name.clone());
                        }
                    }
                    self.enums.insert(
                        name.clone(),
                        EnumInfo {
                            name,
                            is_extern: e.is_extern,
                            header: attr_value(&e.attrs, "cpp", "header"),
                            scoped: attr(&e.attrs, "scoped").is_some(),
                            flags,
                            cases: Vec::new(),
                            def: e.name.span,
                        },
                    );
                }
            }
        }
    }

    fn find_hidden(&mut self, programs: &[Program]) {
        let nested = self.types.keys().chain(self.enums.keys()).chain(self.flags.keys());
        let nested = nested
            .filter_map(|n| n.rsplit_once('.'))
            .map(|(_, last)| last.to_string());
        self.hidden = nested.collect();
        let imported = self.types.values().filter(|t| !t.is_extern && !self.is_own(t.def));
        let imported: Vec<String> = imported.map(|t| t.name.clone()).collect();
        let own = programs.iter().flat_map(|p| &p.items).filter_map(|item| match item {
            Item::Type(t) => Some(t.name.text.clone()),
            _ => None,
        });
        for name in own.chain(imported) {
            let Some(info) = self.types.get(&name) else {
                continue;
            };
            self.hidden.extend(info.fields.iter().map(|f| f.getter.clone()));
            self.hidden.extend(info.methods.keys().cloned());
            self.hidden.extend(info.signals.keys().cloned());
        }
    }

    /// Whether a value of this type keeps `class` objects alive that own others.
    pub fn owns(&self, ty: &Ty) -> bool {
        match ty {
            Ty::Class(n, args) => self.owning.contains(n) || args.iter().any(|a| self.owns(a)),
            Ty::Struct(n) | Ty::Enum(n) => self.owning.contains(n),
            Ty::List(t) | Ty::Set(t) | Ty::Optional(t) => self.owns(t),
            Ty::Map(k, v) | Ty::Result(k, v) => self.owns(k) || self.owns(v),
            _ => false,
        }
    }

    /// Whether a reference of this type may be to a QObject that the run-time
    /// check, which looks for a token, cannot see.
    pub fn hides_qobjects(&self, name: &str) -> bool {
        self.qobject_bases.contains(name)
    }

    fn find_qobject_bases(&mut self) {
        let objects = self.types.keys().filter(|n| self.is_qobject(n));
        let bases = objects.flat_map(|n| self.ancestors(n));
        let found: HashSet<String> = bases
            .filter(|t| !self.is_qobject(&t.name))
            .map(|t| t.name.clone())
            .collect();
        self.qobject_bases = found;
    }

    /// An object that Qt made has no token unless Cute made or owns it, so a
    /// reference of such a type may go unnoticed when it is deleted.
    pub fn qt_creates(&self, name: &str) -> bool {
        self.qt_made.contains(name)
    }

    /// Looks at everything a binding hands to Cute: results, properties, signal
    /// arguments and the parameters of methods that Cute can override.
    fn find_qt_made(&mut self) {
        fn objects<'t>(ty: &'t Ty, out: &mut Vec<&'t str>) {
            match ty {
                Ty::Object(n) => out.push(n),
                Ty::List(t) | Ty::Set(t) | Ty::Optional(t) | Ty::Owned(t) => objects(t, out),
                Ty::Map(k, v) | Ty::Result(k, v) => {
                    objects(k, out);
                    objects(v, out);
                }
                _ => {}
            }
        }
        let mut handed = Vec::new();
        for t in self.types.values().filter(|t| t.is_extern) {
            for m in t.methods.values().flatten() {
                objects(&m.ret, &mut handed);
                if m.is_virtual {
                    m.params.iter().for_each(|p| objects(&p.ty, &mut handed));
                }
            }
            t.fields.iter().for_each(|f| objects(&f.ty, &mut handed));
            for s in t.signals.values().flatten() {
                s.params.iter().for_each(|p| objects(&p.ty, &mut handed));
            }
        }
        for f in self.functions.values().filter(|f| f.is_extern) {
            objects(&f.ret, &mut handed);
        }
        let made = handed
            .iter()
            .flat_map(|n| self.ancestors(n))
            .map(|t| t.name.clone())
            .collect();
        self.qt_made = made;
    }

    fn find_owning(&mut self) {
        loop {
            let before = self.owning.len();
            let mut found = Vec::new();
            for t in self
                .types
                .values()
                .filter(|t| !t.is_extern && t.kind != TypeKind::Object)
            {
                if t.fields
                    .iter()
                    .any(|f| f.ref_kind == RefKind::Owned || f.ty.owns_elements() || self.owns(&f.ty))
                {
                    found.push(t.name.clone());
                }
            }
            for e in self.enums.values().filter(|e| !e.is_extern) {
                if e.cases.iter().flat_map(|c| &c.fields).any(|(_, t)| self.owns(t)) {
                    found.push(e.name.clone());
                }
            }
            self.owning.extend(found);
            if self.owning.len() == before {
                return;
            }
        }
    }

    /// Fields that `walk` may replace, and the functions it calls.
    fn replacements(&self, gives: bool, walk: &Walk) -> (HashSet<String>, Vec<String>) {
        fn root_of(e: &Expr) -> Option<&str> {
            match &e.kind {
                ExprKind::Ident(n, _) => Some(n),
                ExprKind::Index(e, _) | ExprKind::Force(e) | ExprKind::Cast(e, _) => root_of(e),
                _ => None,
            }
        }
        fn name_of(e: &Expr) -> Option<&str> {
            match &e.kind {
                ExprKind::Ident(n, _) => Some(n),
                ExprKind::Member { name, .. } => Some(&name.text),
                ExprKind::Index(e, _) | ExprKind::Force(e) | ExprKind::Cast(e, _) => name_of(e),
                _ => None,
            }
        }
        let mut names = HashSet::new();
        let mut emptied = HashSet::new();
        let mut calls = Vec::new();
        // Variables of the body, block by block: changing one of them changes no
        // field, whatever it is called.
        let mut locals: Vec<String> = Vec::new();
        let mut blocks: Vec<usize> = Vec::new();
        walk(&mut |node| match node {
            Node::Open => blocks.push(locals.len()),
            Node::Close => locals.truncate(blocks.pop().unwrap_or_default()),
            Node::Declare(name) => locals.push(name.to_string()),
            Node::Assign(target) => {
                if !root_of(target).is_some_and(|n| locals.iter().any(|l| l == n)) {
                    names.extend(name_of(target).map(str::to_string));
                }
            }
            Node::Expr(e) => {
                let field_of = |e: &Expr| {
                    let local = root_of(e).is_some_and(|n| locals.iter().any(|l| l == n));
                    name_of(e).filter(|_| !local).map(str::to_string)
                };
                if gives {
                    names.extend(field_of(e));
                }
                let ExprKind::Call(callee, args) = &e.kind else { return };
                let Some(name) = name_of(callee) else { return };
                calls.push(name.to_string());
                if let ExprKind::Member { obj, .. } = &callee.kind {
                    emptied.extend(field_of(obj).map(|n| (n, name.to_string())));
                }
                if self.takers.contains(name) {
                    names.extend(args.iter().filter_map(|a| field_of(&a.value)));
                }
            }
        });
        let removes = |class: &str, method: &str, owned: bool| {
            // An owned list only deletes or gives away what it takes out.
            if owned {
                return matches!(
                    method,
                    "takeAt"
                        | "takeFirst"
                        | "takeLast"
                        | "removeFirst"
                        | "removeLast"
                        | "takeAll"
                        | "take"
                        | "remove"
                        | "removeAt"
                        | "removeOne"
                        | "removeAll"
                        | "removeIf"
                        | "removeLater"
                        | "replace"
                        | "clear"
                );
            }
            !matches!(method, "append" | "prepend" | "reserve")
                && self.methods_of(class, method).iter().any(|m| !m.is_const)
        };
        let mut out = HashSet::new();
        for t in self.types.values().filter(|t| !t.is_extern) {
            for x in t.fields.iter().filter(|x| self.holds_owned(x)) {
                let class = match &x.ty {
                    Ty::List(_) => "List",
                    Ty::Map(..) => "Map",
                    Ty::Set(_) => "Set",
                    _ => "",
                };
                if names.contains(&x.name)
                    || !class.is_empty()
                        && emptied
                            .iter()
                            .any(|(n, m)| *n == x.name && removes(class, m, x.ty.owns_elements()))
                {
                    out.insert(x.name.clone());
                }
            }
        }
        (out, calls)
    }

    /// Assigning such a field can delete an object that others refer to.
    fn holds_owned(&self, x: &Field) -> bool {
        x.ref_kind == RefKind::Owned || x.ty.owns_elements() || self.owns(&x.ty) || x.ty.has_param()
    }

    /// Fields that running this closure may replace.
    pub fn replaced_by(&self, body: &Expr) -> Vec<String> {
        let (mut out, calls) = self.replacements(false, &|f| walk_expr(body, f));
        for name in calls {
            out.extend(self.replaces.get(&name).into_iter().flatten().cloned());
        }
        let mut out: Vec<String> = out.into_iter().collect();
        out.sort();
        out
    }

    fn find_replaced(&mut self, programs: &[&Program]) {
        // Name, body, whether it gives an object away, whether it returns a borrow.
        let mut bodies: Vec<(&str, &Block, bool, bool)> = Vec::new();
        let mut functions: Vec<&FnDecl> = Vec::new();
        for item in programs.iter().flat_map(|p| &p.items) {
            match item {
                Item::Fn(f) => functions.push(f),
                Item::Type(t) => {
                    functions.extend(&t.methods);
                    for init in &t.inits {
                        if init.params.iter().any(|p| p.ty.kind == RefKind::Owned) {
                            self.takers.insert(t.name.text.clone());
                        }
                        bodies.extend(init.body.iter().map(|b| (t.name.text.as_str(), b, false, false)));
                    }
                }
                Item::Enum(_) | Item::Const(_) | Item::Test(_) => {}
            }
        }
        for f in functions {
            if f.params.iter().any(|p| p.ty.kind == RefKind::Owned) {
                self.takers.insert(f.name.text.clone());
            }
            let gives = f.ret.as_ref().is_some_and(|r| r.kind == RefKind::Owned);
            bodies.extend(
                f.body
                    .iter()
                    .map(|b| (f.name.text.as_str(), b, gives, f.ret.is_some() && !gives)),
            );
        }
        let mut calls: Vec<(String, String)> = Vec::new();
        for (name, body, gives, returns) in bodies {
            let (fields, called) = self.replacements(gives, &|f| walk_block(body, f));
            calls.extend(called.into_iter().map(|c| (name.to_string(), c)));
            self.replaces.entry(name.to_string()).or_default().extend(fields);
            if returns {
                let mut read = HashSet::new();
                walk_block(body, &mut |node| {
                    let Node::Expr(e) = node else { return };
                    if let ExprKind::Ident(n, _)
                    | ExprKind::Member {
                        name: Name { text: n, .. },
                        ..
                    } = &e.kind
                    {
                        read.insert(n.clone());
                    }
                });
                let fields = self.types.values().filter(|t| !t.is_extern).flat_map(|t| &t.fields);
                let owned = fields.filter(|x| read.contains(&x.name) && self.holds_owned(x));
                let owned: Vec<String> = owned.map(|x| x.name.clone()).collect();
                self.returns.entry(name.to_string()).or_default().extend(owned);
            }
        }
        self.find_value_effects(programs, &mut calls);
        if self.ctx.open() {
            self.open_calls(programs, &mut calls);
        }
        spread(&mut self.replaces, &calls);
        spread(&mut self.returns, &calls);
        let mut effects = self.value_effects.clone();
        effects.extend(self.replaces.get(VALUE_CALL).into_iter().flatten().cloned());
        effects.extend(self.replaces.get(OPEN).into_iter().flatten().cloned());
        effects.sort();
        effects.dedup();
        self.value_effects = effects;
    }

    /// In a named module, a function value, a method of an interface and a
    /// `@virtual` method may run code of a module that is not known here.
    /// That code can replace only what it can reach: public fields, and what
    /// public functions replace.
    fn open_calls(&mut self, programs: &[&Program], calls: &mut Vec<(String, String)>) {
        let mut fields: HashSet<String> = HashSet::new();
        for t in self
            .types
            .values()
            .filter(|t| !t.is_extern && !is_private_type(programs, &t.name))
        {
            let public = t.fields.iter().filter(|f| !f.is_private && f.kind != FieldKind::Let);
            fields.extend(public.filter(|f| self.holds_owned(f)).map(|f| f.name.clone()));
        }
        fields.insert(FOREIGN_FIELD.to_string());
        self.replaces
            .entry(OPEN.to_string())
            .or_default()
            .extend(fields.iter().cloned());
        self.returns.entry(OPEN.to_string()).or_default().extend(fields);
        let mut open: HashSet<&str> = HashSet::from([VALUE_CALL]);
        for item in programs.iter().flat_map(|p| &p.items) {
            match item {
                Item::Fn(f) if !f.is_private => calls.push((OPEN.to_string(), f.name.text.clone())),
                Item::Type(t) if !t.is_private => {
                    let public = t.methods.iter().filter(|m| !m.is_private);
                    calls.extend(public.map(|m| (OPEN.to_string(), m.name.text.clone())));
                    let virtuals = t
                        .methods
                        .iter()
                        .filter(|m| t.kind == TypeKind::Interface || attr(&m.attrs, "virtual").is_some());
                    open.extend(virtuals.map(|m| m.name.text.as_str()));
                }
                _ => {}
            }
        }
        calls.extend(open.into_iter().map(|n| (n.to_string(), OPEN.to_string())));
    }

    /// What closures and functions used as values replace, and which bodies
    /// call a value: those are recorded as calling `VALUE_CALL`.
    fn find_value_effects(&mut self, programs: &[&Program], calls: &mut Vec<(String, String)>) {
        let mut bodies: Vec<(&str, &Block)> = Vec::new();
        for item in programs.iter().flat_map(|p| &p.items) {
            match item {
                Item::Fn(f) => bodies.extend(f.body.iter().map(|b| (f.name.text.as_str(), b))),
                Item::Type(t) => {
                    for m in &t.methods {
                        bodies.extend(m.body.iter().map(|b| (m.name.text.as_str(), b)));
                    }
                    for i in &t.inits {
                        bodies.extend(i.body.iter().map(|b| (t.name.text.as_str(), b)));
                    }
                    let blocks = t.deinit.iter().chain(t.handlers.iter().map(|h| &h.body));
                    bodies.extend(blocks.map(|b| ("", b)));
                }
                Item::Test(t) => bodies.push(("", &t.body)),
                Item::Enum(_) | Item::Const(_) => {}
            }
        }
        // A name that is not one of a function, method, type or case calls a value.
        let known: HashSet<&str> = self
            .functions
            .keys()
            .chain(self.types.keys())
            .chain(
                self.types
                    .values()
                    .flat_map(|t| t.methods.keys().chain(t.signals.keys())),
            )
            .chain(self.enums.values().flat_map(|e| e.cases.iter().map(|c| &c.name)))
            .map(String::as_str)
            .chain([
                "print", "sleep", "abs", "min", "max", "Ok", "Err", "Int", "Float", "str",
            ])
            .collect();
        let fn_fields: HashSet<&str> = self
            .types
            .values()
            .filter(|t| !t.is_extern)
            .flat_map(|t| &t.fields)
            .filter(|f| f.ty.holds_fn())
            .map(|f| f.name.as_str())
            .collect();
        let mut value_calls: Vec<(String, String)> = Vec::new();
        let mut used: HashSet<String> = HashSet::new();
        let mut effects: HashSet<String> = HashSet::new();
        for (name, body) in bodies {
            let mut callees: HashSet<Span> = HashSet::new();
            walk_block(body, &mut |node| {
                let Node::Expr(e) = node else { return };
                match &e.kind {
                    ExprKind::Call(callee, args) => {
                        callees.insert(callee.span);
                        let called = match &callee.kind {
                            ExprKind::Ident(n, _) => Some(n.as_str()),
                            ExprKind::Member { name, .. } => Some(name.text.as_str()),
                            _ => None,
                        };
                        let value = called.is_none_or(|n| !known.contains(n) || fn_fields.contains(n));
                        // `map(f)` and its like call what they are given.
                        let passes_on = matches!(called, Some("map" | "filter" | "sorted"))
                            && args.iter().any(|a| !matches!(a.value.kind, ExprKind::Closure(..)));
                        if value || passes_on {
                            value_calls.push((name.to_string(), VALUE_CALL.to_string()));
                        }
                    }
                    ExprKind::Closure(_, inner) => effects.extend(self.replaced_by(inner)),
                    ExprKind::Ident(n, _)
                    | ExprKind::Member {
                        name: Name { text: n, .. },
                        ..
                    } if !callees.contains(&e.span) => {
                        used.insert(n.clone());
                    }
                    _ => {}
                }
            });
        }
        for name in used {
            effects.extend(self.replaces.get(&name).into_iter().flatten().cloned());
        }
        self.value_effects = effects.into_iter().collect();
        calls.extend(value_calls);
    }

    /// C++ name of a type or enum of the module that works inside any class.
    pub fn global_name(&self, name: &str) -> String {
        if name.contains('.') {
            return qualified_cpp(name);
        }
        let scope = if self.hidden.contains(name) { "::" } else { "" };
        format!("{scope}{}", cpp_name(name))
    }

    /// Type names that would clash with Qt's headers or never be found.
    fn check_type_name(&mut self, name: &Name) {
        const BUILT_IN: &[&str] = &[
            "Int", "Int32", "Float", "Float32", "Bool", "String", "Unit", "Set", "Result",
        ];
        if BUILT_IN.contains(&name.text.as_str()) {
            self.built_in(&name.text, name.span);
        }
        let mut chars = name.text.chars();
        if chars.next() == Some('Q') && chars.next().is_some_and(|c| c.is_ascii_uppercase() || c == 't') {
            let message = format!("`{}`: names starting with `Q` belong to Qt", name.text);
            self.errors.push(Diagnostic::new(message, name.span));
        }
    }

    /// `at` is the declaration in the module: the user can only change that one.
    fn built_in(&mut self, name: &str, at: Span) {
        self.errors
            .push(Diagnostic::new(format!("`{name}` is a built-in type"), at));
    }

    fn duplicate(&mut self, name: &Name) {
        self.errors.push(Diagnostic::new(
            format!("`{}` is already declared", name.text),
            name.span,
        ));
    }

    fn declare_members(&mut self, program: &Program) {
        for item in &program.items {
            match item {
                // A free function of Qt gives way to one of the program.
                // Only bindings say where a function without a body is.
                Item::Fn(f) if f.body.is_none() && attr(&f.attrs, "cpp").is_some() => {
                    let name = &f.name.text;
                    let version = self.functions.get(name).map(|old| old.is_extern);
                    if version != Some(false) && !self.types.contains_key(name) {
                        if let Some(m) = self.method(f, "", &[], true) {
                            if version.is_none() {
                                self.functions.insert(name.clone(), Rc::new(m));
                            } else {
                                self.other_versions.entry(name.clone()).or_default().push(Rc::new(m));
                            }
                        }
                    }
                }
                Item::Fn(f) => {
                    const BUILTINS: &[&str] = &["print", "sleep", "abs", "min", "max", "Ok", "Err", "Int", "Float"];
                    if self.functions.contains_key(&f.name.text)
                        || self.types.contains_key(&f.name.text)
                        || self.consts.contains_key(&f.name.text)
                    {
                        self.duplicate(&f.name);
                    } else if BUILTINS.contains(&f.name.text.as_str()) {
                        let message = format!("`{}` is a built-in function", f.name.text);
                        self.errors.push(Diagnostic::new(message, f.name.span));
                    } else if let Some(m) = self.method(f, "", &[], false) {
                        self.functions.insert(f.name.text.clone(), Rc::new(m));
                    }
                }
                // The members of a second declaration would replace those of the
                // first, and every use would then be reported too.
                Item::Type(t) if !t.is_extern && self.def_of(&t.name.text).is_some_and(|d| d != t.name.span) => {}
                Item::Type(t) => self.declare_type_members(t),
                Item::Const(c) => self.declare_constant(c),
                Item::Test(_) => {}
                Item::Enum(e) if !e.is_extern && self.def_of(&e.name.text).is_some_and(|d| d != e.name.span) => {}
                Item::Enum(e) => {
                    let mut cases: Vec<Case> = Vec::new();
                    for c in &e.cases {
                        if cases.iter().any(|old| old.name == c.name.text) {
                            self.duplicate(&c.name);
                        }
                        let mut fields = Vec::new();
                        for (name, ty) in &c.fields {
                            let resolved = self.resolve_storage(ty, &[], "an enum payload");
                            fields.push((name.text.clone(), resolved));
                        }
                        cases.push(Case {
                            name: c.name.text.clone(),
                            fields,
                            def: c.name.span,
                        });
                    }
                    if e.cases.is_empty() && !e.is_extern {
                        self.errors
                            .push(Diagnostic::new("an enum needs at least one case", e.name.span));
                    }
                    if let Some(info) = self.enums.get_mut(&e.name.text) {
                        info.cases = cases;
                    }
                }
            }
        }
    }

    fn declare_constant(&mut self, c: &ConstDecl) {
        let name = &c.name.text;
        let taken = self.functions.contains_key(name) || self.consts.contains_key(name);
        if taken || self.types.contains_key(name) || self.enums.contains_key(name) {
            return self.duplicate(&c.name);
        }
        if ["print", "sleep", "abs", "min", "max", "Ok", "Err", "Int", "Float"].contains(&resolve::local(name)) {
            let message = format!("`{}` is a built-in function", resolve::local(name));
            return self.errors.push(Diagnostic::new(message, c.name.span));
        }
        let ty = self.resolve(&c.ty, &[]).unwrap_or_else(|d| {
            self.errors.push(d);
            Ty::Error
        });
        let info = ConstInfo {
            name: name.clone(),
            ty,
            def: c.name.span,
        };
        self.consts.insert(name.clone(), Rc::new(info));
    }

    fn declare_type_members(&mut self, t: &TypeDecl) {
        let owner = &t.name.text;
        let params: Vec<String> = t.type_params.iter().map(|p| p.text.clone()).collect();
        if t.kind == TypeKind::Object && !params.is_empty() && !t.is_extern {
            self.errors
                .push(Diagnostic::new("object types cannot be generic", t.name.span));
            return;
        }
        if t.kind == TypeKind::Struct && !params.is_empty() && !t.is_extern {
            self.errors
                .push(Diagnostic::new("structs cannot be generic; use a `class`", t.name.span));
            return;
        }
        // C++ reserves the name of a class for its constructor.
        let mut seen: HashSet<String> = HashSet::from([owner.clone()]);
        let mut fields = Vec::new();
        for f in &t.fields {
            self.unique(&mut seen, &f.name, t.is_extern);
            if let Some(field) = self.field(f, t, &params) {
                fields.push(Rc::new(field));
            }
        }
        if let Some(tree) = &t.tree {
            self.tree_fields(tree, owner, &mut seen, &mut fields);
        }
        let mut signals: HashMap<String, Vec<Rc<Signal>>> = HashMap::new();
        for s in &t.signals {
            self.unique(&mut seen, &s.name, t.is_extern);
            if let Some(params) = self.params(&s.params, &params, t.is_extern) {
                if !t.is_extern && params.iter().any(|p| p.ty.is_owner()) {
                    let message = "a signal cannot carry objects that it owns: every handler gets the same arguments";
                    self.errors.push(Diagnostic::new(message, s.name.span));
                }
                signals.entry(s.name.text.clone()).or_default().push(Rc::new(Signal {
                    name: s.name.text.clone(),
                    owner: owner.clone(),
                    params,
                    is_private: false,
                    qt_only: attr(&s.attrs, "private").is_some(),
                    def: s.name.span,
                }));
            }
        }
        for f in &t.fields {
            if f.kind == FieldKind::Prop && !t.is_extern && t.kind != TypeKind::Interface {
                if cpp_name(&f.name.text) != f.name.text {
                    let message = format!("`{}` is a reserved word in C++ and cannot name a `prop`", f.name.text);
                    self.errors.push(Diagnostic::new(message, f.name.span));
                }
                for text in [format!("set{}", capitalize(&f.name.text)), format!("m_{}", f.name.text)] {
                    // The property generates these.
                    let span = f.name.span;
                    self.unique(&mut seen, &Name { text, span }, false);
                }
                let notify = Name {
                    text: format!("{}Changed", f.name.text),
                    span: f.name.span,
                };
                self.unique(&mut seen, &notify, false);
                signals.entry(notify.text.clone()).or_default().push(Rc::new(Signal {
                    name: notify.text,
                    owner: owner.clone(),
                    params: Vec::new(),
                    is_private: f.is_private,
                    qt_only: false,
                    def: f.name.span,
                }));
            }
        }
        let mut methods: HashMap<String, Vec<Rc<Method>>> = HashMap::new();
        for m in &t.methods {
            self.unique(&mut seen, &m.name, t.is_extern);
            if let Some(method) = self.method(m, owner, &params, t.is_extern) {
                methods.entry(m.name.text.clone()).or_default().push(Rc::new(method));
            }
        }
        let mut inits = Vec::new();
        for i in &t.inits {
            if let Some(ps) = self.params(&i.params, &params, t.is_extern) {
                inits.push(Rc::new(Init {
                    main: attr(&i.attrs, "main").is_some(),
                    params: ps,
                    implicit: attr(&i.attrs, "implicit").is_some(),
                    argv: attr(&i.attrs, "argv").is_some(),
                }));
            }
        }
        if !t.is_extern && t.inits.len() > 1 {
            self.errors
                .push(Diagnostic::new("only one `init` is allowed", t.inits[1].span));
        }
        let interface = t.kind == TypeKind::Interface;
        if interface {
            let with_body = t.methods.iter().filter(|m| m.body.is_some());
            self.defaults
                .extend(with_body.map(|m| (owner.clone(), m.name.text.clone())));
        }
        let Some(info) = self.types.get_mut(owner) else { return };
        if info.is_extern != t.is_extern {
            return;
        }
        info.fields.extend(fields);
        info.signals.extend(signals);
        info.inits.extend(inits);
        for (name, overloads) in methods {
            // The prelude is loaded first and wins over generated overloads.
            info.methods.entry(name).or_insert(overloads);
        }
        if interface {
            self.check_interface(t);
        }
    }

    fn unique(&mut self, seen: &mut HashSet<String>, name: &Name, is_extern: bool) {
        if !seen.insert(name.text.clone()) && !is_extern {
            self.duplicate(name);
        }
    }

    fn field(&mut self, f: &FieldDecl, t: &TypeDecl, params: &[String]) -> Option<Field> {
        let name = f.name.text.clone();
        let mut plain = TypeRef {
            kind: RefKind::Plain,
            ..f.ty.clone()
        };
        // `[child T]` is a list of `T` whose elements have the object as parent.
        let child_elements = match &mut plain.base {
            TypeBase::List(elem) | TypeBase::Map(_, elem) if elem.kind == RefKind::Child => {
                elem.kind = RefKind::Plain;
                true
            }
            _ => false,
        };
        let ty = if t.is_extern {
            self.resolve(&plain, params).ok()?
        } else {
            self.resolve_reported(&plain, params)
        };
        let is_object = ty.object().is_some() && !matches!(ty, Ty::Owned(_));
        let interface = t.kind == TypeKind::Interface;
        let mut ty = if t.is_extern || interface {
            ty
        } else {
            self.weak_elements(&ty)
        };
        if child_elements && !t.is_extern {
            if let Err(message) = self.check_child_elements(&ty, t.kind, f.kind) {
                self.errors.push(Diagnostic::new(message, f.ty.span));
                ty = Ty::Error;
            }
        } else if ty.owns_elements() && !t.is_extern {
            let message = if t.kind == TypeKind::Struct {
                Some("a `struct` is copied, so it cannot own an object; use a `class`")
            } else if f.kind == FieldKind::Prop {
                Some("a `prop` cannot own objects; hand them out with an `@invokable` method")
            } else {
                None
            };
            if let Some(message) = message {
                self.errors.push(Diagnostic::new(message, f.ty.span));
                ty = Ty::Error;
            }
        } else if !t.is_extern && !interface && !is_object && ty.holds_object() {
            let message =
                "a field cannot keep borrowed objects in a container; use `owned`, `child` or `weak` elements";
            self.stored.push((ty.clone(), Diagnostic::new(message, f.ty.span)));
        }
        if !t.is_extern && !interface {
            let mut fail = |message: &str| self.errors.push(Diagnostic::new(message, f.name.span));
            match f.ty.kind {
                RefKind::Plain if is_object => {
                    fail("object-typed field needs `owned`, `child` or `weak`");
                    ty = Ty::Error;
                }
                RefKind::Plain => {}
                RefKind::Weak if matches!(&ty, Ty::Optional(t) if matches!(**t, Ty::Class(..))) => {
                    if f.kind == FieldKind::Prop {
                        fail("a `prop` cannot be a `weak` reference to a class; use `var`");
                    }
                    if let Ty::Optional(class) = ty {
                        ty = Ty::WeakClass(class);
                    }
                }
                _ if !is_object && ty != Ty::Error => {
                    if matches!(ty, Ty::List(_) | Ty::Map(..)) {
                        fail("`owned`, `child` and `weak` go before the element type, as in `[owned T]`");
                    } else {
                        fail("only object types can be `owned`, `child` or `weak`");
                    }
                    ty = Ty::Error;
                }
                RefKind::Child if t.kind != TypeKind::Object => fail("only an `object` can have `child` fields"),
                RefKind::Owned if t.kind == TypeKind::Struct => {
                    fail("a `struct` is copied, so it cannot own an object; use a `class`");
                }
                RefKind::Owned | RefKind::Child if f.kind == FieldKind::Prop => {
                    fail("an object-typed `prop` must be `weak`");
                }
                RefKind::Weak => {
                    if !matches!(ty, Ty::Optional(_)) && ty != Ty::Error {
                        fail("a `weak` reference can become null, so its type needs `?`");
                    }
                    if let Some(object) = ty.object().map(str::to_string) {
                        if self.is_qobject(&object) || self.is_plain(&object) {
                            ty = Ty::Weak(object);
                        } else {
                            let message = self.weak_refusal(&object);
                            self.errors.push(Diagnostic::new(message, f.name.span));
                        }
                    }
                }
                _ => {}
            }
        }
        let is_prop = f.kind == FieldKind::Prop;
        let getter = attr_value(&f.attrs, "getter", "").unwrap_or_else(|| {
            if interface {
                format!("cute_get_{name}")
            } else {
                cpp_name(&name)
            }
        });
        let setter = if !is_prop || interface || attr(&f.attrs, "readonly").is_some() {
            None
        } else {
            Some(attr_value(&f.attrs, "setter", "").unwrap_or_else(|| format!("set{}", capitalize(&name))))
        };
        let notify = match (is_prop, t.is_extern) {
            (true, false) if !interface => Some(format!("{name}Changed")),
            (true, true) => attr_value(&f.attrs, "notify", ""),
            _ => None,
        };
        Some(Field {
            owner: t.name.text.clone(),
            kind: f.kind,
            ref_kind: f.ty.kind,
            ty,
            getter,
            setter,
            notify,
            is_private: f.is_private,
            in_tree: false,
            child_elements: child_elements && f.ty.kind == RefKind::Plain,
            default: f.default.clone(),
            def: f.name.span,
            name,
        })
    }

    fn tree_fields(&mut self, node: &TreeNode, owner: &str, seen: &mut HashSet<String>, out: &mut Vec<Rc<Field>>) {
        for child in &node.children {
            if let Some(name) = &child.name {
                self.unique(seen, name, false);
                out.push(Rc::new(Field {
                    name: name.text.clone(),
                    owner: owner.to_string(),
                    kind: FieldKind::Let,
                    ref_kind: RefKind::Child,
                    ty: Ty::Object(child.ty.text.clone()),
                    getter: cpp_name(&name.text),
                    setter: None,
                    notify: None,
                    is_private: false,
                    in_tree: true,
                    child_elements: false,
                    default: None,
                    def: name.span,
                }));
            }
            self.tree_fields(child, owner, seen, out);
        }
    }

    /// A parameter of function type may only be called, unless it is
    /// `@stored`; then it is a value like any other.
    fn param_kind(&mut self, p: &Param, ty: Ty) -> Ty {
        let stored = attr(&p.attrs, "stored").is_some();
        if ty.signature().is_none() {
            if stored {
                let message = "`@stored` is only for a parameter of function type";
                self.errors.push(Diagnostic::new(message, p.name.span));
            }
            return ty;
        }
        match ty {
            Ty::Fn(sig) if !stored => Ty::LocalFn(sig),
            Ty::Optional(t) if !stored => match *t {
                Ty::Fn(sig) => Ty::Optional(Box::new(Ty::LocalFn(sig))),
                t => Ty::Optional(Box::new(t)),
            },
            ty => ty,
        }
    }

    fn params(&mut self, params: &[Param], type_params: &[String], is_extern: bool) -> Option<Vec<ParamInfo>> {
        let mut out: Vec<ParamInfo> = Vec::new();
        for p in params {
            let ty = if is_extern {
                let ty = self.resolve(&p.ty, type_params).ok()?;
                // A binding says when it only calls a function it is given.
                match ty {
                    Ty::Fn(sig) if attr(&p.attrs, "called").is_some() => Ty::LocalFn(sig),
                    ty => ty,
                }
            } else {
                let ty = self.resolve_parameter(&p.ty, type_params);
                self.param_kind(p, ty)
            };
            if !is_extern {
                if out.iter().any(|q| q.name == p.name.text) {
                    self.duplicate(&p.name);
                }
                if p.default.is_none() && out.last().is_some_and(|q| q.optional) {
                    let message = "a parameter without a default cannot follow one with a default";
                    self.errors.push(Diagnostic::new(message, p.name.span));
                }
            }
            out.push(ParamInfo {
                name: p.name.text.clone(),
                ty,
                optional: p.default.is_some() || attr(&p.attrs, "optional").is_some(),
                default: p.default.clone(),
                transfer: attr(&p.attrs, "transfer").is_some(),
                releases: attr(&p.attrs, "releases").is_some(),
                parent: attr(&p.attrs, "parent").is_some(),
                uses: attr(&p.attrs, "uses").is_some(),
                by_ref: attr(&p.attrs, "ref").is_some(),
                only_called: self.only_called.contains(&p.name.span),
                pass: Pass::of(&p.attrs),
            });
        }
        Some(out)
    }

    /// An `async fn` can run after its caller has moved on.
    fn async_params(&mut self, f: &FnDecl, params: &[ParamInfo]) {
        if !f.is_async {
            return;
        }
        for (p, info) in f.params.iter().zip(params) {
            if info.ty.is_local_fn() {
                let message = "a function parameter of an `async fn` must be `@stored`";
                self.errors.push(Diagnostic::new(message, p.name.span));
            }
        }
    }

    fn method(&mut self, f: &FnDecl, owner: &str, type_params: &[String], is_extern: bool) -> Option<Method> {
        let generics = self.generics(f, owner, is_extern);
        let own: Vec<String> = generics.iter().map(|g| g.name.clone()).collect();
        // A method's own are refused above; resolving them avoids a second error.
        let refused: Vec<String> = f.type_params.iter().map(|p| p.name.text.clone()).collect();
        let with_refused = [type_params, &refused].concat();
        let type_params = if owner.is_empty() { &own } else { &with_refused };
        let params = self.params(&f.params, type_params, is_extern)?;
        let ret = match &f.ret {
            None => Ty::Unit,
            Some(t) if is_extern => self.resolve(t, type_params).ok()?,
            Some(t) => self.resolve_param(t, type_params),
        };
        let has = |name: &str| attr(&f.attrs, name).is_some();
        if has("static") && !is_extern {
            let message = format!(
                "`@static` is only for bindings: `{owner}` cannot have a static function; \
                 write a function outside the type"
            );
            self.errors.push(Diagnostic::new(message, f.name.span));
        }
        self.async_params(f, &params);
        let ret_ownership = match attr(&f.attrs, "owned") {
            None => Ownership::Borrowed,
            Some(a) if a.args.iter().any(|(_, v)| v == "deleteLater") => Ownership::OwnedDeleteLater,
            Some(_) => Ownership::Owned,
        };
        let loans = [
            // Before `lends`: `createItemGroup` does both.
            ("moves", Loan::Moves),
            ("lends", Loan::Lends),
            ("lends_kept", Loan::LendsKept),
            ("releases", Loan::Releases),
            ("releases_self", Loan::ReleasesSelf),
            ("releases_all", Loan::ReleasesAll),
            ("clears", Loan::Clears),
            ("drops", Loan::Drops),
            ("destroys", Loan::Destroys),
            ("hands_back", Loan::HandsBack),
            ("hands_back_self", Loan::HandsBackSelf),
        ];
        let loan = loans
            .into_iter()
            .find(|(name, _)| has(name))
            .map_or(Loan::None, |(_, l)| l);
        // Qt's `void` call gives the item back, for Cute to own.
        let back = match loan {
            Loan::HandsBack => params.first().and_then(|p| p.ty.object().map(str::to_string)),
            Loan::HandsBackSelf => Some(owner.to_string()),
            _ => None,
        };
        let (ret, ret_ownership) = match back {
            Some(class) => (Ty::Object(class).optional(), Ownership::Owned),
            None => (ret, ret_ownership),
        };
        Some(Method {
            name: f.name.text.clone(),
            owner: owner.to_string(),
            is_extern,
            generics,
            params,
            ret,
            ret_ownership,
            is_async: f.is_async,
            is_test: f.is_test,
            is_invokable: has("invokable"),
            is_slot: f.is_slot,
            // Qt, moc and coroutines need the plain pointer.
            raw_return: is_extern || f.is_async || f.is_slot || has("invokable"),
            const_cast: has("const_cast"),
            raw_lists: is_extern,
            is_static: has("static"),
            is_const: has("const"),
            job: has("main")
                .then_some(false)
                .or_else(|| has("background").then_some(true)),
            named_in_job: has("named_in_job"),
            acts: has("acts"),
            is_virtual: has("virtual"),
            is_pure: has("pure"),
            is_protected: has("protected"),
            is_private: f.is_private,
            transfer_self: has("transfer_self"),
            tree_child: has("tree_child"),
            loan,
            call: attr_value(&f.attrs, "call", ""),
            view: has("view"),
            unconst: has("unconst"),
            header: attr_value(&f.attrs, "cpp", "header"),
            def: f.name.span,
        })
    }

    fn generics(&mut self, f: &FnDecl, owner: &str, is_extern: bool) -> Vec<Generic> {
        let Some(first) = f.type_params.first() else {
            return Vec::new();
        };
        let refused = if is_extern {
            Some("an `extern` function cannot be generic")
        } else if !owner.is_empty() {
            Some("a method cannot have type parameters; write a function outside the type")
        } else if f.name.text == "main" {
            Some("`main` cannot be generic")
        } else {
            None
        };
        if let Some(message) = refused {
            self.errors.push(Diagnostic::new(message, first.name.span));
            return Vec::new();
        }
        let mut out: Vec<Generic> = Vec::new();
        for p in &f.type_params {
            let name = &p.name.text;
            let taken = name == &f.name.text || self.types.contains_key(name) || self.enums.contains_key(name);
            if out.iter().any(|g| &g.name == name) {
                self.duplicate(&p.name);
                continue;
            } else if !name.starts_with(|c: char| c.is_ascii_uppercase()) {
                let message = format!("the name of a type parameter starts with a capital letter: `{name}`");
                self.errors.push(Diagnostic::new(message, p.name.span));
            } else if taken {
                self.duplicate(&p.name);
            } else {
                self.check_type_name(&p.name);
            }
            let mut constraints = Vec::new();
            for c in &p.constraints {
                let interface = self.is_interface(&c.text).then(|| Kind::interface(&c.text));
                match Kind::named(&c.text).or(interface) {
                    Some(kind) => constraints.push(kind),
                    None => {
                        let message = format!("`{}` is not a constraint or an interface", c.text);
                        self.errors.push(Diagnostic::new(message, c.span));
                    }
                }
            }
            out.push(Generic {
                name: name.clone(),
                constraints,
                def: p.name.span,
            });
        }
        // C++ does not let a parameter shadow a template parameter.
        for p in &f.params {
            if out.iter().any(|g| g.name == p.name.text) {
                let message = format!("`{}` is the name of a type parameter", p.name.text);
                self.errors.push(Diagnostic::new(message, p.name.span));
            }
        }
        out
    }

    pub fn find_qml(&mut self, programs: &[Program]) {
        let own_files = &self.files[self.ctx.own.clone()];
        let tests_alone = own_files.iter().all(|f| f.is_test);
        let own = programs
            .iter()
            .zip(own_files)
            .filter(|(_, f)| !f.is_test || tests_alone);
        self.uses_qml = own.map(|(p, _)| p).any(|p| {
            // Importing a module that runs QML is importing QML.
            let through = |i: &Name| self.ctx.deps.iter().any(|d| d.name == i.text && d.sym.uses_qml);
            let imports = p
                .imports
                .iter()
                .any(|i| i.text == "Qt.Qml" || i.text == "Qt.Quick" || through(i));
            let objects = p
                .items
                .iter()
                .any(|i| matches!(i, Item::Type(t) if attr(&t.attrs, "qml").is_some()));
            imports || objects
        });
    }

    /// QML can call `class.method`: it is `@invokable` or a slot.
    pub fn qml_callable(&self, class: &str, method: &str) -> bool {
        self.ancestors(class).iter().any(|t| {
            t.methods
                .get(method)
                .into_iter()
                .flatten()
                .any(|m| m.is_invokable || m.is_slot)
        })
    }

    /// `class.method`, or a method it overrides, is `@invokable`.
    pub fn is_invokable(&self, class: &str, method: &str) -> bool {
        self.ancestors(class)
            .iter()
            .any(|t| t.methods.get(method).into_iter().flatten().any(|m| m.is_invokable))
    }

    /// A method returns what the methods it overrides, and those that override
    /// it, return.
    pub fn adapt_raw_returns(&mut self) {
        // QML calls these, with plain pointers.
        let own = self.ctx.own.clone();
        if self.uses_qml {
            let types = self
                .types
                .values_mut()
                .filter(|t| !t.is_extern && own.contains(&t.def.file));
            for m in types.flat_map(|t| t.methods.values_mut().flatten()) {
                if m.is_invokable || m.is_slot {
                    Rc::make_mut(m).raw_lists = true;
                }
            }
        }
        // Overrides that would need the C++ of another module to change.
        let mut fixed: Vec<(Span, String)> = Vec::new();
        loop {
            let mut found = HashSet::new();
            for (name, t) in self
                .types
                .iter()
                .filter(|(_, t)| !t.is_extern && own.contains(&t.def.file))
            {
                for m in t.methods.values().flatten() {
                    for base in self.ancestors(name).iter().skip(1) {
                        for b in base.methods.get(&m.name).into_iter().flatten() {
                            if base.is_extern && !b.is_virtual {
                                continue;
                            }
                            if b.raw_return && !m.raw_return || b.raw_lists && !m.raw_lists {
                                found.insert((name.clone(), m.name.clone(), b.raw_lists));
                            }
                            // Another module's C++ does not change.
                            if !base.is_extern && !own.contains(&base.def.file) {
                                if m.raw_return && !b.raw_return || m.raw_lists && !b.raw_lists {
                                    fixed.push((
                                        m.def,
                                        format!(
                                            "`{}` of module `{}` returns a checked reference, and this \
                                         override returns a borrowed one",
                                            m.name,
                                            base.name.split('.').next().unwrap_or_default()
                                        ),
                                    ));
                                }
                                continue;
                            }
                            if m.raw_return && !b.raw_return || m.raw_lists && !b.raw_lists && !base.is_extern {
                                found.insert((base.name.clone(), b.name.clone(), m.raw_lists));
                            }
                        }
                    }
                }
            }
            if found.is_empty() {
                break;
            }
            fixed.clear();
            for (owner, method, lists) in found {
                let Some(own) = self.types.get_mut(&owner).and_then(|t| t.methods.get_mut(&method)) else {
                    continue;
                };
                for m in own {
                    let m = Rc::make_mut(m);
                    m.raw_return = true;
                    m.raw_lists |= lists;
                }
            }
        }
        fixed.sort_by_key(|(at, _)| (at.file, at.start));
        fixed.dedup();
        let errors = fixed.into_iter().map(|(at, message)| Diagnostic::new(message, at));
        self.errors.extend(errors);
    }

    /// Qt returns an owned object as a plain pointer, and so must an override
    /// that Cute declares as `-> owned T`. Calls to it then wrap the pointer
    /// again, as they do for Qt's own method.
    ///
    /// QML cannot take a `cute::Owned` either, so in a program that runs QML
    /// every object method does it.
    pub fn adapt_owned_returns(&mut self) {
        let mut found = Vec::new();
        for (name, t) in self.types.iter().filter(|(_, t)| !t.is_extern && self.is_own(t.def)) {
            for m in t.methods.values().flatten() {
                let from_qt = |a: &&TypeInfo| {
                    let base = a.methods.get(&m.name).into_iter().flatten();
                    a.is_extern
                        && base
                            .into_iter()
                            .any(|b| b.is_virtual && b.ret_ownership != Ownership::Borrowed)
                };
                let for_qml = self.uses_qml && t.kind == TypeKind::Object && !m.is_async;
                let overrides_qt = || self.ancestors(name).iter().skip(1).any(|a| from_qt(&&**a));
                // A method of another module was adapted there, and what
                // overrides it has the same signature.
                let imported = self.ancestors(name).into_iter().skip(1).find_map(|a| {
                    let base = a.methods.get(&m.name)?.first()?;
                    (!a.is_extern && !self.is_own(a.def)).then(|| !base.ret.is_owner())
                });
                if m.ret.is_owner() && imported.unwrap_or_else(|| for_qml || overrides_qt()) {
                    found.push((name.clone(), m.name.clone()));
                }
            }
        }
        for (owner, method) in found {
            let Some(own) = self.types.get_mut(&owner).and_then(|t| t.methods.get_mut(&method)) else {
                continue;
            };
            for m in own {
                let mut adapted = (**m).clone();
                let plain = match &adapted.ret {
                    Ty::Owned(inner) => Some((**inner).clone()),
                    t => t.view_of_owned(),
                };
                if let Some(plain) = plain {
                    adapted.ret = plain;
                    adapted.ret_ownership = Ownership::Owned;
                }
                *m = Rc::new(adapted);
            }
        }
    }

    /// Qt gives the arguments of some virtuals away, `QLayout::addItem` for one.
    /// An override may declare such a parameter `owned`: its callers give the
    /// object up, as they do to Qt, and the body owns it.
    pub fn adapt_owned_params(&mut self) {
        let mut found = Vec::new();
        for (name, t) in self.types.iter().filter(|(_, t)| !t.is_extern && self.is_own(t.def)) {
            for m in t.methods.values().flatten() {
                let owned: Vec<usize> = (0..m.params.len())
                    .filter(|i| {
                        let taken = |b: &Rc<Method>| {
                            b.is_virtual
                                && b.params.len() == m.params.len()
                                && b.params.get(*i).is_some_and(|p| p.transfer)
                        };
                        matches!(m.params[*i].ty, Ty::Owned(_))
                            && self
                                .ancestors(name)
                                .iter()
                                .skip(1)
                                .filter(|a| a.is_extern || !self.is_own(a.def))
                                .any(|a| a.methods.get(&m.name).into_iter().flatten().any(taken))
                    })
                    .collect();
                if !owned.is_empty() {
                    found.push((name.clone(), m.name.clone(), owned));
                }
            }
        }
        for (owner, method, owned) in found {
            let Some(own) = self.types.get_mut(&owner).and_then(|t| t.methods.get_mut(&method)) else {
                continue;
            };
            for m in own {
                let mut adapted = (**m).clone();
                for i in &owned {
                    if let Some(Ty::Owned(inner)) = adapted.params.get(*i).map(|p| p.ty.clone()) {
                        adapted.params[*i].ty = *inner;
                        adapted.params[*i].transfer = true;
                    }
                }
                *m = Rc::new(adapted);
            }
        }
    }

    /// Marks struct methods that leave the struct unchanged as `const`. A method
    /// changes it when it assigns to a field, calls a changing method on a
    /// field, or calls another method that does.
    pub fn mark_const_methods(&mut self, programs: &[Program]) {
        let deps = self.ctx.deps.clone();
        let of = |tests: bool| {
            let used = deps.iter().flat_map(|d| &d.programs).filter(move |_| !tests);
            let files = programs
                .iter()
                .zip(&self.files[self.ctx.own.clone()])
                .filter(move |(_, f)| f.is_test == tests);
            used.chain(files.map(|(p, _)| p))
                .flat_map(|p| &p.items)
                .filter_map(|i| match i {
                    Item::Type(t) if t.kind == TypeKind::Struct && !t.is_extern => Some(&**t),
                    _ => None,
                })
        };
        let app: Vec<&TypeDecl> = of(false).collect();
        let tests: Vec<&TypeDecl> = of(true).collect();
        let mut changing: HashSet<(String, String)> = HashSet::new();
        // The structs of test files come second: they cannot change what the
        // program's own structs do.
        self.find_changing(&app, &mut changing);
        self.find_changing(&tests, &mut changing);
        // Those of a module that is used are marked by its own check.
        let own = self.ctx.own.clone();
        let structs = app.into_iter().chain(tests).filter(|t| own.contains(&t.name.span.file));
        let consts: Vec<(&str, Vec<(String, bool)>)> = structs
            .filter_map(|t| {
                let info = self.types.get(&t.name.text)?;
                let constness =
                    |name: &String| (name.clone(), !changing.contains(&(t.name.text.clone(), name.clone())));
                Some((t.name.text.as_str(), info.methods.keys().map(constness).collect()))
            })
            .collect();
        for (owner, methods) in consts {
            let Some(info) = self.types.get_mut(owner) else {
                continue;
            };
            for (name, is_const) in methods {
                for m in info.methods.get_mut(&name).into_iter().flatten() {
                    Rc::make_mut(m).is_const = is_const;
                }
            }
        }
    }

    /// Adds the methods of `structs` that change `self` to `changing`.
    fn find_changing(&self, structs: &[&TypeDecl], changing: &mut HashSet<(String, String)>) {
        loop {
            let before = changing.len();
            for t in structs {
                for m in &t.methods {
                    let key = (t.name.text.clone(), m.name.text.clone());
                    if changing.contains(&key) {
                        continue;
                    }
                    let mut changes = false;
                    if let Some(body) = &m.body {
                        walk_block(body, &mut |node| {
                            changes |= match node {
                                Node::Assign(target) => self.root_is_field(target, t),
                                Node::Expr(Expr {
                                    kind: ExprKind::Call(callee, args),
                                    ..
                                }) => match &callee.kind {
                                    ExprKind::Ident(name, _) => changing.contains(&(t.name.text.clone(), name.clone())),
                                    ExprKind::Member { obj, name, .. } if self.root_is_field(obj, t) => self
                                        .field_ty(obj, t)
                                        .is_some_and(|ty| self.call_changes(&ty, &name.text, args.len(), changing)),
                                    _ => false,
                                },
                                _ => false,
                            };
                            changes |= self.filled_field(node, t);
                        });
                    }
                    if changes {
                        changing.insert(key);
                    }
                }
            }
            if changing.len() == before {
                break;
            }
        }
    }

    /// A call that gives a field to Qt to fill in changes it too.
    fn filled_field(&self, node: Node, t: &TypeDecl) -> bool {
        let Node::Expr(Expr {
            kind: ExprKind::Call(callee, args),
            ..
        }) = node
        else {
            return false;
        };
        let name = match &callee.kind {
            ExprKind::Member { name, .. } => &name.text,
            ExprKind::Ident(name, _) => name,
            _ => return false,
        };
        let fills = |i: usize| {
            let externs = self.types.values().filter(|t| t.is_extern);
            let methods = externs.filter_map(|t| t.methods.get(name)).flatten();
            let free = self.functions.get(name).filter(|f| f.is_extern);
            methods
                .chain(free)
                .any(|m| m.params.get(i).is_some_and(|p| p.pass.writes()))
        };
        args.iter()
            .enumerate()
            .any(|(i, a)| self.root_is_field(&a.value, t) && fills(i))
    }

    fn root_is_field(&self, e: &Expr, t: &TypeDecl) -> bool {
        match &e.kind {
            ExprKind::SelfExpr => true,
            ExprKind::Ident(name, _) => t.fields.iter().any(|f| f.name.text == *name),
            ExprKind::Member { obj, .. } | ExprKind::Index(obj, _) | ExprKind::Force(obj) => self.root_is_field(obj, t),
            _ => false,
        }
    }

    /// The declared type of a place inside the struct `t`: `self`, a field, or
    /// an element or field of one.
    fn field_ty(&self, e: &Expr, t: &TypeDecl) -> Option<Ty> {
        let field = |owner: &str, name: &str| {
            let fields = &self.types.get(owner)?.fields;
            fields.iter().find(|f| f.name == name).map(|f| f.ty.clone())
        };
        let mut ty = match &e.kind {
            ExprKind::SelfExpr => Ty::Struct(t.name.text.clone()),
            ExprKind::Ident(name, _) => field(&t.name.text, name)?,
            ExprKind::Member { obj, name, .. } => match self.field_ty(obj, t)? {
                Ty::Struct(owner) => field(&owner, &name.text)?,
                _ => return None,
            },
            ExprKind::Index(obj, _) => match self.field_ty(obj, t)? {
                Ty::List(element) => *element,
                Ty::Map(_, value) => *value,
                _ => return None,
            },
            ExprKind::Force(obj) => self.field_ty(obj, t)?,
            _ => return None,
        };
        while let Ty::Optional(inner) = ty {
            ty = *inner;
        }
        Some(ty)
    }

    /// Whether `value.method(..)` changes a value of type `ty` held in a struct.
    /// An object or an instance of a class is only pointed to.
    fn call_changes(&self, ty: &Ty, method: &str, args: usize, changing: &HashSet<(String, String)>) -> bool {
        let class = match ty {
            Ty::Struct(n) if self.types.get(n).is_some_and(|t| !t.is_extern) => {
                return changing.contains(&(n.clone(), method.to_string()));
            }
            Ty::Struct(n) => n.as_str(),
            Ty::String => "String",
            Ty::List(_) => "List",
            Ty::Set(_) => "Set",
            Ty::Map(..) => "Map",
            _ => return false,
        };
        self.changes_receiver(class, method, args)
    }

    /// Whether the bound method changes the value it is called on: every member
    /// overload that takes `args` arguments is non-const in C++.
    pub fn changes_receiver(&self, class: &str, method: &str, args: usize) -> bool {
        let methods = self.methods_of(class, method);
        let members = || methods.iter().filter(|m| !m.is_static);
        let any_fits = members().any(|m| m.takes(args));
        let mut chosen = members().filter(|m| !any_fits || m.takes(args)).peekable();
        chosen.peek().is_some() && chosen.all(|m| !m.is_const)
    }

    /// Every base exists, is an object, and there are no cycles.
    fn check_hierarchy(&mut self) {
        let mut errors = Vec::new();
        for t in self
            .types
            .values()
            .filter(|t| t.kind == TypeKind::Object && !t.is_extern)
        {
            let base = t.base.clone().unwrap_or_default();
            match self.types.get(&base) {
                None => errors.push(Diagnostic::new(format!("unknown base type `{base}`"), t.def)),
                Some(b) if b.kind != TypeKind::Object => {
                    errors.push(Diagnostic::new(format!("`{base}` is not an object type"), t.def));
                }
                Some(_) if self.is_cyclic(&t.name) => {
                    errors.push(Diagnostic::new(format!("`{}` inherits from itself", t.name), t.def));
                }
                Some(b) if b.is_extern && !b.subclass && !self.is_qobject(&t.name) => {
                    let message = if base == "QRunnable" {
                        "`QRunnable` cannot be a base type: a pool thread deletes it; use `await background`"
                            .to_string()
                    } else {
                        format!("`{base}` cannot be a base type: nothing says who deletes its objects")
                    };
                    errors.push(Diagnostic::new(message, t.def));
                }
                Some(_) => {}
            }
        }
        self.errors.extend(errors);
    }

    // ----- type resolution -----

    pub fn resolve(&self, tr: &TypeRef, type_params: &[String]) -> Result<Ty, Diagnostic> {
        let inner = |t: &TypeRef| self.resolve(t, type_params).map(Box::new);
        let fail = |message: String| Err(Diagnostic::new(message, tr.span));
        let base = match &tr.base {
            TypeBase::List(t) => {
                let elem = inner(t)?;
                if matches!(*elem, Ty::WeakClass(_)) {
                    return fail("`weak` for a class works only for a variable, parameter or field".into());
                }
                if *elem == Ty::Unit {
                    return fail("a list of `Unit` holds nothing".into());
                }
                if let Err(message) = self.check_element(&elem, "list") {
                    return fail(message);
                }
                Ty::List(elem)
            }
            TypeBase::Map(k, v) => {
                let key = inner(k)?;
                self.check_key(&key, k.span)?;
                let value = inner(v)?;
                if matches!(*value, Ty::WeakClass(_)) || matches!(*key, Ty::WeakClass(_)) {
                    return fail("`weak` for a class works only for a variable, parameter or field".into());
                }
                if key.is_owner() {
                    return fail("a map key cannot own an object".into());
                }
                if let Err(message) = self.check_element(&value, "map") {
                    return fail(message);
                }
                Ty::Map(key, value)
            }
            TypeBase::Optional(t) => {
                let t = self.resolve(t, type_params)?;
                if t == Ty::Unit {
                    return fail("`Unit` cannot be nullable".into());
                }
                if t.owns_elements() {
                    let what = if matches!(t, Ty::List(_)) {
                        "`[owned T]?` is not allowed; an empty list says the same"
                    } else {
                        "`[K: owned T]?` is not allowed; an empty map says the same"
                    };
                    return fail(what.into());
                }
                t.optional()
            }
            TypeBase::Fn { is_async, params, ret } => {
                let mut types = Vec::new();
                for p in params {
                    let ty = self.resolve(p, type_params)?;
                    if ty.is_owner() {
                        return Err(Diagnostic::new(
                            "a parameter of a function type cannot be `owned`",
                            p.span,
                        ));
                    }
                    if ty == Ty::Unit {
                        return Err(Diagnostic::new("a parameter cannot be `Unit`", p.span));
                    }
                    if self.is_move_only(&ty) {
                        let message = format!("a function value cannot take a `{ty}`, which cannot be copied");
                        return Err(Diagnostic::new(message, p.span));
                    }
                    types.push(ty);
                }
                let ret = match ret {
                    Some(t) => self.resolve(t, type_params)?,
                    None => Ty::Unit,
                };
                Ty::Fn(FnSig::new(*is_async, types, ret))
            }
            TypeBase::Named(name, args) => match (name.as_str(), args.len()) {
                ("Set", 1) => {
                    let elem = inner(&args[0])?;
                    if elem.is_owner() || matches!(*elem, Ty::Weak(_)) {
                        return Err(Diagnostic::new(
                            "a set cannot own or weakly hold objects; use a list",
                            args[0].span,
                        ));
                    }
                    self.check_key(&elem, args[0].span)?;
                    Ty::Set(elem)
                }
                ("Result", 2) => Ty::Result(inner(&args[0])?, inner(&args[1])?),
                // Built-in, unless the program declares the name itself.
                ("Job", 1) if self.is_built_in_name(name) => Ty::Job(inner(&args[0])?),
                ("Stream", 2) if self.is_built_in_name(name) => Ty::Stream(inner(&args[0])?, inner(&args[1])?),
                ("Sink", 1) if self.is_built_in_name(name) => {
                    return fail("`Sink` can only be the type of a function's parameter".into());
                }
                ("Set", _) => return fail("`Set` takes one type argument".into()),
                ("Result", _) => return fail("`Result` takes two type arguments".into()),
                _ => self.resolve_name(name, args, type_params, tr.span)?,
            },
        };
        match tr.kind {
            RefKind::Plain => Ok(base),
            RefKind::Owned if base.object().is_some() => Ok(Ty::Owned(Box::new(base))),
            RefKind::Weak => match &base {
                Ty::Optional(t) => match &**t {
                    Ty::Object(n) if self.is_qobject(n) || self.is_plain(n) => Ok(Ty::Weak(n.clone())),
                    Ty::Object(n) => fail(self.weak_refusal(n)),
                    Ty::Class(..) => Ok(Ty::WeakClass(t.clone())),
                    _ => fail("only object and class types can be `weak`".into()),
                },
                Ty::Object(_) | Ty::Class(..) => {
                    fail("a `weak` reference can become null, so its type needs `?`".into())
                }
                _ => fail("only object types can be `owned`, `child` or `weak`".into()),
            },
            RefKind::Child => fail("`child` is only allowed on fields of an `object`".into()),
            RefKind::Owned
                if matches!(base, Ty::Param(_)) || matches!(&base, Ty::Optional(t) if matches!(**t, Ty::Param(_))) =>
            {
                let name = match &base {
                    Ty::Optional(t) => t.to_string(),
                    t => t.to_string(),
                };
                fail(format!(
                    "`owned {name}` is not supported: `{name}` may not be an object"
                ))
            }
            RefKind::Owned if matches!(base, Ty::List(_) | Ty::Map(..)) => {
                fail("`owned` goes before the element type, as in `[owned T]`".into())
            }
            RefKind::Owned => fail("only object types can be `owned`, `child` or `weak`".into()),
        }
    }

    /// What a list or the values of a map may be, as far as ownership goes.
    /// A value that is moved and never copied, also inside `T?` or a `Result`.
    pub fn is_move_only(&self, ty: &Ty) -> bool {
        match ty {
            Ty::Struct(name) => self.types.get(name).is_some_and(|t| t.ops.move_only),
            Ty::Optional(t) => self.is_move_only(t),
            Ty::Result(ok, err) => self.is_move_only(ok) || self.is_move_only(err),
            _ => false,
        }
    }

    /// The value that cannot be copied which a list, set or map in `ty` holds.
    pub fn held_move_only<'t>(&self, ty: &'t Ty) -> Option<&'t Ty> {
        match ty {
            Ty::List(t) | Ty::Set(t) => self.held_move_only(t).or_else(|| self.is_move_only(t).then_some(&**t)),
            Ty::Map(k, v) => [&**k, &**v]
                .into_iter()
                .find_map(|t| self.held_move_only(t).or_else(|| self.is_move_only(t).then_some(t))),
            Ty::Optional(t) => self.held_move_only(t),
            Ty::Result(ok, err) => self.held_move_only(ok).or_else(|| self.held_move_only(err)),
            // A function value copies its arguments.
            Ty::Fn(sig) | Ty::LocalFn(sig) => sig.params.iter().find(|t| self.is_move_only(t)),
            _ => None,
        }
    }

    fn check_element(&self, elem: &Ty, container: &str) -> Result<(), String> {
        if self.is_move_only(elem) {
            return Err(format!("a {container} cannot hold a `{elem}`, which cannot be copied"));
        }
        if elem.owns_elements() {
            return Err(format!(
                "a {container} cannot hold a list that owns objects; put it in a `class`"
            ));
        }
        match elem {
            Ty::Owned(t) if matches!(**t, Ty::Optional(_)) => {
                Err(format!("the elements of an owned {container} cannot be nullable"))
            }
            _ => Ok(()),
        }
    }

    /// The rules of `[child T]` and `[K: child T]`.
    fn check_child_elements(&self, ty: &Ty, owner: TypeKind, kind: FieldKind) -> Result<(), String> {
        let element = match ty {
            Ty::List(t) | Ty::Map(_, t) => &**t,
            _ => return Ok(()),
        };
        if owner != TypeKind::Object {
            return Err("only an `object` can have `child` fields".into());
        }
        if kind == FieldKind::Prop {
            return Err(
                "a `prop` cannot hold objects that may not be null; hand them out with an `@invokable` method".into(),
            );
        }
        // Also an item, whose parent item deletes it.
        let item = |n: &str| self.is_plain(n) || self.ancestors(n).iter().any(|a| a.subclass);
        match element {
            Ty::Object(n) if self.is_qobject(n) || item(n) => Ok(()),
            Ty::Object(n) => Err(format!(
                "`{n}` is not a QObject, so it cannot be a `child`; use `owned`"
            )),
            Ty::Error => Ok(()),
            t => Err(format!("`child` needs an object type, not `{t}`")),
        }
    }

    /// Whether the generated or bound C++ type has a `qHash`.
    pub fn is_hashable(&self, ty: &Ty, open: &mut HashSet<String>) -> bool {
        match ty {
            Ty::Int | Ty::IntN(_) | Ty::Float | Ty::Float32 | Ty::Bool | Ty::String => true,
            Ty::QtEnum(_) | Ty::Param(_) | Ty::Object(_) => true,
            Ty::List(t) => self.is_hashable(t, open),
            Ty::Struct(n) => self.types.get(n).is_some_and(|t| {
                // A list of the struct itself is as hashable as the rest of it.
                let seen = !open.insert(n.clone());
                t.ops.hash || !t.is_extern && (seen || t.fields.iter().all(|f| self.is_hashable(&f.ty, open)))
            }),
            Ty::Enum(n) => self.enums.get(n).is_some_and(|e| {
                let seen = !open.insert(n.clone());
                let mut fields = e.cases.iter().flat_map(|c| &c.fields);
                seen || fields.all(|(_, t)| self.is_hashable(t, open))
            }),
            _ => false,
        }
    }

    /// Positions of the type parameters of a class that it uses as keys.
    pub fn key_params(&self, class: &str) -> Vec<usize> {
        fn keys<'t>(ty: &'t Ty, out: &mut Vec<&'t Ty>) {
            match ty {
                Ty::Set(t) => out.push(t),
                Ty::Map(k, v) => {
                    out.push(k);
                    keys(v, out);
                }
                Ty::List(t) | Ty::Optional(t) => keys(t, out),
                _ => {}
            }
        }
        let Some(info) = self.types.get(class) else {
            return Vec::new();
        };
        let mut found = Vec::new();
        for f in &info.fields {
            keys(&f.ty, &mut found);
        }
        let is_key = |p: &String| found.iter().any(|t| matches!(t, Ty::Param(n) if n == p));
        let params = info.type_params.iter().enumerate();
        params.filter(|(_, p)| is_key(p)).map(|(i, _)| i).collect()
    }

    /// Keys and set elements need a hash.
    pub fn check_key(&self, ty: &Ty, span: Span) -> Result<(), Diagnostic> {
        if !self.complete {
            self.keys.borrow_mut().push((ty.clone(), span));
            return Ok(());
        }
        let hashable = !ty.is_float() && self.is_hashable(ty, &mut HashSet::new());
        if hashable {
            Ok(())
        } else {
            Err(Diagnostic::new(
                format!("`{ty}` cannot be a map key or set element"),
                span,
            ))
        }
    }

    /// Whether a value of the type holds a function value.
    pub fn carries_fn(&self, ty: &Ty) -> bool {
        self.carries_fn_in(ty, &mut Vec::new())
    }

    fn carries_fn_in(&self, ty: &Ty, seen: &mut Vec<String>) -> bool {
        match ty {
            Ty::Fn(_) | Ty::LocalFn(_) => true,
            Ty::List(t) | Ty::Set(t) | Ty::Optional(t) | Ty::Owned(t) => self.carries_fn_in(t, seen),
            Ty::Map(a, b) | Ty::Result(a, b) => self.carries_fn_in(a, seen) || self.carries_fn_in(b, seen),
            Ty::Class(_, args) => args.iter().any(|t| self.carries_fn_in(t, seen)),
            Ty::Struct(n) | Ty::Enum(n) if !seen.contains(n) => {
                seen.push(n.clone());
                let fields = self
                    .types
                    .get(n)
                    .filter(|t| !t.is_extern)
                    .into_iter()
                    .flat_map(|t| &t.fields);
                let cases = self.enums.get(n).into_iter().flat_map(|e| &e.cases);
                let mut inner = fields
                    .map(|f| f.ty.clone())
                    .chain(cases.flat_map(|c| c.fields.iter().map(|f| f.1.clone())));
                inner.any(|t| self.carries_fn_in(&t, seen))
            }
            _ => false,
        }
    }

    /// moc and QML cannot carry a function value, also not one in a struct.
    fn check_moc_types(&mut self) {
        let mut errors = Vec::new();
        for t in self.types.values().filter(|t| !t.is_extern && self.is_own(t.def)) {
            for f in &t.fields {
                if f.kind == FieldKind::Prop && self.carries_fn(&f.ty) {
                    let message = "a `prop` cannot hold a function value: Qt cannot read one; use `var`";
                    errors.push(Diagnostic::new(message, f.def));
                }
            }
            for s in t.signals.values().flatten() {
                if s.params.iter().any(|p| self.carries_fn(&p.ty)) {
                    let message = "a signal cannot carry a function value: Qt cannot pass one on";
                    errors.push(Diagnostic::new(message, s.def));
                }
            }
        }
        errors.sort_by_key(|d| (d.span.file, d.span.start));
        self.errors.extend(errors);
    }

    /// Whether an importer of the module can put its own code behind a call of
    /// `owner.name`.
    pub fn is_overridable(&self, owner: &str, name: &str) -> bool {
        self.is_interface(owner)
            || self.ancestors(owner).iter().any(|a| {
                a.methods.get(name).is_some_and(|m| m.iter().any(|m| m.is_virtual))
                    || a.interfaces
                        .iter()
                        .filter_map(|i| self.types.get(i))
                        .any(|i| i.methods.contains_key(name))
            })
    }

    /// Whether `owner.name`, or a method it is a version of, is marked
    /// `@background`: every version of it then has to run in a job.
    pub fn marked_background(&self, owner: &str, name: &str) -> bool {
        let marked = |t: &TypeInfo| {
            t.methods
                .get(name)
                .is_some_and(|m| m.iter().any(|m| m.job == Some(true)))
        };
        self.ancestors(owner)
            .iter()
            .any(|a| marked(a) || a.interfaces.iter().filter_map(|i| self.types.get(i)).any(&marked))
            || self.types.get(owner).is_some_and(marked)
    }

    /// Each method that the interfaces of `ty` require, with the one a call
    /// through the interface runs: the type's own or an inherited one. `None`
    /// is a default method of the interface.
    pub fn implementations(&self, ty: &str) -> Vec<(&str, &str, Option<Rc<Method>>)> {
        let mut out = Vec::new();
        for interface in self.ancestors(ty).iter().flat_map(|a| &a.interfaces) {
            let Some(info) = self.types.get(interface) else {
                continue;
            };
            for (name, required) in &info.methods {
                let Some(method) = self.methods_of(ty, name).into_iter().next() else {
                    out.push((interface.as_str(), name.as_str(), None));
                    continue;
                };
                // A given default is declared where the interface declares it.
                let default = required.iter().any(|r| r.def == method.def);
                out.push((interface.as_str(), name.as_str(), (!default).then_some(method)));
            }
        }
        out
    }

    fn is_built_in_name(&self, name: &str) -> bool {
        !self.types.contains_key(name) && !self.enums.contains_key(name)
    }

    /// Whether `==` works on values of this type.
    pub fn comparable(&self, ty: &Ty) -> bool {
        self.comparable_in(ty, &mut Vec::new())
    }

    fn comparable_in(&self, ty: &Ty, seen: &mut Vec<String>) -> bool {
        match ty {
            Ty::Fn(_) | Ty::LocalFn(_) | Ty::Task(_) | Ty::Range | Ty::Unit | Ty::Never => false,
            Ty::Job(_) | Ty::Stream(..) | Ty::Sink(_) => false,
            Ty::WeakClass(_) => false,
            // `Result<Unit, E>` has nothing to compare in its `Ok`.
            Ty::Result(t, e) => [t, e]
                .into_iter()
                .all(|p| **p == Ty::Unit || self.comparable_in(p, seen)),
            Ty::List(t) | Ty::Set(t) | Ty::Optional(t) => self.comparable_in(t, seen),
            Ty::Map(k, v) => self.comparable_in(k, seen) && self.comparable_in(v, seen),
            Ty::Struct(n) | Ty::Enum(n) => {
                if seen.contains(n) {
                    return true;
                }
                seen.push(n.clone());
                match (self.types.get(n), self.enums.get(n)) {
                    (Some(t), _) if t.is_extern => t.ops.eq,
                    (Some(t), _) => t.fields.iter().all(|f| self.comparable_in(&f.ty, seen)),
                    (_, Some(e)) => e
                        .cases
                        .iter()
                        .all(|c| c.fields.iter().all(|(_, t)| self.comparable_in(t, seen))),
                    _ => false,
                }
            }
            _ => true,
        }
    }

    fn resolve_name(&self, name: &str, args: &[TypeRef], type_params: &[String], span: Span) -> Result<Ty, Diagnostic> {
        let fail = |message: String| Err(Diagnostic::new(message, span));
        let expected_args = self.types.get(name).map_or(0, |t| t.type_params.len());
        if args.len() != expected_args {
            return fail(format!(
                "`{name}` takes {expected_args} type arguments, but {} were given",
                args.len()
            ));
        }
        let ty = match name {
            "Int" => Ty::Int,
            "Float" => Ty::Float,
            "Float32" => Ty::Float32,
            "Bool" => Ty::Bool,
            "String" => Ty::String,
            "Unit" => Ty::Unit,
            _ if type_params.iter().any(|p| p == name) => Ty::Param(name.to_string()),
            _ => {
                if let Some((n, _)) = SIZED_INTS.iter().find(|(n, _)| *n == name) {
                    Ty::IntN(n)
                } else if let Some(t) = self.types.get(name) {
                    match t.kind {
                        TypeKind::Struct => Ty::Struct(name.to_string()),
                        TypeKind::Object => Ty::Object(name.to_string()),
                        TypeKind::Interface => Ty::Interface(name.to_string()),
                        TypeKind::Class => {
                            let args: Result<Vec<Ty>, _> = args.iter().map(|a| self.resolve(a, type_params)).collect();
                            let args = args?;
                            if args.iter().any(Ty::is_owner) {
                                return fail("a type argument cannot own objects".into());
                            }
                            Ty::Class(name.to_string(), args)
                        }
                    }
                } else if let Some(e) = self.enums.get(name) {
                    if e.is_extern {
                        Ty::QtEnum(name.to_string())
                    } else {
                        Ty::Enum(name.to_string())
                    }
                } else if let Some(e) = self.flags.get(name) {
                    Ty::Flags(e.clone())
                } else {
                    return fail(format!("unknown type `{name}`"));
                }
            }
        };
        Ok(ty)
    }

    pub fn resolve_reported(&mut self, tr: &TypeRef, type_params: &[String]) -> Ty {
        self.resolve(tr, type_params).unwrap_or_else(|d| {
            self.errors.push(d);
            Ty::Error
        })
    }

    /// Parameter, return and local types: borrowed objects are allowed, but not
    /// inside a container, where they would outlive the call.
    pub fn resolve_param(&mut self, tr: &TypeRef, type_params: &[String]) -> Ty {
        self.resolve_reported(tr, type_params)
    }

    /// The type of a function's parameter, the one place where `Sink` can be
    /// written: a sink is passed down and never kept.
    fn resolve_parameter(&mut self, tr: &TypeRef, type_params: &[String]) -> Ty {
        match &tr.base {
            TypeBase::Named(name, args)
                if name == "Sink" && args.len() == 1 && tr.kind == RefKind::Plain && self.is_built_in_name(name) =>
            {
                Ty::Sink(Box::new(self.resolve_reported(&args[0], type_params)))
            }
            _ => self.resolve_param(tr, type_params),
        }
    }

    /// Types stored inside a value: no object references of any kind.
    fn resolve_storage(&mut self, tr: &TypeRef, type_params: &[String], place: &str) -> Ty {
        let ty = self.resolve_reported(tr, type_params);
        if ty.holds_object() {
            let message = format!("{place} cannot hold a borrowed or owned object; use `weak`");
            self.stored.push((ty.clone(), Diagnostic::new(message, tr.span)));
        }
        ty
    }

    /// In a field, `[T?]` of QObjects is `[weak T?]`, and set elements and
    /// map keys and values are read the same way.
    fn weak_elements(&self, ty: &Ty) -> Ty {
        let element = |t: &Ty| match t {
            Ty::Optional(o) => match &**o {
                Ty::Object(n) if self.is_qobject(n) || self.is_plain(n) => Ty::Weak(n.clone()),
                _ => t.clone(),
            },
            _ => self.weak_elements(t),
        };
        match ty {
            Ty::List(t) => Ty::List(Box::new(element(t))),
            Ty::Set(t) => Ty::Set(Box::new(element(t))),
            Ty::Map(k, v) => Ty::Map(Box::new(element(k)), Box::new(element(v))),
            Ty::Optional(t) => Ty::Optional(Box::new(self.weak_elements(t))),
            _ => ty.clone(),
        }
    }

    /// Reports the stored types that keep an object. A generic class keeps what
    /// its type arguments are only where a field of it, at any depth, has a
    /// value of that parameter's type: a function type only names it.
    fn check_stored(&mut self) {
        let mut stored: HashSet<(String, usize)> = HashSet::new();
        loop {
            let found = stored.len();
            for (name, info) in &self.types {
                for (i, param) in info.type_params.iter().enumerate() {
                    let is_param = |t: &Ty| matches!(t, Ty::Param(p) if p == param);
                    if info.fields.iter().any(|f| keeps(&f.ty, &stored, &is_param)) {
                        stored.insert((name.clone(), i));
                    }
                }
            }
            if stored.len() == found {
                break;
            }
        }
        let is_object = |t: &Ty| matches!(t, Ty::Object(_) | Ty::Owned(_));
        for (ty, error) in std::mem::take(&mut self.stored) {
            if keeps(&ty, &stored, &is_object) {
                self.errors.push(error);
            }
        }
    }

    // ----- queries -----

    fn is_cyclic(&self, name: &str) -> bool {
        let mut seen = HashSet::new();
        let mut next = Some(name);
        while let Some(n) = next {
            if !seen.insert(n) {
                return true;
            }
            next = self.types.get(n).and_then(|t| t.base.as_deref());
        }
        false
    }

    /// The type, its chain of first bases, then their other bases.
    pub fn ancestors(&self, name: &str) -> Vec<&TypeInfo> {
        let mut out: Vec<&TypeInfo> = Vec::new();
        let mut starts = vec![name];
        let mut at = 0;
        while at < starts.len() {
            let mut next = self.types.get(starts[at]);
            while let Some(t) = next.filter(|t| !out.iter().any(|seen| seen.name == t.name)) {
                out.push(t);
                starts.extend(t.also.iter().map(String::as_str));
                next = t.base.as_ref().and_then(|b| self.types.get(b));
            }
            at += 1;
        }
        out
    }

    /// `QThread` or a class that derives from it.
    pub fn is_qt_thread(&self, name: &str) -> bool {
        self.ancestors(name).iter().any(|t| t.name == "QThread" && t.is_extern)
    }

    /// The Qt methods that run code on another thread.
    pub fn starts_thread(&self, m: &Method) -> bool {
        m.is_extern
            && matches!(
                (m.owner.as_str(), m.name.as_str()),
                ("QObject", "moveToThread")
                    | ("QThreadPool", "start" | "tryStart" | "startOnReservedThread")
                    | ("QQuickWindow", "scheduleRenderJob")
            )
    }

    /// An object type of the program without a QObject among its bases.
    pub fn is_plain(&self, name: &str) -> bool {
        self.types
            .get(name)
            .is_some_and(|t| t.kind == TypeKind::Object && !t.is_extern)
            && !self.is_qobject(name)
    }

    /// An object type of the program whose objects Qt's item containers or
    /// scenes may delete: a plain one, or a graphics item that is a QObject.
    pub fn is_item_class(&self, name: &str) -> bool {
        self.is_plain(name)
            || self
                .types
                .get(name)
                .is_some_and(|t| t.kind == TypeKind::Object && !t.is_extern)
                && self.ancestors(name).iter().any(|a| a.name == "QGraphicsItem")
    }

    /// Why no reference to `name`, which is not a QObject, can be `weak`.
    fn weak_refusal(&self, name: &str) -> String {
        if self.ancestors(name).iter().any(|t| t.subclass) {
            format!(
                "`{name}` cannot be `weak`: Qt creates such objects and nothing notices their deletion; \
                 declare a subclass"
            )
        } else {
            format!("`{name}` is not a QObject, so it cannot be `weak`")
        }
    }

    pub fn is_command(&self, name: &str) -> bool {
        self.ancestors(name).iter().any(|t| t.name == "QUndoCommand")
    }

    pub fn is_qobject(&self, name: &str) -> bool {
        self.ancestors(name).iter().any(|t| t.name == "QObject")
    }

    /// Number of steps from `derived` up to `base`.
    /// A value that a painter can paint on, which keeps its address.
    pub fn is_picture(&self, ty: &Ty) -> bool {
        match ty.non_null().as_ref().unwrap_or(ty) {
            Ty::Struct(name) => self.upcast_distance(name, "QPaintDevice").is_some(),
            _ => false,
        }
    }

    pub fn upcast_distance(&self, derived: &str, base: &str) -> Option<u32> {
        self.ancestors(derived)
            .iter()
            .position(|t| t.name == base)
            .map(|d| d as u32)
    }

    pub fn field_of(&self, ty: &str, name: &str) -> Option<Rc<Field>> {
        self.ancestors(ty)
            .iter()
            .find_map(|t| t.fields.iter().find(|f| f.name == name).cloned())
    }

    /// Overloads in the nearest class that declares `name`, as in C++.
    pub fn methods_of(&self, ty: &str, name: &str) -> Vec<Rc<Method>> {
        self.ancestors(ty)
            .iter()
            .find_map(|t| t.methods.get(name).cloned())
            .unwrap_or_default()
    }

    /// The member of `ty` that `word` was probably meant to be, as a
    /// `; did you mean ..` to put after a message, or nothing.
    pub fn did_you_mean(&self, ty: &str, word: &str, methods_only: bool) -> String {
        let names = self.ancestors(ty).into_iter().flat_map(|t| {
            // A private member of another module is not named in messages.
            let theirs = !t.is_extern && !self.is_own(t.def);
            let shown = move |private: bool| !(theirs && private);
            let fields = t
                .fields
                .iter()
                .filter(move |f| !methods_only && shown(f.is_private))
                .map(|f| f.name.as_str());
            let methods = t
                .methods
                .iter()
                .filter(move |(_, all)| all.iter().any(|m| shown(m.is_private)))
                .map(|(name, _)| name.as_str());
            methods.chain(fields)
        });
        nearest(word, names).map_or_else(String::new, |name| format!("; did you mean `{name}`?"))
    }

    pub fn signals_of(&self, ty: &str, name: &str) -> Vec<Rc<Signal>> {
        self.ancestors(ty)
            .iter()
            .find_map(|t| t.signals.get(name).cloned())
            .unwrap_or_default()
    }

    /// `Qt.AlignLeft`, `QFile.ReadOnly` (inherited), `Qt.AlignmentFlag.AlignLeft`.
    pub fn constant(&self, scope: &str, case: &str) -> Option<&EnumInfo> {
        let direct = |scope: &str| self.constants.get(&(scope.to_string(), case.to_string()));
        let name = direct(scope).or_else(|| self.ancestors(scope).iter().find_map(|t| direct(&t.name)))?;
        self.enums.get(name)
    }

    /// Whether `scope` can stand before `.Case`: a type, enum or Qt namespace.
    pub fn is_scope(&self, scope: &str) -> bool {
        self.types.contains_key(scope) || self.enums.contains_key(scope) || self.scopes.contains(scope)
    }

    /// The parameter that takes the Qt parent when constructing `object`.
    pub fn parent_param_type(&self, object: &str) -> Option<Ty> {
        self.ancestors(object).iter().find_map(|t| {
            t.inits
                .iter()
                .find_map(|i| i.params.iter().find(|p| p.parent).map(|p| p.ty.clone()))
        })
    }
}

/// Visits the nodes of a body.
type Walk<'a> = dyn Fn(&mut dyn FnMut(Node)) + 'a;

/// Adds to each caller what the functions it calls have, until nothing changes.
fn spread(sets: &mut HashMap<String, HashSet<String>>, calls: &[(String, String)]) {
    loop {
        let mut changed = false;
        for (caller, callee) in calls {
            let more = sets.get(callee).cloned().unwrap_or_default();
            let known = sets.entry(caller.clone()).or_default();
            let before = known.len();
            known.extend(more);
            changed |= known.len() != before;
        }
        if !changed {
            return;
        }
    }
}
