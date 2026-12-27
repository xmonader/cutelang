//! What QML can see of a program: the members of the objects it can reach, and
//! the structs that appear in them.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use crate::ast::*;
use crate::diag::Diagnostic;
use crate::symbols::*;
use crate::types::Ty;

/// Value types that only refer to text or bytes held elsewhere, which QML
/// could keep for longer than they live.
const VIEWS: &[&str] = &[
    "QAnyStringView",
    "QByteArrayView",
    "QLatin1String",
    "QLatin1StringView",
    "QStringView",
    "QUtf8StringView",
];

/// Where a type stands in the interface.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Place {
    /// A property or a struct field, which can have an accessor.
    Stored,
    /// What QML reads: a result, or a signal's argument.
    Out,
    /// What QML passes to a slot or `@invokable`.
    In,
    /// Inside a list, set, map or nullable value.
    Element,
    /// A nullable value or a map that a QML-facing method or signal converts.
    Converted,
}

#[derive(Default)]
pub struct Interface {
    /// Objects of the program that QML can reach.
    pub objects: HashSet<String>,
    /// Structs whose fields QML reads, so they need `Q_GADGET`.
    pub structs: HashSet<String>,
    pub errors: Vec<Diagnostic>,
    /// Method declarations, `(type, name)`, whose Cute code goes by the name
    /// `method_name`, because QML gets a method that converts its values. The
    /// value is there when the declaring type also declares that method.
    pub methods: HashMap<(String, String), Option<Adapter>>,
    /// Signals that have a second, typed form for Cute code. The value says
    /// which arguments of the form QML emits are a `QVariant` to convert.
    pub signals: HashMap<(String, String), Vec<bool>>,
    /// Properties, `(type, name)`, that keep their C++ type because QML cannot
    /// use them, in a type that is only here as a subclass.
    pub hidden: HashSet<(String, String)>,
}

/// The method QML calls in place of one it cannot.
#[derive(Clone)]
pub struct Adapter {
    /// The parameters it takes as a `QVariant` and converts.
    pub converted: Vec<bool>,
}

/// The C++ name of the Cute implementation of an adapted method.
pub fn method_name(name: &str) -> String {
    format!("cute_do_{name}")
}

/// The C++ name of the signal that Cute code connects to.
pub fn signal_name(name: &str) -> String {
    format!("cute_sig_{name}")
}

/// The C++ name of the method that emits both forms of a signal.
pub fn emit_name(name: &str) -> String {
    format!("cute_emit_{name}")
}

/// Whether a list or map holds, at any depth, objects that may be null.
pub fn has_nullable_objects(ty: &Ty) -> bool {
    match ty {
        Ty::Optional(t) => has_nullable_objects(t),
        Ty::List(t) | Ty::Map(_, t) => match &**t {
            Ty::Optional(o) if o.is_pointer() => true,
            t => has_nullable_objects(t),
        },
        _ => false,
    }
}

/// How QML gets at a value of a nullable or map type, which it cannot read.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum View {
    /// `T?` of a value, as a `QVariant` holding the value or null.
    Variant,
    /// `[String: V]`, as a `QVariantMap`.
    Map,
}

/// The accessor a property or struct field of this type needs.
pub fn view(ty: &Ty) -> Option<View> {
    match ty {
        Ty::Optional(t) if !t.is_pointer() => Some(View::Variant),
        Ty::Map(k, _) if **k == Ty::String => Some(View::Map),
        _ => None,
    }
}

/// Whether a value of this type holds an enum of the program. QML passes any
/// number for one, so the interface has to check what it is given.
fn has_enum(ty: &Ty) -> bool {
    match ty {
        Ty::Enum(_) => true,
        Ty::Optional(t) | Ty::List(t) | Ty::Map(_, t) => has_enum(t),
        _ => false,
    }
}

/// The accessor for a place that QML can also write: a property, a struct
/// field, or an argument of a signal. Unlike `view`, it covers enums.
pub fn stored_view(ty: &Ty) -> Option<View> {
    view(ty).or_else(|| has_enum(ty).then_some(View::Variant))
}

/// What to write in place of a type that QML cannot use.
fn instead(ty: &Ty, place: Place) -> &'static str {
    match ty {
        Ty::Set(_) if place == Place::In => "a set that QML passes arrives empty, so use a list `[T]`",
        Ty::Set(_) => "use a list `[T]`",
        Ty::Map(k, _) if **k != Ty::String => "use `[String: V]` and turn the keys into strings",
        Ty::List(t) if matches!(&**t, Ty::Optional(o) if !o.is_pointer()) => "leave the nulls out of the list",
        Ty::Enum(_) => "use an enum without values, and pass the values on their own",
        Ty::Owned(_) => "QML keeps what it passes, so take a borrowed `T`",
        t if t.owns_elements() => "QML keeps what it passes, so take a borrowed `[T]`",
        Ty::Weak(_) => "use `T?`",
        Ty::Result(..) => "return `T?`, or report the error through a signal",
        _ if ty.signature().is_some() => "it cannot hold a function, so declare a signal for it to handle",
        // A type that QML could be given through another one, in a method
        // whose signature is Qt's.
        _ if view(ty).is_some() && matches!(place, Place::In | Place::Out) => {
            "this method replaces one of Qt, so its types cannot change: give it another name"
        }
        _ => "use numbers, `String`, Qt value types, structs, QObjects, or lists of these",
    }
}

struct Walk<'a> {
    sym: &'a Symbols,
    objects: Vec<String>,
    structs: Vec<String>,
    /// The objects that the interface names, as opposed to those it has only
    /// as an ancestor. A subclass of one can arrive where it is named.
    named: HashSet<String>,
    /// Whether the objects being walked are only here as subclasses.
    subclasses: bool,
    hidden_methods: HashSet<(String, String)>,
    out: Interface,
}

pub fn interface(sym: &Symbols, programs: &[Program]) -> Interface {
    if !sym.uses_qml {
        return Interface::default();
    }
    let mut walk = Walk {
        sym,
        objects: Vec::new(),
        structs: Vec::new(),
        named: HashSet::new(),
        subclasses: false,
        hidden_methods: HashSet::new(),
        out: Interface::default(),
    };
    // What a module that is used shows to QML it has decided itself.
    for dep in &sym.ctx.deps {
        let theirs = &dep.facts.interface;
        walk.out.objects.extend(theirs.objects.iter().cloned());
        walk.out.structs.extend(theirs.structs.iter().cloned());
        walk.out.methods.extend(theirs.methods.clone());
        walk.out.signals.extend(theirs.signals.clone());
        walk.out.hidden.extend(theirs.hidden.iter().cloned());
    }
    for item in programs.iter().flat_map(|p| &p.items) {
        let Item::Type(t) = item else { continue };
        let invokable = t.methods.iter().any(|m| attr(&m.attrs, "invokable").is_some());
        if t.kind == TypeKind::Object && (attr(&t.attrs, "qml").is_some() || invokable) {
            walk.object(&t.name.text);
        }
    }
    walk.drain();
    // Everything that was asked for is checked. What derives from it comes
    // along, as far as QML can use it.
    walk.subclasses = true;
    // A module cannot know which of its types an importer gives to QML, so
    // all the public ones come along in the same way.
    if sym.ctx.open() {
        for item in programs.iter().flat_map(|p| &p.items) {
            let Item::Type(t) = item else { continue };
            if t.is_private || !t.type_params.is_empty() {
                continue;
            }
            let name = t.name.text.clone();
            match t.kind {
                TypeKind::Object => walk.object(&name),
                TypeKind::Struct => {
                    walk.member(|w| {
                        w.usable(&Ty::Struct(name), Place::Out);
                    });
                }
                TypeKind::Class | TypeKind::Interface => {}
            }
            walk.drain();
        }
    }
    loop {
        let subclasses = walk.missing_subclasses();
        if subclasses.is_empty() {
            break;
        }
        for name in subclasses {
            walk.object(&name);
        }
        walk.drain();
    }
    walk.adapt();
    walk.out
}

impl Walk<'_> {
    /// Queues an object of the program and the ones it inherits from.
    fn object(&mut self, name: &str) {
        self.named.insert(name.to_string());
        for t in self.sym.ancestors(name) {
            if !t.is_extern && self.sym.is_own(t.def) && self.out.objects.insert(t.name.clone()) {
                self.objects.push(t.name.clone());
            }
        }
    }

    fn drain(&mut self) {
        loop {
            if let Some(name) = self.objects.pop() {
                self.object_members(&name);
            } else if let Some(name) = self.structs.pop() {
                self.struct_fields(&name);
            } else {
                return;
            }
        }
    }

    /// Objects of the program that derive from one the interface names.
    fn missing_subclasses(&self) -> Vec<String> {
        let sym = self.sym;
        let mut out: Vec<String> = sym
            .types
            .iter()
            .filter(|(name, t)| !t.is_extern && t.kind == TypeKind::Object && !self.out.objects.contains(*name))
            .filter(|(_, t)| sym.is_own(t.def))
            .filter(|(name, _)| sym.ancestors(name).iter().any(|a| self.named.contains(&a.name)))
            .map(|(name, _)| name.clone())
            .collect();
        out.sort();
        out
    }

    /// Checks one member. In a subclass that nobody asked for, a member that
    /// QML cannot use is no error: whatever the check found is dropped, and
    /// the result is false.
    fn member(&mut self, check: impl FnOnce(&mut Self)) -> bool {
        if !self.subclasses {
            check(self);
            return true;
        }
        let errors = self.out.errors.len();
        let structs = self.out.structs.clone();
        let objects = self.out.objects.clone();
        let named = self.named.clone();
        let queued = self.objects.len();
        check(self);
        while let Some(name) = self.structs.pop() {
            self.struct_fields(&name);
        }
        if self.out.errors.len() == errors {
            return true;
        }
        self.out.errors.truncate(errors);
        self.out.structs = structs;
        self.out.objects = objects;
        self.named = named;
        self.objects.truncate(queued);
        false
    }

    fn object_members(&mut self, name: &str) {
        let Some(info) = self.sym.types.get(name) else { return };
        for f in info.fields.iter().filter(|f| f.kind == FieldKind::Prop) {
            let what = format!("`{name}.{}`", f.name);
            if !self.member(|w| w.check(&f.ty, Place::Stored, &what, f.def)) {
                self.out.hidden.insert((name.to_string(), f.name.clone()));
            }
        }
        let mut signals: Vec<_> = info.signals.values().flatten().collect();
        signals.sort_by_key(|s| s.def.start);
        for s in signals {
            let adapted = s.params.iter().any(|p| stored_view(&p.ty).is_some());
            let usable = self.member(|w| {
                for p in &s.params {
                    let what = format!("parameter `{}` of `{name}.{}`", p.name, s.name);
                    let place = if stored_view(&p.ty).is_some() {
                        Place::Converted
                    } else {
                        Place::Out
                    };
                    w.check(&p.ty, place, &what, s.def);
                }
            });
            if adapted && usable {
                // In the form QML emits, what it would convert without
                // checking is converted by the interface.
                let converted = s
                    .params
                    .iter()
                    .map(|p| stored_view(&p.ty).is_some() || matches!(p.ty, Ty::List(_)) || self.unchecked(&p.ty))
                    .collect();
                self.out.signals.insert((name.to_string(), s.name.clone()), converted);
            }
        }
        let mut methods: Vec<_> = info.methods.values().flatten().collect();
        methods.sort_by_key(|m| m.def.start);
        for m in methods.into_iter().filter(|m| m.is_invokable || m.is_slot) {
            if !self.member(|w| w.method(name, m)) {
                self.hidden_methods.insert((name.to_string(), m.name.clone()));
            }
        }
    }

    fn method(&mut self, name: &str, m: &Method) {
        // `@invokable async fn` is reported where it is declared.
        if m.is_async {
            if !m.is_invokable {
                let message = "QML cannot wait for an `async fn`, and it can call every slot of this object; \
                               make it a plain `slot fn` that reports through a signal";
                self.error(message.to_string(), m.def);
            }
            return;
        }
        // A Qt method keeps its signature, so it cannot be adapted.
        let fixed = self.overrides_qt(name, &m.name);
        let place = |ty: &Ty, otherwise| {
            if view(ty).is_some() && !fixed {
                Place::Converted
            } else {
                otherwise
            }
        };
        let what = format!("the result of `{name}.{}`", m.name);
        self.check(&m.ret, place(&m.ret, Place::Out), &what, m.def);
        // Slots also serve C++ signals, whose arguments QML never sees; a
        // QML call with the wrong argument already fails loudly.
        for p in &m.params {
            let errors = self.out.errors.len();
            let what = format!("parameter `{}` of `{name}.{}`", p.name, m.name);
            self.check(&p.ty, place(&p.ty, Place::In), &what, m.def);
            if !m.is_invokable && view(&p.ty).is_none() {
                self.out.errors.truncate(errors);
            }
        }
    }

    /// `name.method` replaces or hides a method of Qt.
    fn overrides_qt(&self, name: &str, method: &str) -> bool {
        self.sym
            .ancestors(name)
            .iter()
            .any(|t| t.is_extern && t.methods.contains_key(method))
    }

    /// The topmost type that declares `method`, seen from `name`.
    fn first_declaration(&self, name: &str, method: &str) -> String {
        let chain = self.sym.ancestors(name);
        let first = chain.iter().rev().find(|t| t.methods.contains_key(method));
        first.map_or_else(|| name.to_string(), |t| t.name.clone())
    }

    /// QML converts any value into one of this type, without saying that it
    /// does not fit.
    fn unchecked(&self, ty: &Ty) -> bool {
        match ty {
            Ty::Int | Ty::IntN(_) | Ty::Float | Ty::Float32 | Ty::Bool | Ty::String => true,
            Ty::Enum(_) | Ty::QtEnum(_) | Ty::Flags(_) => true,
            Ty::Struct(n) => self.sym.types.get(n).is_some_and(|t| !t.is_extern),
            _ => false,
        }
    }

    /// Whether the QML-facing method takes this parameter as a `QVariant`.
    fn converts(&mut self, ty: &Ty, invokable: bool) -> bool {
        // A plain slot keeps its scalar types, which C++ signals may be
        // connected to.
        if view(ty).is_some() {
            self.usable(ty, Place::Converted)
        } else if matches!(ty, Ty::List(_)) || has_enum(ty) || self.unchecked(ty) && invokable {
            self.usable(ty, Place::In)
        } else {
            false
        }
    }

    /// Decides which methods get a QML-facing form. A method and its overrides
    /// are one: all of them are renamed, or none.
    fn adapt(&mut self) {
        let sym = self.sym;
        let callable = |m: &Rc<Method>| m.is_invokable || m.is_slot;
        // Whether a declaration that QML can reach is `@invokable`.
        let mut reached: HashMap<(String, String), bool> = HashMap::new();
        for name in &self.out.objects {
            for (method, decls) in &sym.types[name].methods {
                if self.hidden_methods.contains(&(name.clone(), method.clone())) {
                    continue;
                }
                for m in decls.iter().filter(|m| callable(m) && !m.is_async) {
                    if !self.overrides_qt(name, method) {
                        let key = (self.first_declaration(name, method), method.clone());
                        *reached.entry(key).or_default() |= m.is_invokable;
                    }
                }
            }
        }
        for (name, info) in sym.types.iter().filter(|(_, t)| !t.is_extern && sym.is_own(t.def)) {
            for (method, decls) in &info.methods {
                let key = (self.first_declaration(name, method), method.clone());
                // What overrides a method of another module goes by the same
                // name as there.
                if sym
                    .types
                    .get(&key.0)
                    .is_some_and(|t| !t.is_extern && !sym.is_own(t.def))
                {
                    if self.out.methods.contains_key(&key) {
                        self.out.methods.insert((name.clone(), method.clone()), None);
                    }
                    continue;
                }
                let (Some(&invokable), Some(m)) = (reached.get(&key), decls.first()) else {
                    continue;
                };
                let converted: Vec<bool> = m.params.iter().map(|p| self.converts(&p.ty, invokable)).collect();
                if !converted.contains(&true) && view(&m.ret).is_none() {
                    continue;
                }
                let above = sym.ancestors(name);
                let inherited = above
                    .iter()
                    .skip(1)
                    .any(|a| a.methods.get(method).into_iter().flatten().any(callable));
                let declares = callable(m) && self.out.objects.contains(name) && !inherited;
                let adapter = declares.then_some(Adapter { converted });
                self.out.methods.insert((name.clone(), method.clone()), adapter);
            }
        }
    }

    fn struct_fields(&mut self, name: &str) {
        let Some(info) = self.sym.types.get(name) else { return };
        for f in info.fields.iter().filter(|f| !f.is_private) {
            if f.getter != f.name {
                // Keywords are not the only such names: `main` or `std` are taken too.
                let why = if f.getter == cpp_name(&f.name) {
                    format!(
                        "C++ reserves the name `{}`, so the field is `{}` there; rename it",
                        f.name, f.getter
                    )
                } else {
                    format!("`@getter` calls it `{}` in C++; leave out the `@getter`", f.getter)
                };
                let message = format!("`{name}.{}` cannot be read from QML, because {why}", f.name);
                self.error(message, f.def);
            }
            self.check(&f.ty, Place::Stored, &format!("`{name}.{}`", f.name), f.def);
        }
    }

    fn error(&mut self, message: String, at: Span) {
        self.out.errors.push(Diagnostic::new(message, at));
    }

    /// Reports a type that QML cannot use, and follows the objects and structs
    /// that a usable one mentions.
    fn check(&mut self, ty: &Ty, place: Place, what: &str, at: Span) {
        if !self.usable(ty, place) {
            if let Some((name, module)) = self.unexposed(ty) {
                let message = format!("{what} shows `{name}` to QML, so module `{module}` needs `import Qt.Qml`");
                self.error(message, at);
                return;
            }
            let hint = instead(ty, place);
            self.error(format!("{what} has the type `{ty}`, which QML cannot use; {hint}"), at);
        }
    }

    /// An object or struct in `ty` that its module did not prepare for QML.
    fn unexposed(&self, ty: &Ty) -> Option<(String, String)> {
        match ty {
            Ty::Object(n) | Ty::Weak(n) | Ty::Struct(n) => {
                let module = self.sym.module_of(n)?;
                let shown = self.out.objects.contains(n) || self.out.structs.contains(n);
                (!shown).then(|| (crate::resolve::local(n).to_string(), module.to_string()))
            }
            Ty::Optional(t) | Ty::List(t) | Ty::Set(t) | Ty::Owned(t) => self.unexposed(t),
            Ty::Map(k, v) => self.unexposed(k).or_else(|| self.unexposed(v)),
            _ => None,
        }
    }

    fn usable(&mut self, ty: &Ty, place: Place) -> bool {
        match ty {
            Ty::Error | Ty::Never | Ty::Unit => true,
            Ty::Int | Ty::IntN(_) | Ty::Float | Ty::Float32 | Ty::Bool | Ty::String => true,
            Ty::QtEnum(_) | Ty::Flags(_) => true,
            // A data enum is a `std::variant`.
            Ty::Enum(n) => self.sym.enums.get(n).is_some_and(|e| e.is_plain()),
            Ty::Struct(n) => match self.sym.types.get(n) {
                // The bindings only call a type a struct when it can be copied.
                // QML also has to be able to create one.
                Some(t) if t.is_extern => {
                    let creatable = t.inits.iter().any(|i| i.params.iter().all(|p| p.optional));
                    creatable && !VIEWS.contains(&t.cpp_name.as_str())
                }
                Some(t) if !self.sym.is_own(t.def) => self.out.structs.contains(n),
                Some(_) => {
                    if self.out.structs.insert(n.clone()) {
                        self.structs.push(n.clone());
                    }
                    true
                }
                None => false,
            },
            Ty::Object(n) => {
                self.object(n);
                self.sym.is_qobject(n) && self.unexposed(ty).is_none()
            }
            Ty::Weak(n) => {
                self.object(n);
                place == Place::Stored && self.sym.is_qobject(n)
            }
            Ty::List(t) => self.usable(t, Place::Element),
            // QML reads a set as an array, but converts no array into a set.
            Ty::Set(t) => place == Place::Out && self.usable(t, Place::Element),
            Ty::Optional(t) if t.is_pointer() => self.usable(t, place),
            Ty::Optional(t) => matches!(place, Place::Stored | Place::Converted) && self.usable(t, Place::Element),
            Ty::Map(k, v) => {
                matches!(place, Place::Stored | Place::Converted) && **k == Ty::String && self.usable(v, Place::Element)
            }
            _ => false,
        }
    }
}
