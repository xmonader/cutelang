use std::collections::{HashMap, HashSet};
use std::path::Path;

use crate::ast::*;
use crate::parser::Parser;
use crate::types::Ty;

#[derive(Clone, Debug)]
pub struct PropInfo {
    pub name: String,
    pub ty: Ty,
    pub getter: String,
    pub setter: String,
    pub notify: Option<String>,
}

#[derive(Clone, Debug)]
pub struct ParamInfo {
    pub name: String,
    pub ty: Ty,
    pub has_default: bool,
    pub transfer: bool,
    pub parent: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum OwnedKind {
    Normal,
    DeleteLater,
}

#[derive(Clone, Debug)]
pub struct MethodInfo {
    pub name: String,
    pub params: Vec<ParamInfo>,
    pub ret: Ty,
    pub ret_owned: Option<OwnedKind>,
    pub is_static: bool,
    pub is_const: bool,
    pub transfer_self: bool,
    pub tree_child: bool,
}

#[derive(Clone, Debug)]
pub struct SignalInfo {
    pub name: String,
    pub params: Vec<ParamInfo>,
}

#[derive(Clone, Debug)]
pub struct InitInfo {
    pub params: Vec<ParamInfo>,
}

#[derive(Clone, Debug)]
pub struct ClassInfo {
    pub name: String,
    pub base: Option<String>,
    pub is_extern: bool,
    pub props: HashMap<String, PropInfo>,
    pub methods: HashMap<String, Vec<MethodInfo>>,
    pub signals: HashMap<String, SignalInfo>,
    pub inits: Vec<InitInfo>,
}

#[derive(Clone, Debug)]
pub struct ValueInfo {
    pub name: String,
    pub methods: HashMap<String, Vec<MethodInfo>>,
    pub inits: Vec<InitInfo>,
}

#[derive(Clone, Debug)]
pub struct EnumCaseInfo {
    pub name: String,
    pub fields: Vec<(String, Ty)>,
}

#[derive(Clone, Debug)]
pub struct EnumInfo {
    pub name: String,
    pub cpp_name: String,
    pub cases: Vec<EnumCaseInfo>,
    pub is_plain: bool,
    pub is_extern: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Bindings {
    pub classes: HashMap<String, ClassInfo>,
    pub values: HashMap<String, ValueInfo>,
    pub enums: HashMap<String, EnumInfo>,
}

impl Bindings {
    pub fn load(dir: &Path, imports: &[String]) -> Result<Bindings, String> {
        let mut files = vec!["QtCore.qapi".to_string()];
        for import in imports {
            let name = match import.as_str() {
                "Qt.Core" => None,
                "Qt.Widgets" => Some("QtWidgets.qapi"),
                "Qt.Network" => Some("QtNetwork.qapi"),
                "Qt.Quick" | "Qt.Qml" => Some("QtQuick.qapi"),
                _ => None,
            };
            if let Some(name) = name {
                if !files.iter().any(|f| f == name) {
                    files.push(name.to_string());
                }
            }
        }
        let mut programs = Vec::new();
        for file in files {
            let path = dir.join(&file);
            let src =
                std::fs::read_to_string(&path).map_err(|e| format!("cannot read binding {}: {}", path.display(), e))?;
            let mut parser = Parser::new(&src).map_err(|(m, s)| format!("{}:{}: {}", file, s.line, m))?;
            let program = parser
                .parse_program()
                .map_err(|(m, s)| format!("{}:{}: {}", file, s.line, m))?;
            programs.push(program);
        }

        let mut class_names = HashSet::new();
        let mut value_names = HashSet::new();
        let mut enum_names = HashSet::new();
        for program in &programs {
            for item in &program.items {
                match item {
                    Item::Object(o) if o.is_extern => {
                        class_names.insert(o.name.clone());
                    }
                    Item::Struct(s) if s.is_extern => {
                        value_names.insert(s.name.clone());
                    }
                    Item::Enum(e) if e.is_extern => {
                        enum_names.insert(e.name.clone());
                    }
                    _ => {}
                }
            }
        }

        let mut bindings = Bindings::default();

        // Enums first, since member types can refer to them.
        for program in &programs {
            for item in &program.items {
                if let Item::Enum(e) = item {
                    if !e.is_extern {
                        continue;
                    }
                    let cpp_name = e.name.replace('.', "::");
                    let cases = e
                        .cases
                        .iter()
                        .map(|case| EnumCaseInfo {
                            name: case.name.clone(),
                            fields: case
                                .fields
                                .iter()
                                .map(|(n, t)| (n.clone(), resolve_type(t, &class_names, &enum_names, &value_names)))
                                .collect(),
                        })
                        .collect();
                    bindings.enums.insert(
                        e.name.clone(),
                        EnumInfo {
                            name: e.name.clone(),
                            cpp_name,
                            cases,
                            is_plain: true,
                            is_extern: true,
                        },
                    );
                }
            }
        }

        for program in &programs {
            for item in &program.items {
                match item {
                    Item::Object(o) if o.is_extern => {
                        let mut info = ClassInfo {
                            name: o.name.clone(),
                            base: o.base.clone(),
                            is_extern: true,
                            props: HashMap::new(),
                            methods: HashMap::new(),
                            signals: HashMap::new(),
                            inits: Vec::new(),
                        };
                        for member in &o.members {
                            match member {
                                ObjectMember::Prop { name, ty, attrs, .. } => {
                                    let prop_ty = resolve_type(ty, &class_names, &enum_names, &value_names);
                                    let getter = attr_value(attrs, "getter").unwrap_or_else(|| name.clone());
                                    let setter = attr_value(attrs, "setter")
                                        .unwrap_or_else(|| format!("set{}", capitalize(name)));
                                    let notify = attr_value(attrs, "notify");
                                    info.props.insert(
                                        name.clone(),
                                        PropInfo {
                                            name: name.clone(),
                                            ty: prop_ty,
                                            getter,
                                            setter,
                                            notify,
                                        },
                                    );
                                }
                                ObjectMember::Method(f) => {
                                    let m = method_info(f, &class_names, &enum_names, &value_names);
                                    info.methods.entry(m.name.clone()).or_default().push(m);
                                }
                                ObjectMember::Signal { name, params, .. } => {
                                    let ps = params
                                        .iter()
                                        .map(|p| param_info(p, &class_names, &enum_names, &value_names))
                                        .collect();
                                    info.signals.insert(
                                        name.clone(),
                                        SignalInfo {
                                            name: name.clone(),
                                            params: ps,
                                        },
                                    );
                                }
                                ObjectMember::Init { params, .. } => {
                                    let ps = params
                                        .iter()
                                        .map(|p| param_info(p, &class_names, &enum_names, &value_names))
                                        .collect();
                                    info.inits.push(InitInfo { params: ps });
                                }
                                _ => {}
                            }
                        }
                        bindings.classes.insert(o.name.clone(), info);
                    }
                    Item::Struct(s) if s.is_extern => {
                        let mut info = ValueInfo {
                            name: s.name.clone(),
                            methods: HashMap::new(),
                            inits: Vec::new(),
                        };
                        for f in &s.methods {
                            if f.name == "__init__" {
                                let ps: Vec<ParamInfo> = f
                                    .params
                                    .iter()
                                    .map(|p| param_info(p, &class_names, &enum_names, &value_names))
                                    .collect();
                                info.inits.push(InitInfo { params: ps });
                                continue;
                            }
                            let m = method_info(f, &class_names, &enum_names, &value_names);
                            info.methods.entry(m.name.clone()).or_default().push(m);
                        }
                        // qapi value types have no init blocks; constructors are implicit.
                        bindings.values.insert(s.name.clone(), info);
                    }
                    _ => {}
                }
            }
        }
        Ok(bindings)
    }

    pub fn class(&self, name: &str) -> Option<&ClassInfo> {
        self.classes.get(name)
    }

    pub fn is_qobject(&self, name: &str) -> bool {
        let mut current = Some(name.to_string());
        let mut guard = 0;
        while let Some(cur) = current {
            if cur == "QObject" {
                return true;
            }
            guard += 1;
            if guard > 64 {
                return false;
            }
            current = self.classes.get(&cur).and_then(|c| c.base.clone());
        }
        false
    }

    pub fn find_prop(&self, class: &str, name: &str) -> Option<PropInfo> {
        let mut current = Some(class.to_string());
        let mut guard = 0;
        while let Some(cur) = current {
            if let Some(c) = self.classes.get(&cur) {
                if let Some(p) = c.props.get(name) {
                    return Some(p.clone());
                }
                current = c.base.clone();
            } else {
                return None;
            }
            guard += 1;
            if guard > 64 {
                return None;
            }
        }
        None
    }

    pub fn find_method(&self, class: &str, name: &str) -> Option<MethodInfo> {
        let mut current = Some(class.to_string());
        let mut guard = 0;
        while let Some(cur) = current {
            if let Some(c) = self.classes.get(&cur) {
                if let Some(ms) = c.methods.get(name) {
                    if let Some(m) = ms.first() {
                        return Some(m.clone());
                    }
                }
                current = c.base.clone();
            } else {
                return None;
            }
            guard += 1;
            if guard > 64 {
                return None;
            }
        }
        None
    }

    pub fn find_signal(&self, class: &str, name: &str) -> Option<SignalInfo> {
        let mut current = Some(class.to_string());
        let mut guard = 0;
        while let Some(cur) = current {
            if let Some(c) = self.classes.get(&cur) {
                if let Some(s) = c.signals.get(name) {
                    return Some(s.clone());
                }
                current = c.base.clone();
            } else {
                return None;
            }
            guard += 1;
            if guard > 64 {
                return None;
            }
        }
        None
    }

    pub fn find_value_method(&self, value: &str, name: &str) -> Option<MethodInfo> {
        self.values
            .get(value)
            .and_then(|v| v.methods.get(name))
            .and_then(|ms| ms.first().cloned())
    }

    pub fn enum_for_constant(&self, path: &[String]) -> Option<(EnumInfo, String)> {
        if path.len() < 2 {
            return None;
        }
        let qualifier = &path[..path.len() - 1];
        let case = path.last().unwrap();
        let joined = qualifier.join(".");
        for info in self.enums.values() {
            if info.name == joined
                || info.name.starts_with(&(joined.clone() + "."))
                || info.cpp_name == qualifier.join("::")
            {
                if info.cases.iter().any(|c| &c.name == case) {
                    return Some((info.clone(), case.clone()));
                }
            }
        }
        // Also accept enum name followed by case where the enum has a dotted name:
        // QNetworkReply.NoError -> QNetworkReply.NetworkError
        if qualifier.len() == 1 {
            for info in self.enums.values() {
                if info.name.starts_with(&(qualifier[0].clone() + ".")) && info.cases.iter().any(|c| &c.name == case) {
                    return Some((info.clone(), case.clone()));
                }
            }
        }
        None
    }
}

pub fn resolve_type(tr: &TypeRef, classes: &HashSet<String>, enums: &HashSet<String>, values: &HashSet<String>) -> Ty {
    let ty = resolve_base(&tr.base, classes, enums, values);
    match tr.kind {
        RefKind::Plain => ty,
        RefKind::Owned => Ty::Owned(Box::new(ty)),
        RefKind::Child => Ty::Child(Box::new(ty)),
        RefKind::Weak => {
            let inner = match ty {
                Ty::Optional(inner) => *inner,
                Ty::Object { name, .. } => Ty::Object { name, nullable: true },
                other => other,
            };
            Ty::Weak(Box::new(inner))
        }
    }
}

fn make_optional(ty: Ty) -> Ty {
    match ty {
        Ty::Object { name, .. } => Ty::Object { name, nullable: true },
        other => Ty::Optional(Box::new(other)),
    }
}

fn resolve_base(base: &TypeBase, classes: &HashSet<String>, enums: &HashSet<String>, values: &HashSet<String>) -> Ty {
    match base {
        TypeBase::Named { name, .. } => match name.as_str() {
            "Int" => Ty::Int,
            "Int32" => Ty::Int32,
            "Float" => Ty::Float,
            "Bool" => Ty::Bool,
            "String" => Ty::String,
            "Unit" | "Void" => Ty::Unit,
            _ => {
                if classes.contains(name) {
                    Ty::Object {
                        name: name.clone(),
                        nullable: false,
                    }
                } else if enums.contains(name) {
                    Ty::QtEnum(name.replace('.', "::"))
                } else if values.contains(name) {
                    Ty::Value(name.clone())
                } else if name.contains('.') {
                    Ty::QtEnum(name.replace('.', "::"))
                } else {
                    Ty::Unknown
                }
            }
        },
        TypeBase::List(inner) => Ty::List(Box::new(resolve_type(inner, classes, enums, values))),
        TypeBase::Map(k, v) => Ty::Map(
            Box::new(resolve_type(k, classes, enums, values)),
            Box::new(resolve_type(v, classes, enums, values)),
        ),
        TypeBase::Set(inner) => Ty::Set(Box::new(resolve_type(inner, classes, enums, values))),
        TypeBase::Optional(inner) => make_optional(resolve_type(inner, classes, enums, values)),
        TypeBase::Result(t, e) => Ty::Result(
            Box::new(resolve_type(t, classes, enums, values)),
            Box::new(resolve_type(e, classes, enums, values)),
        ),
    }
}

fn method_info(f: &FnDecl, classes: &HashSet<String>, enums: &HashSet<String>, values: &HashSet<String>) -> MethodInfo {
    let params = f.params.iter().map(|p| param_info(p, classes, enums, values)).collect();
    let ret = f
        .ret
        .as_ref()
        .map(|t| resolve_type(t, classes, enums, values))
        .unwrap_or(Ty::Unit);
    let ret_owned = if attr_present(&f.attrs, "owned") {
        if attr_value(&f.attrs, "owned").as_deref() == Some("deleteLater")
            || attr_has_positional(&f.attrs, "owned", "deleteLater")
        {
            Some(OwnedKind::DeleteLater)
        } else {
            Some(OwnedKind::Normal)
        }
    } else {
        None
    };
    MethodInfo {
        name: f.name.clone(),
        params,
        ret,
        ret_owned,
        is_static: attr_present(&f.attrs, "static"),
        is_const: attr_present(&f.attrs, "const"),
        transfer_self: attr_present(&f.attrs, "transfer_self"),
        tree_child: attr_present(&f.attrs, "tree_child"),
    }
}

fn param_info(p: &Param, classes: &HashSet<String>, enums: &HashSet<String>, values: &HashSet<String>) -> ParamInfo {
    ParamInfo {
        name: p.name.clone(),
        ty: resolve_type(&p.ty, classes, enums, values),
        has_default: p.default.is_some(),
        transfer: attr_present(&p.attrs, "transfer"),
        parent: attr_present(&p.attrs, "parent"),
    }
}

pub fn attr_present(attrs: &[Attr], name: &str) -> bool {
    attrs.iter().any(|a| a.name == name)
}

pub fn attr_value(attrs: &[Attr], name: &str) -> Option<String> {
    let attr = attrs.iter().find(|a| a.name == name)?;
    if let Some(arg) = attr.args.iter().find(|a| a.name.is_some()) {
        return Some(arg.value.clone());
    }
    attr.args.first().map(|a| a.value.clone())
}

pub fn attr_has_positional(attrs: &[Attr], name: &str, value: &str) -> bool {
    attrs
        .iter()
        .find(|a| a.name == name)
        .map(|a| a.args.iter().any(|arg| arg.name.is_none() && arg.value == value))
        .unwrap_or(false)
}

fn capitalize(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}
