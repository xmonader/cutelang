//! What QML can see of a program: the members of the objects it can reach, and
//! the structs that appear in them.

use std::collections::HashSet;

use crate::ast::*;
use crate::symbols::*;
use crate::types::Ty;

#[derive(Default)]
pub struct Interface {
    /// Objects of the program that QML can reach.
    pub objects: HashSet<String>,
    /// Structs whose fields QML reads, so they need `Q_GADGET`.
    pub structs: HashSet<String>,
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
            self.reach(&f.ty);
        }
        for s in info.signals.values().flatten() {
            for p in &s.params {
                self.reach(&p.ty);
            }
        }
        for m in info.methods.values().flatten().filter(|m| m.is_invokable || m.is_slot) {
            self.reach(&m.ret);
            for p in &m.params {
                self.reach(&p.ty);
            }
        }
    }

    fn struct_fields(&mut self, name: &str) {
        let Some(info) = self.sym.types.get(name) else { return };
        for f in &info.fields {
            self.reach(&f.ty);
        }
    }

    /// Follows the objects and structs that a type mentions.
    fn reach(&mut self, ty: &Ty) {
        match ty {
            Ty::Struct(n) => {
                if self.sym.types.get(n).is_some_and(|t| !t.is_extern) && self.out.structs.insert(n.clone()) {
                    self.structs.push(n.clone());
                }
            }
            Ty::Object(n) | Ty::Weak(n) => self.object(n),
            Ty::List(t) | Ty::Set(t) | Ty::Optional(t) | Ty::Owned(t) => self.reach(t),
            Ty::Map(_, v) => self.reach(v),
            _ => {}
        }
    }
}
