//! What QML can see of a program: the members of the objects it can reach, and
//! the structs that appear in them.

use std::collections::HashSet;

use crate::ast::*;
use crate::diag::Diagnostic;
use crate::symbols::*;
use crate::types::Ty;

/// Value types of Qt that QML knows.
const QT_VALUES: &[&str] = &[
    "QByteArray",
    "QColor",
    "QDate",
    "QDateTime",
    "QEasingCurve",
    "QFont",
    "QJsonArray",
    "QJsonObject",
    "QJsonValue",
    "QLocale",
    "QMatrix4x4",
    "QModelIndex",
    "QPersistentModelIndex",
    "QPoint",
    "QPointF",
    "QQuaternion",
    "QRect",
    "QRectF",
    "QRegularExpression",
    "QSize",
    "QSizeF",
    "QTime",
    "QUrl",
    "QVariant",
    "QVector2D",
    "QVector3D",
    "QVector4D",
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
}

#[derive(Default)]
pub struct Interface {
    /// Objects of the program that QML can reach.
    pub objects: HashSet<String>,
    /// Structs whose fields QML reads, so they need `Q_GADGET`.
    pub structs: HashSet<String>,
    pub errors: Vec<Diagnostic>,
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

struct Walk<'a> {
    sym: &'a Symbols,
    objects: Vec<String>,
    structs: Vec<String>,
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
        out: Interface::default(),
    };
    for item in programs.iter().flat_map(|p| &p.items) {
        let Item::Type(t) = item else { continue };
        let invokable = t.methods.iter().any(|m| attr(&m.attrs, "invokable").is_some());
        if t.kind == TypeKind::Object && (attr(&t.attrs, "qml").is_some() || invokable) {
            walk.object(&t.name.text);
        }
    }
    loop {
        if let Some(name) = walk.objects.pop() {
            walk.object_members(&name);
        } else if let Some(name) = walk.structs.pop() {
            walk.struct_fields(&name);
        } else {
            return walk.out;
        }
    }
}

impl Walk<'_> {
    /// Queues an object of the program and the ones it inherits from.
    fn object(&mut self, name: &str) {
        for t in self.sym.ancestors(name) {
            if !t.is_extern && self.out.objects.insert(t.name.clone()) {
                self.objects.push(t.name.clone());
            }
        }
    }

    fn object_members(&mut self, name: &str) {
        let Some(info) = self.sym.types.get(name) else { return };
        for f in info.fields.iter().filter(|f| f.kind == FieldKind::Prop) {
            self.check(&f.ty, Place::Stored, &format!("`{name}.{}`", f.name), f.def);
        }
        let mut signals: Vec<_> = info.signals.values().flatten().collect();
        signals.sort_by_key(|s| s.def.start);
        for s in signals {
            for p in &s.params {
                let what = format!("parameter `{}` of `{name}.{}`", p.name, s.name);
                self.check(&p.ty, Place::Out, &what, s.def);
            }
        }
        let mut methods: Vec<_> = info.methods.values().flatten().collect();
        methods.sort_by_key(|m| m.def.start);
        for m in methods.into_iter().filter(|m| m.is_invokable || m.is_slot) {
            // `@invokable async fn` is reported where it is declared.
            if m.is_async {
                if !m.is_invokable {
                    let message = "QML cannot wait for an `async fn`, and it can call every slot of this object";
                    self.error(message.to_string(), m.def);
                }
                continue;
            }
            self.check(&m.ret, Place::Out, &format!("the result of `{name}.{}`", m.name), m.def);
            // Slots also serve C++ signals, whose arguments QML never sees; a
            // QML call with the wrong argument already fails loudly.
            let errors = self.out.errors.len();
            for p in &m.params {
                let what = format!("parameter `{}` of `{name}.{}`", p.name, m.name);
                self.check(&p.ty, Place::In, &what, m.def);
            }
            if !m.is_invokable {
                self.out.errors.truncate(errors);
            }
        }
    }

    fn struct_fields(&mut self, name: &str) {
        let Some(info) = self.sym.types.get(name) else { return };
        for f in info.fields.iter().filter(|f| !f.is_private) {
            if f.getter != f.name {
                let message = format!(
                    "`{name}.{}` cannot be read from QML, because it is a C++ keyword; rename it",
                    f.name
                );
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
            let passed = matches!(place, Place::In | Place::Out);
            let hint = match view(ty) {
                Some(View::Variant) if passed => "; a nullable value reaches QML only as a property",
                Some(View::Map) if passed => "; a map reaches QML only as a property",
                _ if matches!(ty, Ty::Set(_)) => "; a set that QML passes arrives empty, so use a list",
                _ => "",
            };
            self.error(format!("{what} has the type `{ty}`, which QML cannot use{hint}"), at);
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
                Some(t) if t.is_extern => QT_VALUES.contains(&t.cpp_name.as_str()),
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
                self.sym.is_qobject(n)
            }
            Ty::Weak(n) => {
                self.object(n);
                place == Place::Stored && self.sym.is_qobject(n)
            }
            Ty::List(t) => self.usable(t, Place::Element),
            // QML reads a set as an array, but converts no array into a set.
            Ty::Set(t) => place == Place::Out && self.usable(t, Place::Element),
            Ty::Optional(t) if t.is_pointer() => self.usable(t, place),
            Ty::Optional(t) => place == Place::Stored && self.usable(t, Place::Element),
            Ty::Map(k, v) => place == Place::Stored && **k == Ty::String && self.usable(v, Place::Element),
            _ => false,
        }
    }
}
