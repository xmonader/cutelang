//! What the generator knows about the Qt API, in Cute's terms.

use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Copied value.
    Struct,
    /// Used through a pointer.
    Object,
}

#[derive(Clone, Debug)]
pub struct Param {
    pub name: String,
    pub ty: String,
    /// `const T &` in C++, which an override has to repeat.
    pub by_ref: bool,
    /// Cute spelling of the default, or `None` inside when it has none.
    pub default: Option<Option<String>>,
    pub attrs: Vec<String>,
}

#[derive(Clone, Debug, Default)]
pub struct Func {
    pub name: String,
    pub params: Vec<Param>,
    pub ret: Option<String>,
    pub attrs: Vec<String>,
}

impl Func {
    pub fn has(&self, attr: &str) -> bool {
        self.attrs.iter().any(|a| a == attr)
    }

    /// Two C++ overloads with the same key look identical from Cute.
    pub fn key(&self) -> String {
        let types: Vec<&str> = self.params.iter().map(|p| p.ty.trim_end_matches('?')).collect();
        format!("{}({})", self.name, types.join(","))
    }
}

#[derive(Clone, Debug)]
pub struct Prop {
    pub name: String,
    pub ty: String,
    pub attrs: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct Class {
    pub name: String,
    pub cpp: String,
    pub header: String,
    pub module: String,
    pub kind: Kind,
    pub attrs: Vec<String>,
    pub bases: Vec<String>,
    pub inits: Vec<Func>,
    pub props: Vec<Prop>,
    pub fields: Vec<(String, String)>,
    pub signals: Vec<Func>,
    pub methods: Vec<Func>,
}

#[derive(Clone, Debug)]
pub struct Enum {
    pub name: String,
    pub header: String,
    pub module: String,
    pub scoped: bool,
    pub flags: Option<String>,
    pub cases: Vec<String>,
}

#[derive(Default)]
pub struct Api {
    pub classes: BTreeMap<String, Class>,
    pub enums: BTreeMap<String, Enum>,
    /// Free functions by name; each with its module and header.
    pub functions: BTreeMap<String, (String, String, Func)>,
    /// Qt Core's math functions, as `(header, function)`, a name once per type
    /// it takes.
    pub math: Vec<(String, Func)>,
    /// Classes outside Qt Core that convert to `QVariant`, with their module.
    pub variants: BTreeMap<String, String>,
    /// Public functions without a binding: `(module, signature)` to the reason.
    pub skipped: BTreeMap<(String, String), String>,
}

impl Api {
    /// The class and its bases, nearest first.
    pub fn ancestors(&self, name: &str) -> Vec<&Class> {
        let mut out: Vec<&Class> = Vec::new();
        let mut queue = vec![name.to_string()];
        while let Some(next) = queue.pop() {
            if let Some(c) = self.classes.get(&next) {
                if !out.iter().any(|o| o.name == c.name) {
                    out.push(c);
                    queue.extend(c.bases.iter().rev().cloned());
                }
            }
        }
        out
    }
}
