use std::collections::{HashMap, HashSet};

use crate::ast::*;
use crate::bindings::{attr_present, MethodInfo, OwnedKind};
use crate::checker::{MethodRes, Symbols};
use crate::types::Ty;

pub fn emit_program(program: &Program, sym: &Symbols, stem: &str) -> (String, String) {
    let mut e = Emitter { sym, tmp: 0 };
    let guard = format!("CUTE_GEN_{}_H", stem.to_uppercase().replace('-', "_"));
    let mut header = String::new();
    header.push_str("#pragma once\n");
    header.push_str(&format!("#ifndef {guard}\n#define {guard}\n"));
    e.emit_includes(program, &mut header);
    let mut body = String::new();
    for item in &program.items {
        if let Item::Enum(en) = item {
            if !en.is_extern {
                e.emit_enum_decl(en, &mut body);
            }
        }
    }
    for item in &program.items {
        if let Item::Struct(st) = item {
            if !st.is_extern {
                e.emit_struct_decl(st, &mut body);
            }
        }
    }
    for item in &program.items {
        if let Item::Object(o) = item {
            if !o.is_extern {
                e.emit_object_decl(o, &mut body);
            }
        }
    }
    for item in &program.items {
        if let Item::Fn(f) = item {
            if f.name != "main" {
                e.emit_fn_prototype(f, &mut body);
            }
        }
    }
    header.push_str(&body);
    header.push_str(&format!("\n#endif // {guard}\n"));

    let mut cpp = String::new();
    cpp.push_str(&format!("#include \"{stem}.h\"\n\n"));
    for item in &program.items {
        if let Item::Struct(st) = item {
            if !st.is_extern {
                for m in &st.methods {
                    e.emit_struct_method_def(st, m, &mut cpp);
                }
            }
        }
    }
    for item in &program.items {
        if let Item::Object(o) = item {
            if !o.is_extern {
                e.emit_object_defs(o, program, &mut cpp);
            }
        }
    }
    for item in &program.items {
        if let Item::Fn(f) = item {
            if f.name != "main" {
                e.emit_fn_def(f, None, &mut cpp);
            }
        }
    }
    if let Some(main_fn) = program.items.iter().find_map(|it| match it {
        Item::Fn(f) if f.name == "main" => Some(f),
        _ => None,
    }) {
        e.emit_main(main_fn, &mut cpp);
    }
    (header, cpp)
}

struct Emitter<'a> {
    sym: &'a Symbols,
    tmp: usize,
}

#[derive(Clone, Default)]
struct EmitEnv {
    scopes: Vec<HashSet<String>>,
    types: HashMap<String, Ty>,
    self_obj: Option<String>,
    self_struct: Option<String>,
    is_async: bool,
}

impl EmitEnv {
    fn new() -> EmitEnv {
        EmitEnv {
            scopes: vec![HashSet::new()],
            types: HashMap::new(),
            self_obj: None,
            self_struct: None,
            is_async: false,
        }
    }
    fn push(&mut self) {
        self.scopes.push(HashSet::new());
    }
    fn pop(&mut self) {
        if self.scopes.len() > 1 {
            self.scopes.pop();
        }
    }
    fn declare(&mut self, name: &str) {
        if let Some(scope) = self.scopes.last_mut() {
            scope.insert(name.to_string());
        }
    }
    fn declare_ty(&mut self, name: &str, ty: Ty) {
        self.declare(name);
        self.types.insert(name.to_string(), ty);
    }
    fn lookup_ty(&self, name: &str) -> Option<Ty> {
        self.types.get(name).cloned()
    }
    fn has(&self, name: &str) -> bool {
        self.scopes.iter().any(|s| s.contains(name))
    }
}

fn object_of(ty: &Ty) -> String {
    match ty {
        Ty::Object { name, .. } => name.clone(),
        Ty::Owned(inner) | Ty::Child(inner) | Ty::Weak(inner) | Ty::Optional(inner) => object_of(inner),
        _ => cpp_type(ty),
    }
}

fn cpp_type(ty: &Ty) -> String {
    match ty {
        Ty::Unit => "void".to_string(),
        Ty::Int => "qint64".to_string(),
        Ty::Int32 => "int".to_string(),
        Ty::Float => "double".to_string(),
        Ty::Bool => "bool".to_string(),
        Ty::String => "QString".to_string(),
        Ty::Null => "std::nullptr_t".to_string(),
        Ty::Unknown => "QVariant".to_string(),
        Ty::List(inner) => format!("QList<{}>", cpp_type(inner)),
        Ty::Map(k, v) => format!("QHash<{}, {}>", cpp_type(k), cpp_type(v)),
        Ty::Set(inner) => format!("QSet<{}>", cpp_type(inner)),
        Ty::Range => "cute::IntRange".to_string(),
        Ty::Optional(inner) => format!("std::optional<{}>", cpp_type(inner)),
        Ty::Result(ok, err) => format!("cute::Result<{}, {}>", cpp_type(ok), cpp_type(err)),
        Ty::Struct(n) | Ty::Enum(n) | Ty::Value(n) | Ty::QtEnum(n) | Ty::Flags(n) => n.clone(),
        Ty::Object { name, .. } => format!("{}*", name),
        Ty::Owned(inner) => format!("cute::Owned<{}>", object_of(inner)),
        Ty::Child(inner) => format!("{}*", object_of(inner)),
        Ty::Weak(inner) => format!("QPointer<{}>", object_of(inner)),
        Ty::Closure(params, ret) => {
            let r = match **ret {
                Ty::Unit => "void".to_string(),
                _ => cpp_type(ret),
            };
            let ps: Vec<String> = params.iter().map(cpp_type).collect();
            format!("std::function<{}({})>", r, ps.join(", "))
        }
    }
}

fn nullable_inner(ty: &Ty) -> Option<Ty> {
    match ty {
        Ty::Optional(inner) => Some((**inner).clone()),
        Ty::Object { name, nullable } => {
            if *nullable {
                Some(Ty::Object {
                    name: name.clone(),
                    nullable: false,
                })
            } else {
                None
            }
        }
        Ty::Weak(inner) => Some((**inner).clone()),
        _ => None,
    }
}

fn object_ptr_type(ty: &Ty) -> Option<String> {
    match ty {
        Ty::Object { name, .. } => Some(format!("{}*", name)),
        Ty::Owned(inner) | Ty::Child(inner) | Ty::Weak(inner) | Ty::Optional(inner) => object_ptr_type(inner),
        _ => None,
    }
}

fn cap(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        Some(c) => c.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

fn cpp_escape(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            other => out.push(other),
        }
    }
    out
}

fn cpp_string(s: &str) -> String {
    format!("QStringLiteral(\"{}\")", cpp_escape(s))
}

fn is_integral(ty: &Ty) -> bool {
    matches!(ty, Ty::Int | Ty::Int32)
}

impl<'a> Emitter<'a> {
    fn fresh(&mut self, prefix: &str) -> String {
        self.tmp += 1;
        format!("_{}{}", prefix, self.tmp)
    }

    fn emit_includes(&self, program: &Program, out: &mut String) {
        out.push_str("#include \"cute/runtime.h\"\n");
        let mut imports: HashSet<String> = program.imports.iter().cloned().collect();
        for item in &program.items {
            if let Item::Object(o) = item {
                for m in &o.members {
                    if let ObjectMember::Tree { .. } = m {
                        imports.insert("Qt.Widgets".to_string());
                    }
                    if let ObjectMember::Method(f) = m {
                        if let Some(Ty::Object { name, .. }) = f.ret.as_ref().map(|t| self.sym.resolve_ty(t)) {
                            if self.sym.bindings.classes.contains_key(&name) {
                                match name.as_str() {
                                    "QWidget" | "QApplication" | "QGuiApplication" | "QPushButton" | "QLabel"
                                    | "QLineEdit" | "QListWidget" | "QListView" | "QListWidgetItem"
                                    | "QAbstractItemModel" | "QAbstractListModel" => {
                                        imports.insert("Qt.Widgets".to_string());
                                    }
                                    _ => {}
                                }
                            }
                        }
                    }
                }
            }
        }
        out.push_str("#include <QtCore/QAbstractListModel>\n");
        out.push_str("#include <QtCore/QCoreApplication>\n");
        out.push_str("#include <QtCore/QList>\n");
        out.push_str("#include <QtCore/QString>\n");
        if imports.contains("Qt.Widgets") {
            out.push_str("#include <QtGui/QGuiApplication>\n");
            out.push_str("#include <QtWidgets/QApplication>\n");
            out.push_str("#include <QtWidgets/QWidget>\n");
            out.push_str("#include <QtWidgets/QPushButton>\n");
            out.push_str("#include <QtWidgets/QLabel>\n");
            out.push_str("#include <QtWidgets/QLineEdit>\n");
            out.push_str("#include <QtWidgets/QListWidget>\n");
            out.push_str("#include <QtWidgets/QListWidgetItem>\n");
            out.push_str("#include <QtWidgets/QListView>\n");
            out.push_str("#include <QtWidgets/QVBoxLayout>\n");
            out.push_str("#include <QtWidgets/QHBoxLayout>\n");
            out.push_str("#include <QtWidgets/QBoxLayout>\n");
            out.push_str("#include <QtWidgets/QLayout>\n");
        }
        if imports.contains("Qt.Network") {
            out.push_str("#include <QtNetwork/QNetworkAccessManager>\n");
            out.push_str("#include <QtNetwork/QNetworkReply>\n");
            out.push_str("#include <QtNetwork/QNetworkRequest>\n");
        }
        if imports.contains("Qt.Quick") {
            out.push_str("#include <QtQml/QQmlApplicationEngine>\n");
            out.push_str("#include <QtGui/QGuiApplication>\n");
        }
        let any_async = program.items.iter().any(|it| match it {
            Item::Fn(f) => f.is_async,
            Item::Object(o) => o
                .members
                .iter()
                .any(|m| matches!(m, ObjectMember::Method(f) if f.is_async)),
            _ => false,
        });
        if any_async || imports.contains("Qt.Network") {
            out.push_str("#include \"cute/qcoro.hpp\"\n");
        }
        let any_qml = program
            .items
            .iter()
            .any(|it| matches!(it, Item::Object(o) if attr_present(&o.attrs, "qml")));
        if any_qml {
            out.push_str("#include <QtQml/qqmlregistration.h>\n");
        }
        out.push('\n');
    }

    fn emit_enum_decl(&self, en: &EnumDecl, out: &mut String) {
        let sym = match self.sym.enums.get(&en.name) {
            Some(s) => s,
            None => return,
        };
        if sym.is_plain {
            out.push_str(&format!("enum class {} {{\n", en.name));
            for c in &en.cases {
                out.push_str(&format!("    {},\n", c.name));
            }
            out.push_str("};\n\n");
        } else {
            out.push_str(&format!("struct {} {{\n", en.name));
            for c in &en.cases {
                out.push_str(&format!("    struct {} {{\n", c.name));
                let fields = sym
                    .cases
                    .iter()
                    .find(|sc| sc.name == c.name)
                    .map(|sc| sc.fields.clone())
                    .unwrap_or_default();
                for (fname, fty) in &fields {
                    out.push_str(&format!("        {} {};\n", cpp_type(fty), fname));
                }
                out.push_str("    };\n");
            }
            let names: Vec<String> = en.cases.iter().map(|c| c.name.clone()).collect();
            out.push_str(&format!("    std::variant<{}> v;\n", names.join(", ")));
            for c in &en.cases {
                out.push_str(&format!("    {}({} x) : v(std::move(x)) {{}}\n", en.name, c.name));
            }
            out.push_str("};\n\n");
        }
    }

    fn emit_struct_decl(&self, st: &StructDecl, out: &mut String) {
        out.push_str(&format!("struct {} {{\n", st.name));
        let info = self.sym.structs.get(&st.name);
        for f in &st.fields {
            let ty = info
                .and_then(|i| i.fields.iter().find(|(n, _)| n == &f.name).map(|(_, t)| t.clone()))
                .unwrap_or_else(|| self.sym.resolve_ty(&f.ty));
            let mut cty = cpp_type(&ty);
            if let Some(def) = &f.default {
                if let Some(init) = self.default_initializer(&ty, def) {
                    out.push_str(&format!("    {} {} = {};\n", cty, f.name, init));
                    continue;
                }
            }
            if cty.is_empty() {
                cty = "QVariant".to_string();
            }
            out.push_str(&format!("    {} {};\n", cty, f.name));
        }
        for m in &st.methods {
            let sig = self.cute_fn_sig(m, None, false);
            out.push_str(&format!("    {};\n", sig.trim_end_matches(';')));
        }
        out.push_str("};\n\n");
    }

    fn default_initializer(&self, ty: &Ty, def: &Expr) -> Option<String> {
        match &def.kind {
            ExprKind::IntLit(v) => Some(v.to_string()),
            ExprKind::FloatLit(v) => Some(format_float(*v)),
            ExprKind::BoolLit(b) => Some(if *b { "true" } else { "false" }.to_string()),
            ExprKind::StringLit(parts) => {
                if parts.iter().all(|p| matches!(p, StringPart::Lit(_))) {
                    let mut s = String::new();
                    for p in parts {
                        if let StringPart::Lit(l) = p {
                            s.push_str(l);
                        }
                    }
                    Some(cpp_string(&s))
                } else {
                    None
                }
            }
            ExprKind::Null => None,
            ExprKind::Array(items) if items.is_empty() => None,
            ExprKind::MapLit(items) if items.is_empty() => None,
            ExprKind::Call { .. } => None,
            _ => {
                let _ = ty;
                None
            }
        }
    }

    fn emit_object_decl(&self, o: &ObjectDecl, out: &mut String) {
        let base = o.base.clone().unwrap_or_else(|| "QObject".to_string());
        out.push_str(&format!("class {} : public {} {{\n", o.name, base));
        out.push_str("    Q_OBJECT\n");
        if attr_present(&o.attrs, "qml") {
            out.push_str("    QML_ELEMENT\n");
        }
        let info = self.sym.objects.get(&o.name);
        for m in &o.members {
            if let ObjectMember::Prop { name, ty, .. } = m {
                let rty = info
                    .and_then(|i| i.props.get(name).map(|p| p.ty.clone()))
                    .unwrap_or_else(|| self.sym.resolve_ty(ty));
                let notify = info
                    .and_then(|i| i.props.get(name).map(|p| p.notify.clone()))
                    .unwrap_or_else(|| format!("{}Changed", name));
                out.push_str(&format!(
                    "    Q_PROPERTY({} {} READ {} WRITE set{} NOTIFY {})\n",
                    cpp_type(&rty),
                    name,
                    name,
                    cap(name),
                    notify
                ));
            }
        }
        out.push_str("public:\n");
        let parent_type = self.ctor_parent_type(&base);
        out.push_str(&format!("    explicit {}({} parent = nullptr);\n", o.name, parent_type));
        out.push_str(&format!("    ~{}() override;\n", o.name));
        // Property getters and setters
        for m in &o.members {
            if let ObjectMember::Prop { name, ty, .. } = m {
                let rty = info
                    .and_then(|i| i.props.get(name).map(|p| p.ty.clone()))
                    .unwrap_or_else(|| self.sym.resolve_ty(ty));
                out.push_str(&format!(
                    "    {} {}() const {{ return {}_; }}\n",
                    cpp_type(&rty),
                    name,
                    name
                ));
                out.push_str(&format!("    void set{}({} v);\n", cap(name), cpp_type(&rty)));
            }
        }
        // Methods
        for m in &o.members {
            if let ObjectMember::Method(f) = m {
                let sig = if f.is_override {
                    self.override_sig(o, f, true)
                } else {
                    let mut s = self.cute_fn_sig(f, None, false);
                    s.pop(); // remove trailing ;
                    if attr_present(&f.attrs, "invokable") {
                        s = format!("Q_INVOKABLE {}", s);
                    }
                    s.push(';');
                    s
                };
                out.push_str(&format!("    {}\n", sig));
            }
        }
        // Cute fields
        for m in &o.members {
            if let ObjectMember::Field {
                name,
                ty,
                default,
                kind,
                ..
            } = m
            {
                let rty = info
                    .and_then(|i| i.fields.get(name).map(|f| f.ty.clone()))
                    .unwrap_or_else(|| self.sym.resolve_ty(ty));
                let cty = cpp_type(&rty);
                let mut init = String::new();
                if let Some(def) = default {
                    if let Some(v) = self.default_initializer(&rty, def) {
                        init = format!(" = {}", v);
                    }
                }
                match kind {
                    RefKind::Weak => out.push_str(&format!("    QPointer<{}> {}{};\n", object_of(&rty), name, init)),
                    RefKind::Child => out.push_str(&format!("    {}* {}{};\n", object_of(&rty), name, init)),
                    _ => out.push_str(&format!("    {} {}{};\n", cty, name, init)),
                }
            }
        }
        // Tree child fields
        let mut tree_fields: Vec<(String, String)> = Vec::new();
        for m in &o.members {
            if let ObjectMember::Tree { children, .. } = m {
                self.collect_tree_fields(children, &mut tree_fields);
            }
        }
        for (ty, name) in tree_fields {
            out.push_str(&format!("    {}* {} = nullptr;\n", ty, name));
        }
        // Property storage
        for m in &o.members {
            if let ObjectMember::Prop { name, ty, default, .. } = m {
                let rty = info
                    .and_then(|i| i.props.get(name).map(|p| p.ty.clone()))
                    .unwrap_or_else(|| self.sym.resolve_ty(ty));
                let cty = cpp_type(&rty);
                let init = if let Some(def) = default {
                    if let Some(v) = self.default_initializer(&rty, def) {
                        v
                    } else if let ExprKind::Null = def.kind {
                        if cty.starts_with("std::optional") {
                            "std::nullopt".to_string()
                        } else {
                            self.zero_value(&rty)
                        }
                    } else {
                        self.zero_value(&rty)
                    }
                } else {
                    self.zero_value(&rty)
                };
                if init.is_empty() {
                    out.push_str(&format!("    {} {}_;\n", cty, name));
                } else {
                    out.push_str(&format!("    {} {}_ = {};\n", cty, name, init));
                }
            }
        }
        // Signals
        let mut sigs: Vec<String> = Vec::new();
        for m in &o.members {
            if let ObjectMember::Prop { name, .. } = m {
                sigs.push(format!("    void {}Changed();\n", name));
            } else if let ObjectMember::Signal { name, params, .. } = m {
                let ps: Vec<String> = params
                    .iter()
                    .map(|p| format!("{} {}", cpp_type(&self.sym.resolve_ty(&p.ty)), p.name))
                    .collect();
                sigs.push(format!("    void {}({});\n", name, ps.join(", ")));
            }
        }
        if !sigs.is_empty() {
            out.push_str("signals:\n");
            for s in sigs {
                out.push_str(&s);
            }
        }
        out.push_str("};\n\n");
    }

    fn zero_value(&self, ty: &Ty) -> String {
        match ty {
            Ty::Int | Ty::Int32 => "0".to_string(),
            Ty::Float => "0.0".to_string(),
            Ty::Bool => "false".to_string(),
            Ty::String => "QString()".to_string(),
            Ty::Optional(_) => "std::nullopt".to_string(),
            Ty::Object { .. } => "nullptr".to_string(),
            _ => String::new(),
        }
    }

    fn collect_tree_fields(&self, children: &[TreeChild], out: &mut Vec<(String, String)>) {
        for c in children {
            if let Some(n) = &c.name {
                out.push((c.ty.clone(), n.clone()));
            }
            for e in &c.entries {
                if let TreeEntry::Child(ch) = e {
                    self.collect_tree_fields(std::slice::from_ref(ch), out);
                }
            }
        }
    }

    fn ctor_parent_type(&self, base: &str) -> String {
        if self.sym.objects.contains_key(base) {
            format!("{}*", base)
        } else if base == "QWidget" {
            "QWidget*".to_string()
        } else {
            "QObject*".to_string()
        }
    }

    fn cute_fn_sig(&self, f: &FnDecl, class_qual: Option<&str>, for_override_base: bool) -> String {
        let _ = for_override_base;
        let ret_ty = f.ret.as_ref().map(|t| self.sym.resolve_ty(t)).unwrap_or(Ty::Unit);
        let ret = if f.is_async {
            if ret_ty == Ty::Unit {
                "QCoro::Task<void>".to_string()
            } else {
                format!("QCoro::Task<{}>", cpp_type(&ret_ty))
            }
        } else {
            cpp_type(&ret_ty)
        };
        let params: Vec<String> = f
            .params
            .iter()
            .map(|p| {
                let mut s = format!("{} {}", cpp_type(&self.sym.resolve_ty(&p.ty)), p.name);
                if let Some(d) = &p.default {
                    s.push_str(&format!(" = {}", self.emit_default_expr(d)));
                }
                s
            })
            .collect();
        let mut name = f.name.clone();
        if let Some(c) = class_qual {
            name = format!("{}::{}", c, name);
        }
        format!("{} {}({});", ret, name, params.join(", "))
    }

    fn override_base_method(&self, o: &ObjectDecl, name: &str) -> Option<MethodInfo> {
        let mut cur = o.base.clone()?;
        for _ in 0..32 {
            if self.sym.objects.contains_key(&cur) {
                if let Some(info) = self.sym.objects.get(&cur) {
                    if info.methods.contains_key(name) {
                        return None;
                    }
                    cur = info.base.clone()?;
                }
            } else {
                return self.sym.bindings.find_method(&cur, name);
            }
        }
        None
    }

    fn override_cpp_params(
        &self,
        f: &FnDecl,
        base_method: &MethodInfo,
        with_defaults: bool,
    ) -> (String, Vec<String>, bool) {
        let ret = cpp_type(&base_method.ret);
        let mut params = Vec::new();
        for (i, bp) in base_method.params.iter().enumerate() {
            let mut pty = match &bp.ty {
                Ty::Value(n) if n == "QModelIndex" => "const QModelIndex &".to_string(),
                Ty::Int32 => "int".to_string(),
                other => cpp_type(other),
            };
            if matches!(bp.ty, Ty::Object { .. }) && !pty.ends_with('*') {
                pty.push('*');
            }
            let pname = f
                .params
                .get(i)
                .map(|p| p.name.clone())
                .unwrap_or_else(|| bp.name.clone());
            let mut ps = format!("{} {}", pty, pname);
            if with_defaults {
                if let Some(p) = f.params.get(i) {
                    if let Some(d) = &p.default {
                        ps.push_str(&format!(" = {}", self.emit_default_expr(d)));
                    }
                }
            }
            params.push(ps);
        }
        (ret, params, base_method.is_const)
    }

    fn override_sig(&self, o: &ObjectDecl, f: &FnDecl, with_defaults: bool) -> String {
        let bm = match self.override_base_method(o, &f.name) {
            Some(m) => m,
            None => return self.cute_fn_sig(f, None, false),
        };
        let (ret, params, is_const) = self.override_cpp_params(f, &bm, with_defaults);
        format!(
            "{} {}({}){} override;",
            ret,
            f.name,
            params.join(", "),
            if is_const { " const" } else { "" }
        )
    }

    fn emit_default_expr(&self, e: &Expr) -> String {
        match &e.kind {
            ExprKind::IntLit(v) => v.to_string(),
            ExprKind::FloatLit(v) => format_float(*v),
            ExprKind::BoolLit(b) => if *b { "true" } else { "false" }.to_string(),
            ExprKind::Null => "nullptr".to_string(),
            ExprKind::StringLit(parts) => {
                if parts.iter().all(|p| matches!(p, StringPart::Lit(_))) {
                    let mut s = String::new();
                    for p in parts {
                        if let StringPart::Lit(l) = p {
                            s.push_str(l);
                        }
                    }
                    cpp_string(&s)
                } else {
                    "QString()".to_string()
                }
            }
            ExprKind::Ident(n) => n.clone(),
            ExprKind::Member { obj, name, .. } => {
                if let Some(path) = expr_path(e) {
                    if let Some((_, c)) = self.sym.constant(&path) {
                        return c;
                    }
                }
                let _ = (obj, name);
                "QVariant()".to_string()
            }
            ExprKind::Call { callee, args } => match &callee.kind {
                ExprKind::Ident(n) => {
                    let as_: Vec<String> = args.iter().map(|a| self.emit_default_expr(&a.value)).collect();
                    format!("{}({})", n, as_.join(", "))
                }
                ExprKind::Member { obj, name, .. } => {
                    if let ExprKind::Ident(t) = &obj.kind {
                        let as_: Vec<String> = args.iter().map(|a| self.emit_default_expr(&a.value)).collect();
                        format!("{}::{}({})", t, name, as_.join(", "))
                    } else {
                        "{}".to_string()
                    }
                }
                _ => "{}".to_string(),
            },
            ExprKind::Array(_) => "{}".to_string(),
            ExprKind::MapLit(_) => "{}".to_string(),
            _ => "{}".to_string(),
        }
    }

    fn emit_fn_prototype(&self, f: &FnDecl, out: &mut String) {
        let sig = self.cute_fn_sig(f, None, false);
        out.push_str(&format!("{}\n", sig));
    }

    fn emit_fn_def(&mut self, f: &FnDecl, class_qual: Option<&str>, out: &mut String) -> String {
        let ret_ty = f.ret.as_ref().map(|t| self.sym.resolve_ty(t)).unwrap_or(Ty::Unit);
        let ret = if f.is_async {
            if ret_ty == Ty::Unit {
                "QCoro::Task<void>".to_string()
            } else {
                format!("QCoro::Task<{}>", cpp_type(&ret_ty))
            }
        } else {
            cpp_type(&ret_ty)
        };
        let mut params: Vec<String> = Vec::new();
        let mut env = EmitEnv::new();
        env.is_async = f.is_async;
        if let Some(c) = class_qual {
            env.self_obj = Some(c.to_string());
        }
        for p in &f.params {
            let pty = self.sym.resolve_ty(&p.ty);
            let cty = match &pty {
                Ty::Object { name, .. } => format!("{}*", name),
                _ => cpp_type(&pty),
            };
            params.push(format!("{} {}", cty, p.name));
            env.declare_ty(&p.name, pty.clone());
        }
        let name = match class_qual {
            Some(c) => format!("{}::{}", c, f.name),
            None => f.name.clone(),
        };
        out.push_str(&format!("{} {}({}) {{\n", ret, name, params.join(", ")));
        if let Some(body) = &f.body {
            self.emit_function_body(body, &ret_ty, &mut env, out, 1);
        }
        out.push_str("}\n\n");
        ret
    }

    fn emit_struct_method_def(&mut self, st: &StructDecl, f: &FnDecl, out: &mut String) {
        // use a temp env with self_struct
        let ret_ty = f.ret.as_ref().map(|t| self.sym.resolve_ty(t)).unwrap_or(Ty::Unit);
        let ret = cpp_type(&ret_ty);
        let mut env = EmitEnv::new();
        env.self_struct = Some(st.name.clone());
        let mut params = Vec::new();
        for p in &f.params {
            let pty = self.sym.resolve_ty(&p.ty);
            params.push(format!("{} {}", cpp_type(&pty), p.name));
            env.declare(&p.name);
        }
        out.push_str(&format!("{} {}::{}({}) {{\n", ret, st.name, f.name, params.join(", ")));
        if let Some(body) = &f.body {
            self.emit_function_body(body, &ret_ty, &mut env, out, 1);
        }
        out.push_str("}\n\n");
    }

    fn emit_object_defs(&mut self, o: &ObjectDecl, program: &Program, out: &mut String) {
        let base = o.base.clone().unwrap_or_else(|| "QObject".to_string());
        let info = self.sym.objects.get(&o.name);
        // Constructor
        let parent_ty = self.ctor_parent_type(&base);
        out.push_str(&format!(
            "{}::{} ({} parent) : {}(parent) {{\n",
            o.name, o.name, parent_ty, base
        ));
        let mut env = EmitEnv::new();
        env.self_obj = Some(o.name.clone());
        let mut init_params: Vec<&Param> = Vec::new();
        let mut init_body: Option<&Block> = None;
        for m in &o.members {
            if let ObjectMember::Init { params, body, .. } = m {
                init_params.extend(params.iter());
                init_body = Some(body);
            }
        }
        for p in init_params {
            env.declare(&p.name);
        }
        if let Some(body) = init_body {
            self.emit_block(body, &mut env, out, 1);
        }
        // Tree construction
        for m in &o.members {
            if let ObjectMember::Tree { children, .. } = m {
                for child in children {
                    let mut counter = 0usize;
                    let expr = self.emit_tree_child_ctor(child, "this", None, &mut counter, &mut env);
                    out.push_str(&expr);
                }
            }
        }
        // Object-level handlers
        for m in &o.members {
            if let ObjectMember::On {
                target,
                args,
                context,
                body,
                ..
            } = m
            {
                self.emit_object_on_handler(o, target, args, context, body, &mut env, out, 1);
            }
        }
        let _ = info;
        let _ = program;
        out.push_str("}\n\n");

        // Destructor
        out.push_str(&format!("{}::~{}() {{\n", o.name, o.name));
        let mut denv = EmitEnv::new();
        denv.self_obj = Some(o.name.clone());
        for m in &o.members {
            if let ObjectMember::Deinit { body, .. } = m {
                self.emit_block(body, &mut denv, out, 1);
            }
        }
        out.push_str("}\n\n");

        // Property setters
        for m in &o.members {
            if let ObjectMember::Prop { name, ty, .. } = m {
                let rty = info
                    .and_then(|i| i.props.get(name).map(|p| p.ty.clone()))
                    .unwrap_or_else(|| self.sym.resolve_ty(ty));
                let cty = cpp_type(&rty);
                let notify = info
                    .and_then(|i| i.props.get(name).map(|p| p.notify.clone()))
                    .unwrap_or_else(|| format!("{}Changed", name));
                out.push_str(&format!("void {}::set{}({} v) {{\n", o.name, cap(name), cty));
                out.push_str(&format!("    if ({}_ == v) return;\n", name));
                out.push_str(&format!("    {}_ = v;\n", name));
                out.push_str(&format!("    emit {}();\n", notify));
                out.push_str("}\n\n");
            }
        }
        // Methods
        for m in &o.members {
            if let ObjectMember::Method(f) = m {
                if f.is_override {
                    if let Some(bm) = self.override_base_method(o, &f.name) {
                        let (ret, _params_decl, is_const) = self.override_cpp_params(f, &bm, false);
                        let mut params: Vec<String> = Vec::new();
                        let mut env = EmitEnv::new();
                        env.self_obj = Some(o.name.clone());
                        env.is_async = f.is_async;
                        for (i, bp) in bm.params.iter().enumerate() {
                            let mut pty = match &bp.ty {
                                Ty::Value(n) if n == "QModelIndex" => "const QModelIndex &".to_string(),
                                Ty::Int32 => "int".to_string(),
                                other => cpp_type(other),
                            };
                            if matches!(bp.ty, Ty::Object { .. }) && !pty.ends_with('*') {
                                pty.push('*');
                            }
                            let pname = f
                                .params
                                .get(i)
                                .map(|p| p.name.clone())
                                .unwrap_or_else(|| bp.name.clone());
                            params.push(format!("{} {}", pty, pname));
                            env.declare(&pname);
                        }
                        out.push_str(&format!(
                            "{} {}::{}({}){} {{\n",
                            ret,
                            o.name,
                            f.name,
                            params.join(", "),
                            if is_const { " const" } else { "" }
                        ));
                        let ret_ty = f.ret.as_ref().map(|t| self.sym.resolve_ty(t)).unwrap_or(Ty::Unit);
                        if let Some(body) = &f.body {
                            self.emit_function_body(body, &ret_ty, &mut env, out, 1);
                        }
                        out.push_str("}\n\n");
                    }
                } else {
                    self.emit_fn_def(f, Some(&o.name), out);
                }
            }
        }
    }

    fn emit_function_body(&mut self, body: &Block, ret_ty: &Ty, env: &mut EmitEnv, out: &mut String, ind: usize) {
        let pad = "    ".repeat(ind);
        let n = body.stmts.len();
        for (i, stmt) in body.stmts.iter().enumerate() {
            let is_last = i + 1 == n;
            if is_last && *ret_ty != Ty::Unit {
                if let Stmt::Expr { expr, .. } = stmt {
                    let v = self.emit_expr(expr, env);
                    if env.is_async {
                        out.push_str(&format!("{}co_return {};\n", pad, v));
                    } else {
                        out.push_str(&format!("{}return {};\n", pad, v));
                    }
                    continue;
                }
                if let Stmt::Return { value: None, .. } = stmt {
                    continue;
                }
            }
            self.emit_stmt(stmt, env, out, ind);
        }
        if env.is_async && *ret_ty == Ty::Unit {
            if !matches!(body.stmts.last(), Some(Stmt::Return { value: None, .. })) {
                out.push_str(&format!("{}co_return;\n", pad));
            }
        }
    }

    fn emit_block_value(&mut self, block: &Block, env: &mut EmitEnv, ret_ty: &Ty, out: &mut String, ind: usize) {
        let pad = "    ".repeat(ind);
        let n = block.stmts.len();
        if n == 0 {
            if *ret_ty != Ty::Unit {
                out.push_str(&format!("{}return {{}};\n", pad));
            }
            return;
        }
        for (i, stmt) in block.stmts.iter().enumerate() {
            let is_last = i + 1 == n;
            if is_last && *ret_ty != Ty::Unit {
                if let Stmt::Expr { expr, .. } = stmt {
                    let v = self.emit_expr(expr, env);
                    if env.is_async {
                        out.push_str(&format!("{}co_return {};\n", pad, v));
                    } else {
                        out.push_str(&format!("{}return {};\n", pad, v));
                    }
                    continue;
                }
            }
            self.emit_stmt(stmt, env, out, ind);
        }
        if *ret_ty != Ty::Unit {
            // If last statement was not an expression, ensure a return.
            if let Some(Stmt::Expr { .. }) = block.stmts.last() {
            } else {
                out.push_str(&format!("{}return {{}};\n", pad));
            }
        }
    }

    fn emit_block(&mut self, block: &Block, env: &mut EmitEnv, out: &mut String, ind: usize) {
        for stmt in &block.stmts {
            self.emit_stmt(stmt, env, out, ind);
        }
    }

    fn emit_stmt(&mut self, stmt: &Stmt, env: &mut EmitEnv, out: &mut String, ind: usize) {
        let pad = "    ".repeat(ind);
        match stmt {
            Stmt::Let { name, ty, init, .. } => {
                if let ExprKind::Try(inner) = &init.kind {
                    let v = self.emit_expr(inner, env);
                    let tmp = self.fresh("try");
                    out.push_str(&format!("{}auto {} = {};\n", pad, tmp, v));
                    out.push_str(&format!(
                        "{}if ({}.isErr()) {} cute::Err{{{}.error()}};\n",
                        pad,
                        tmp,
                        if env.is_async { "co_return" } else { "return" },
                        tmp
                    ));
                    let res_ty = if let Some(tr) = ty {
                        self.sym.resolve_ty(tr)
                    } else {
                        init.ty.clone()
                    };
                    out.push_str(&format!("{}{} {} = {}.value();\n", pad, cpp_type(&res_ty), name, tmp));
                    env.declare_ty(name, res_ty);
                    return;
                }
                let local_ty = if let Some(tr) = ty {
                    self.sym.resolve_ty(tr)
                } else {
                    init.ty.clone()
                };
                let cty = cpp_type(&local_ty);
                let val = if matches!(init.kind, ExprKind::Null) {
                    if cty.starts_with("std::optional") {
                        "std::nullopt".to_string()
                    } else if cty.starts_with("QPointer") || cty.ends_with('*') {
                        "nullptr".to_string()
                    } else {
                        "{}".to_string()
                    }
                } else {
                    self.emit_expr(init, env)
                };
                out.push_str(&format!("{}{} {} = {};\n", pad, cty, name, val));
                env.declare_ty(name, local_ty);
            }
            Stmt::Expr { expr, .. } => match &expr.kind {
                ExprKind::Match { scrutinee, arms } if expr.ty == Ty::Unit => {
                    self.emit_match_stmt(scrutinee, arms, env, out, ind);
                }
                ExprKind::If {
                    cond,
                    then_block,
                    else_expr,
                } if expr.ty == Ty::Unit => {
                    self.emit_if_stmt(cond, then_block, else_expr.as_deref(), env, out, ind);
                }
                ExprKind::IfLet {
                    name,
                    expr: inner,
                    then_block,
                    else_expr,
                } if expr.ty == Ty::Unit => {
                    self.emit_iflet_stmt(name, inner, then_block, else_expr.as_deref(), env, out, ind);
                }
                ExprKind::Block(block) if expr.ty == Ty::Unit => {
                    out.push_str(&format!("{}{{\n", pad));
                    env.push();
                    self.emit_block(block, env, out, ind + 1);
                    env.pop();
                    out.push_str(&format!("{}}}\n", pad));
                }
                ExprKind::Assign { target, op, value } => {
                    self.emit_assign(target, op, value, env, out, ind);
                }
                _ => {
                    let v = self.emit_expr(expr, env);
                    out.push_str(&format!("{}{};\n", pad, v));
                }
            },
            Stmt::Return { value, .. } => {
                if let Some(v) = value {
                    let s = self.emit_expr(v, env);
                    out.push_str(&format!(
                        "{}{} {};\n",
                        pad,
                        if env.is_async { "co_return" } else { "return" },
                        s
                    ));
                } else {
                    out.push_str(&format!(
                        "{}{};\n",
                        pad,
                        if env.is_async { "co_return" } else { "return" }
                    ));
                }
            }
            Stmt::Break(_) => out.push_str(&format!("{}break;\n", pad)),
            Stmt::Continue(_) => out.push_str(&format!("{}continue;\n", pad)),
            Stmt::For { var, iter, body, .. } => {
                let iter_cpp = self.emit_expr(iter, env);
                out.push_str(&format!("{}for (auto {} : {}) {{\n", pad, var, iter_cpp));
                env.push();
                let elem_ty = match &iter.ty {
                    Ty::List(inner) | Ty::Set(inner) => (**inner).clone(),
                    Ty::Map(k, _) => (**k).clone(),
                    Ty::Range => Ty::Int,
                    other => other.clone(),
                };
                env.declare_ty(var, elem_ty);
                self.emit_block(body, env, out, ind + 1);
                env.pop();
                out.push_str(&format!("{}}}\n", pad));
            }
            Stmt::While { cond, body, .. } => {
                let c = self.emit_expr(cond, env);
                out.push_str(&format!("{}while ({}) {{\n", pad, c));
                env.push();
                self.emit_block(body, env, out, ind + 1);
                env.pop();
                out.push_str(&format!("{}}}\n", pad));
            }
            Stmt::On {
                target,
                args,
                context,
                body,
                ..
            } => {
                self.emit_free_on_handler(target, args, context.as_ref(), body, env, out, ind);
            }
        }
    }

    fn emit_assign(&mut self, target: &Expr, op: &str, value: &Expr, env: &mut EmitEnv, out: &mut String, ind: usize) {
        let pad = "    ".repeat(ind);
        let val = if matches!(value.kind, ExprKind::Null) {
            match &target.ty {
                Ty::Optional(_) => "std::nullopt".to_string(),
                _ => "nullptr".to_string(),
            }
        } else if needs_object_ptr(&value.ty) {
            let v = self.emit_expr(value, env);
            format!("{}.get()", v)
        } else {
            self.emit_expr(value, env)
        };
        // Identifier target
        if let ExprKind::Ident(name) = &target.kind {
            if env.has(name) {
                out.push_str(&format!("{}{} {} {};\n", pad, name, op, val));
                return;
            }
            if let Some(obj) = env.self_obj.clone() {
                if let Some(prop) = self.sym.find_prop(&obj, name) {
                    if op == "=" {
                        out.push_str(&format!("{}set{}({});\n", pad, cap(name), val));
                    } else {
                        out.push_str(&format!(
                            "{}set{}({}() {} ({}));\n",
                            pad,
                            cap(name),
                            prop.getter,
                            op.trim_end_matches('='),
                            val
                        ));
                    }
                    return;
                }
                if self.sym.find_field(&obj, name).is_some() {
                    out.push_str(&format!("{}this->{} {} {};\n", pad, name, op, val));
                    return;
                }
            }
            if let Some(st) = env.self_struct.clone() {
                if self
                    .sym
                    .structs
                    .get(&st)
                    .map(|i| i.fields.iter().any(|(n, _)| n == name))
                    .unwrap_or(false)
                {
                    out.push_str(&format!("{}this->{} {} {};\n", pad, name, op, val));
                    return;
                }
            }
            out.push_str(&format!("{}{} {} {};\n", pad, name, op, val));
            return;
        }
        if let ExprKind::Member { obj, name, .. } = &target.kind {
            let raw_recv_ty = obj.ty.clone();
            let recv_ty = match &raw_recv_ty {
                Ty::Owned(inner) | Ty::Child(inner) => (**inner).clone(),
                Ty::Weak(inner) => (**inner).clone(),
                other => other.clone(),
            };
            if let Ty::Object { name: cls, .. } = &recv_ty {
                let recv = self.emit_expr(obj, env);
                if let Some(prop) = self.sym.find_prop(cls, name) {
                    if op == "=" {
                        out.push_str(&format!("{}({})->{}({});\n", pad, recv, prop.setter, val));
                    } else {
                        out.push_str(&format!(
                            "{}({})->{}(({})->{}() {} ({}));\n",
                            pad,
                            recv,
                            prop.setter,
                            recv,
                            prop.getter,
                            op.trim_end_matches('='),
                            val
                        ));
                    }
                    return;
                }
                if self.sym.find_field(cls, name).is_some() {
                    out.push_str(&format!("{}({})->{} {} {};\n", pad, recv, name, op, val));
                    return;
                }
            }
            let recv = self.emit_expr(obj, env);
            out.push_str(&format!("{}({})->{} {} {};\n", pad, recv, name, op, val));
            return;
        }
        if let ExprKind::Index { obj, idx } = &target.kind {
            let o = self.emit_expr(obj, env);
            let i = self.emit_expr(idx, env);
            out.push_str(&format!("{}({})[{}] {} {};\n", pad, o, i, op, val));
            return;
        }
        let t = self.emit_expr(target, env);
        out.push_str(&format!("{}{} {} {};\n", pad, t, op, val));
    }

    fn emit_if_stmt(
        &mut self,
        cond: &Expr,
        then_block: &Block,
        else_expr: Option<&Expr>,
        env: &mut EmitEnv,
        out: &mut String,
        ind: usize,
    ) {
        let pad = "    ".repeat(ind);
        let c = self.emit_expr(cond, env);
        out.push_str(&format!("{}if ({}) {{\n", pad, c));
        env.push();
        self.emit_block(then_block, env, out, ind + 1);
        env.pop();
        if let Some(el) = else_expr {
            match &el.kind {
                ExprKind::If { .. } => {
                    out.push_str(&format!("{}}} else ", pad));
                    // emit nested if without leading pad
                    let mut tmp = String::new();
                    self.emit_if_stmt(
                        match &el.kind {
                            ExprKind::If { cond: c, .. } => c,
                            _ => unreachable!(),
                        },
                        match &el.kind {
                            ExprKind::If { then_block, .. } => then_block,
                            _ => unreachable!(),
                        },
                        match &el.kind {
                            ExprKind::If { else_expr, .. } => else_expr.as_deref(),
                            _ => None,
                        },
                        env,
                        &mut tmp,
                        ind,
                    );
                    // tmp starts with pad + "if (...)" ; strip leading pad because we already emitted `} else `
                    let trimmed = tmp.strip_prefix(&pad).unwrap_or(&tmp);
                    out.push_str(trimmed.trim_start());
                }
                ExprKind::Block(b) => {
                    out.push_str(&format!("{}}} else {{\n", pad));
                    env.push();
                    self.emit_block(b, env, out, ind + 1);
                    env.pop();
                    out.push_str(&format!("{}}}\n", pad));
                }
                _ => {
                    out.push_str(&format!("{}}} else {{\n", pad));
                    let e = self.emit_expr(el, env);
                    out.push_str(&format!("{}{};\n{}}}\n", "    ".repeat(ind + 1), e, pad));
                }
            }
        } else {
            out.push_str(&format!("{}}}\n", pad));
        }
    }

    fn emit_iflet_stmt(
        &mut self,
        name: &str,
        inner: &Expr,
        then_block: &Block,
        else_expr: Option<&Expr>,
        env: &mut EmitEnv,
        out: &mut String,
        ind: usize,
    ) {
        let pad = "    ".repeat(ind);
        let v = self.emit_expr(inner, env);
        let optional = matches!(inner.ty, Ty::Optional(_));
        out.push_str(&format!("{}if (auto _let = {}) {{\n", pad, v));
        let inner_ty = nullable_inner(&inner.ty).unwrap_or(Ty::Unknown);
        if optional {
            out.push_str(&format!("{}    {} {} = *_let;\n", pad, cpp_type(&inner_ty), name));
        } else {
            out.push_str(&format!("{}    auto* {} = _let;\n", pad, name));
        }
        env.push();
        env.declare(name);
        self.emit_block(then_block, env, out, ind + 1);
        env.pop();
        if let Some(el) = else_expr {
            self.emit_block_as_else(el, env, out, ind, &pad, "if");
        } else {
            out.push_str(&format!("{}}}\n", pad));
        }
    }

    fn emit_block_as_else(
        &mut self,
        el: &Expr,
        env: &mut EmitEnv,
        out: &mut String,
        ind: usize,
        pad: &str,
        _kind: &str,
    ) {
        match &el.kind {
            ExprKind::Block(b) => {
                out.push_str(&format!("{}}} else {{\n", pad));
                env.push();
                self.emit_block(b, env, out, ind + 1);
                env.pop();
                out.push_str(&format!("{}}}\n", pad));
            }
            _ => {
                out.push_str(&format!("{}}} else {{\n", pad));
                let e = self.emit_expr(el, env);
                out.push_str(&format!("{}{};\n{}}}\n", "    ".repeat(ind + 1), e, pad));
            }
        }
    }

    // ---- expressions ----

    fn emit_expr(&mut self, expr: &Expr, env: &mut EmitEnv) -> String {
        match &expr.kind {
            ExprKind::IntLit(v) => v.to_string(),
            ExprKind::FloatLit(v) => format_float(*v),
            ExprKind::BoolLit(b) => if *b { "true" } else { "false" }.to_string(),
            ExprKind::Null => "nullptr".to_string(),
            ExprKind::StringLit(parts) => self.emit_string_lit(parts, env),
            ExprKind::Ident(name) => self.emit_ident(name, env),
            ExprKind::SelfExpr => "this".to_string(),
            ExprKind::Member { obj, name, optional } => self.emit_member(expr, obj, name, *optional, env),
            ExprKind::Index { obj, idx } => {
                let o = self.emit_expr(obj, env);
                let i = self.emit_expr(idx, env);
                format!("({})[{}]", o, i)
            }
            ExprKind::Call { callee, args } => self.emit_call(expr, callee, args, env),
            ExprKind::Unary { op, expr: inner } => {
                let v = self.emit_expr(inner, env);
                if op == "not" {
                    format!("!({})", v)
                } else {
                    format!("({}{})", op, v)
                }
            }
            ExprKind::Binary { op, lhs, rhs } => self.emit_binary(expr, op, lhs, rhs, env),
            ExprKind::Range { lhs, rhs, inclusive } => {
                let l = self.emit_expr(lhs, env);
                let r = self.emit_expr(rhs, env);
                format!(
                    "cute::irange({}, {}, {})",
                    l,
                    r,
                    if *inclusive { "true" } else { "false" }
                )
            }
            ExprKind::Coalesce { lhs, rhs } => {
                let l = self.emit_expr(lhs, env);
                let r = if is_integral(&rhs.ty) && expr.ty == Ty::Float {
                    format!("static_cast<double>({})", self.emit_expr(rhs, env))
                } else {
                    self.emit_expr(rhs, env)
                };
                format!("cute::coalesce({}, {})", l, r)
            }
            ExprKind::If {
                cond,
                then_block,
                else_expr,
            } => {
                if expr.ty == Ty::Unit {
                    let mut tmp = String::new();
                    self.emit_if_stmt(cond, then_block, else_expr.as_deref(), env, &mut tmp, 0);
                    tmp
                } else {
                    let cty = cpp_type(&expr.ty);
                    let mut body = String::new();
                    self.emit_if_value(cond, then_block, else_expr.as_deref(), env, &expr.ty, &mut body, 1);
                    format!("([&]() -> {} {{\n{}}}())", cty, body)
                }
            }
            ExprKind::IfLet {
                name,
                expr: inner,
                then_block,
                else_expr,
            } => self.emit_iflet_value(expr, name, inner, then_block, else_expr.as_deref(), env),
            ExprKind::Match { scrutinee, arms } => self.emit_match_value(expr, scrutinee, arms, env),
            ExprKind::Block(block) => {
                let cty = cpp_type(&expr.ty);
                let mut body = String::new();
                env.push();
                self.emit_block_value(block, env, &expr.ty, &mut body, 1);
                env.pop();
                format!("([&]() -> {} {{\n{}}}())", cty, body)
            }
            ExprKind::Closure { params, body } => self.emit_closure(params, body, env),
            ExprKind::Array(items) => {
                let cty = cpp_type(&expr.ty);
                let xs: Vec<String> = items.iter().map(|i| self.emit_expr(i, env)).collect();
                format!("{}{{{}}}", cty, xs.join(", "))
            }
            ExprKind::MapLit(items) => {
                let cty = cpp_type(&expr.ty);
                if items.is_empty() {
                    format!("{}{{}}", cty)
                } else {
                    let xs: Vec<String> = items
                        .iter()
                        .map(|(k, v)| format!("{{{}, {}}}", self.emit_expr(k, env), self.emit_expr(v, env)))
                        .collect();
                    format!("{}{{{}}}", cty, xs.join(", "))
                }
            }
            ExprKind::Assign { target, op, value } => {
                let mut tmp = String::new();
                self.emit_assign(target, op, value, env, &mut tmp, 0);
                tmp.trim().trim_end_matches(';').to_string()
            }
            ExprKind::Try(inner) => {
                let v = self.emit_expr(inner, env);
                format!("({}).value()", v)
            }
            ExprKind::Force(inner) => {
                if let Some(inner_ty) = nullable_inner(&inner.ty) {
                    let v = self.emit_expr(inner, env);
                    match inner_ty {
                        Ty::Optional(_) => format!("cute::force_unwrap({}, \"force\")", v),
                        Ty::Object { .. } => v,
                        _ => v,
                    }
                } else {
                    self.emit_expr(inner, env)
                }
            }
            ExprKind::Await(inner) => self.emit_await(inner, env),
            ExprKind::Else { expr: inner, fallback } => self.emit_else_expr(expr, inner, fallback, env),
        }
    }

    fn emit_ident(&self, name: &str, env: &EmitEnv) -> String {
        if env.has(name) {
            return name.to_string();
        }
        if let Some(obj) = &env.self_obj {
            if let Some(prop) = self.sym.find_prop(obj, name) {
                return format!("{}()", prop.getter);
            }
            if self.sym.find_field(obj, name).is_some() {
                return format!("this->{}", name);
            }
            if self.sym.find_signal(obj, name).is_some() {
                return format!("this->{}", name);
            }
        }
        if let Some(st) = &env.self_struct {
            if let Some(info) = self.sym.structs.get(st) {
                if info.fields.iter().any(|(n, _)| n == name) {
                    return format!("this->{}", name);
                }
            }
        }
        name.to_string()
    }

    fn emit_string_lit(&mut self, parts: &[StringPart], env: &mut EmitEnv) -> String {
        if parts.iter().all(|p| matches!(p, StringPart::Lit(_))) {
            let mut s = String::new();
            for p in parts {
                if let StringPart::Lit(l) = p {
                    s.push_str(l);
                }
            }
            return cpp_string(&s);
        }
        let mut pieces: Vec<String> = Vec::new();
        for p in parts {
            match p {
                StringPart::Lit(l) => {
                    if !l.is_empty() {
                        pieces.push(cpp_string(l));
                    }
                }
                StringPart::Expr(e) => {
                    let v = self.emit_expr(e, env);
                    pieces.push(format!("cute::str({})", v));
                }
            }
        }
        if pieces.is_empty() {
            "QString()".to_string()
        } else {
            format!("({})", pieces.join(" + "))
        }
    }

    fn emit_member(&mut self, expr: &Expr, obj: &Expr, name: &str, optional: bool, env: &mut EmitEnv) -> String {
        // Type-qualified constants
        if let ExprKind::Ident(type_name) = &obj.kind {
            if let Some((_, c)) = self.sym.constant(&[type_name.clone(), name.to_string()]) {
                if let Ty::Enum(en_name) = &expr.ty {
                    if let Some(en) = self.sym.enums.get(en_name) {
                        if !en.is_plain {
                            let case = c.rsplit("::").next().unwrap_or(name);
                            return format!("{}({}{{}})", en.name, c);
                        }
                    }
                }
                return c;
            }
        }
        let recv_ty = obj.ty.clone();
        let opt = optional
            || matches!(
                recv_ty,
                Ty::Object { nullable: true, .. } | Ty::Optional(_) | Ty::Weak(_)
            );
        if opt {
            if let Some(inner) = nullable_inner(&recv_ty) {
                if let Ty::Object { name: cls, .. } = &inner {
                    let recv = self.emit_expr(obj, env);
                    let raw = if matches!(recv_ty, Ty::Object { .. }) {
                        recv.clone()
                    } else if matches!(recv_ty, Ty::Weak(_)) {
                        format!("({}).data()", recv)
                    } else {
                        format!("({}).value()", recv)
                    };
                    let ret_ty = match &expr.ty {
                        Ty::Optional(inner) => (**inner).clone(),
                        other => nullable_inner(other).unwrap_or(expr.ty.clone()),
                    };
                    let cty = format!("std::optional<{}>", cpp_type(&ret_ty));
                    let get = if let Some(prop) = self.sym.find_prop(cls, name) {
                        format!("_o->{}()", prop.getter)
                    } else {
                        format!("_o->{}", name)
                    };
                    return format!(
                        "([&]() -> {} {{ auto* _o = {}; if (_o == nullptr) return std::nullopt; return {}; }}())",
                        cty, raw, get
                    );
                }
            }
        }
        let recv = self.emit_expr(obj, env);
        match &recv_ty {
            Ty::Object { name: cls, .. } => {
                if let Some(prop) = self.sym.find_prop(cls, name) {
                    return format!("({})->{}()", recv, prop.getter);
                }
                if self.sym.find_field(cls, name).is_some() {
                    return format!("({})->{}", recv, name);
                }
                format!("({})->{}", recv, name)
            }
            Ty::Struct(_) => format!("({}).{}", recv, name),
            Ty::Owned(inner) | Ty::Child(inner) | Ty::Weak(inner) => {
                if let Ty::Object { name: cls, .. } = &**inner {
                    if let Some(prop) = self.sym.find_prop(cls, name) {
                        return format!("({})->{}()", recv, prop.getter);
                    }
                    return format!("({})->{}", recv, name);
                }
                format!("({}).{}", recv, name)
            }
            _ => {
                if let Some(prop) = self.sym.find_prop(&object_of(&recv_ty), name) {
                    format!("({})->{}()", recv, prop.getter)
                } else {
                    format!("({}).{}", recv, name)
                }
            }
        }
    }

    fn emit_binary(&mut self, _whole: &Expr, op: &str, lhs: &Expr, rhs: &Expr, env: &mut EmitEnv) -> String {
        if op == "==" || op == "!=" {
            let null_l = matches!(lhs.kind, ExprKind::Null);
            let null_r = matches!(rhs.kind, ExprKind::Null);
            if null_l || null_r {
                let other = if null_l { rhs } else { lhs };
                let v = self.emit_expr(other, env);
                let is_null = format!("cute::is_null({})", v);
                return if op == "==" { is_null } else { format!("!{}", is_null) };
            }
        }
        let l = self.emit_expr(lhs, env);
        let r = self.emit_expr(rhs, env);
        match op {
            "and" => format!("({} && {})", l, r),
            "or" => format!("({} || {})", l, r),
            _ => format!("({} {} {})", l, op, r),
        }
    }

    fn emit_closure(&mut self, params: &[ClosureParam], body: &Expr, env: &mut EmitEnv) -> String {
        let mut env2 = env.clone();
        env2.push();
        let mut ps = Vec::new();
        for p in params {
            env2.declare(&p.name);
            ps.push(format!("auto {}", p.name));
        }
        let body_ty = body.ty.clone();
        let mut code = String::new();
        if body_ty == Ty::Unit {
            self.emit_stmt(
                &Stmt::Expr {
                    expr: body.clone(),
                    span: body.span.clone(),
                },
                &mut env2,
                &mut code,
                1,
            );
            format!("[&]({}) {{\n{}}}", ps.join(", "), code)
        } else if let ExprKind::Block(block) = &body.kind {
            let cty = cpp_type(&body_ty);
            self.emit_block_value(block, &mut env2, &body_ty, &mut code, 1);
            format!("[&]({}) -> {} {{\n{}}}", ps.join(", "), cty, code)
        } else {
            let v = self.emit_expr(body, &mut env2);
            format!("[&]({}) {{ return {}; }}", ps.join(", "), v)
        }
    }

    fn emit_if_value(
        &mut self,
        cond: &Expr,
        then_block: &Block,
        else_expr: Option<&Expr>,
        env: &mut EmitEnv,
        ty: &Ty,
        out: &mut String,
        ind: usize,
    ) {
        let pad = "    ".repeat(ind);
        let c = self.emit_expr(cond, env);
        out.push_str(&format!("{}if ({}) {{\n", pad, c));
        env.push();
        self.emit_block_value(then_block, env, ty, out, ind + 1);
        env.pop();
        if let Some(el) = else_expr {
            out.push_str(&format!("{}}} else {{\n", pad));
            env.push();
            match &el.kind {
                ExprKind::Block(b) => {
                    self.emit_block_value(b, env, ty, out, ind + 1);
                }
                ExprKind::If {
                    cond: c2,
                    then_block: tb,
                    else_expr: e2,
                } => {
                    self.emit_if_value(cond, then_block, None, env, ty, out, ind);
                    let _ = (c2, tb, e2, cond, then_block);
                }
                _ => {
                    let v = self.emit_expr(el, env);
                    out.push_str(&format!("{}return {};\n", "    ".repeat(ind + 1), v));
                }
            }
            env.pop();
            out.push_str(&format!("{}}}\n", pad));
        } else {
            out.push_str(&format!("{}}} else {{\n{}    return {{}};\n{}}}\n", pad, pad, pad));
        }
    }

    fn emit_iflet_value(
        &mut self,
        whole: &Expr,
        name: &str,
        inner: &Expr,
        then_block: &Block,
        else_expr: Option<&Expr>,
        env: &mut EmitEnv,
    ) -> String {
        let cty = cpp_type(&whole.ty);
        let v = self.emit_expr(inner, env);
        let optional = matches!(inner.ty, Ty::Optional(_));
        let inner_ty = nullable_inner(&inner.ty).unwrap_or(Ty::Unknown);
        let mut body = String::new();
        body.push_str(&format!("    if (auto _let = {}) {{\n", v));
        if optional {
            body.push_str(&format!("        {} {} = *_let;\n", cpp_type(&inner_ty), name));
        } else {
            body.push_str(&format!("        auto* {} = _let;\n", name));
        }
        env.push();
        env.declare(name);
        self.emit_block_value(then_block, env, &whole.ty, &mut body, 2);
        env.pop();
        if let Some(el) = else_expr {
            body.push_str("    } else {\n");
            env.push();
            self.emit_value_snippet(el, env, &whole.ty, &mut body, 2);
            env.pop();
            body.push_str("    }\n");
        } else {
            body.push_str("    } else {\n        return {};\n    }\n");
        }
        format!("([&]() -> {} {{\n{}}}())", cty, body)
    }

    fn emit_value_snippet(&mut self, e: &Expr, env: &mut EmitEnv, ty: &Ty, out: &mut String, ind: usize) {
        let pad = "    ".repeat(ind);
        match &e.kind {
            ExprKind::Block(b) => {
                self.emit_block_value(b, env, ty, out, ind);
            }
            ExprKind::If {
                cond,
                then_block,
                else_expr,
            } => {
                let c = self.emit_expr(cond, env);
                out.push_str(&format!("{}if ({}) {{\n", pad, c));
                env.push();
                self.emit_block_value(then_block, env, ty, out, ind + 1);
                env.pop();
                out.push_str(&format!("{}}} else {{\n", pad));
                if let Some(el) = else_expr {
                    env.push();
                    self.emit_value_snippet(el, env, ty, out, ind + 1);
                    env.pop();
                } else {
                    out.push_str(&format!("{}return {{}};\n", "    ".repeat(ind + 1)));
                }
                out.push_str(&format!("{}}}\n", pad));
            }
            _ => {
                let v = self.emit_expr(e, env);
                out.push_str(&format!("{}return {};\n", pad, v));
            }
        }
    }

    fn emit_else_expr(&mut self, whole: &Expr, inner: &Expr, fallback: &Block, env: &mut EmitEnv) -> String {
        let cty = cpp_type(&whole.ty);
        let v = self.emit_expr(inner, env);
        let tmp = self.fresh("res");
        let mut body = String::new();
        match &inner.ty {
            Ty::Result(_, _) => {
                body.push_str(&format!("    auto {} = {};\n", tmp, v));
                body.push_str(&format!("    if ({}.isOk()) return {}.value();\n", tmp, tmp));
            }
            Ty::Optional(_) => {
                body.push_str(&format!("    auto {} = {};\n", tmp, v));
                body.push_str(&format!("    if ({}.has_value()) return *{};\n", tmp, tmp));
            }
            Ty::Object { nullable: true, .. } => {
                body.push_str(&format!("    auto* {} = {};\n", tmp, v));
                body.push_str(&format!("    if ({} != nullptr) return *{};\n", tmp, tmp));
            }
            _ => {
                body.push_str(&format!("    auto {} = {};\n", tmp, v));
                body.push_str(&format!("    return {};\n", tmp));
            }
        }
        env.push();
        self.emit_block_value(fallback, env, &whole.ty, &mut body, 1);
        env.pop();
        format!("([&]() -> {} {{\n{}}}())", cty, body)
    }

    fn emit_await(&mut self, inner: &Expr, env: &mut EmitEnv) -> String {
        if let ExprKind::Member { obj, name, .. } = &inner.kind {
            let recv_ty = obj.ty.clone();
            let (norm, mode) = match &recv_ty {
                Ty::Owned(x) | Ty::Child(x) | Ty::Weak(x) => ((**x).clone(), true),
                other => (other.clone(), false),
            };
            if let Ty::Object { name: cls, .. } = &norm {
                let recv = self.emit_expr(obj, env);
                let raw = match &recv_ty {
                    Ty::Owned(_) => format!("({}).get()", recv),
                    Ty::Weak(_) => format!("({}).data()", recv),
                    _ if mode => recv,
                    _ => recv,
                };
                return format!("co_await QCoro::qCoro({}, &{}::{})", raw, cls, name);
            }
        }
        if let ExprKind::Call { callee, args } = &inner.kind {
            if let ExprKind::Ident(n) = &callee.kind {
                if n == "sleep" {
                    let a = args
                        .first()
                        .map(|a| self.emit_expr(&a.value, env))
                        .unwrap_or_else(|| "0".to_string());
                    return format!("co_await QCoro::sleep({})", a);
                }
            }
        }
        let v = self.emit_expr(inner, env);
        format!("co_await {}", v)
    }

    fn emit_call(&mut self, whole: &Expr, callee: &Expr, args: &[CallArg], env: &mut EmitEnv) -> String {
        if let ExprKind::Member { obj, name, .. } = &callee.kind {
            // Type-qualified calls
            if let ExprKind::Ident(type_name) = &obj.kind {
                if is_type_name(self.sym, type_name) {
                    return self.emit_static_or_ctor(whole, type_name, name, args, env);
                }
                if type_name == "String" && name == "fromUtf8" {
                    let a = args
                        .first()
                        .map(|a| self.emit_expr(&a.value, env))
                        .unwrap_or_else(|| "QByteArray()".to_string());
                    return format!("QString::fromUtf8({})", a);
                }
            }
            let recv_ty = obj.ty.clone();
            let recv_expr = self.emit_expr(obj, env);
            let nullable = nullable_inner(&recv_ty).is_some();
            if nullable {
                let inner = nullable_inner(&recv_ty).unwrap();
                let ret_inner = match &whole.ty {
                    Ty::Optional(t) => (**t).clone(),
                    Ty::Object { name, .. } => Ty::Object {
                        name: name.clone(),
                        nullable: false,
                    },
                    other => other.clone(),
                };
                let cty = format!("std::optional<{}>", cpp_type(&ret_inner));
                let raw = match &recv_ty {
                    Ty::Object { .. } => recv_expr.clone(),
                    Ty::Weak(_) => format!("({}).data()", recv_expr),
                    Ty::Optional(_) => format!("({}).value()", recv_expr),
                    _ => recv_expr.clone(),
                };
                let mut inner_env = env.clone();
                let call = self.emit_method_on_raw(&inner, name, args, &raw, &mut inner_env, None);
                return format!(
                    "([&]() -> {} {{ auto* _o = {}; if (_o == nullptr) return std::nullopt; return {}; }}())",
                    cty, raw, call
                );
            }
            let (norm_ty, norm_recv) = match &recv_ty {
                Ty::Owned(inner) | Ty::Child(inner) => ((**inner).clone(), recv_expr.clone()),
                Ty::Weak(inner) => ((**inner).clone(), format!("({}).data()", recv_expr)),
                _ => (recv_ty.clone(), recv_expr.clone()),
            };
            return self.emit_method_on_raw(&norm_ty, name, args, &norm_recv, env, Some(whole));
        }
        if let ExprKind::Ident(name) = &callee.kind {
            if name == "print" {
                let a = args
                    .first()
                    .map(|a| self.emit_expr(&a.value, env))
                    .unwrap_or_else(|| "QString()".to_string());
                return format!("cute::print({})", a);
            }
            if name == "sleep" {
                let a = args
                    .first()
                    .map(|a| self.emit_expr(&a.value, env))
                    .unwrap_or_else(|| "0".to_string());
                return format!("QCoro::sleep({})", a);
            }
            if name == "abs" || name == "min" || name == "max" {
                let xs: Vec<String> = args.iter().map(|a| self.emit_expr(&a.value, env)).collect();
                return format!("cute::{}({})", name, xs.join(", "));
            }
            if name == "Ok" {
                let a = args.first().map(|a| self.emit_expr(&a.value, env)).unwrap_or_default();
                return format!("cute::Ok{{{}}}", a);
            }
            if name == "Err" {
                let a = args.first().map(|a| self.emit_expr(&a.value, env)).unwrap_or_default();
                return format!("cute::Err{{{}}}", a);
            }
            if let Some(sig) = self.sym.functions.get(name).cloned() {
                let xs: Vec<String> = args
                    .iter()
                    .enumerate()
                    .map(|(i, a)| {
                        let exp = sig.params.get(i).map(|p| &p.1);
                        self.emit_arg(&a.value, exp, env)
                    })
                    .collect();
                return format!("{}({})", name, xs.join(", "));
            }
            if let Some(obj_name) = env.self_obj.clone() {
                if env.has(name) {
                    // closure/local function
                } else if let Some(sig) = self
                    .sym
                    .objects
                    .get(&obj_name)
                    .and_then(|i| i.methods.get(name))
                    .cloned()
                {
                    let xs: Vec<String> = args
                        .iter()
                        .enumerate()
                        .map(|(i, a)| self.emit_arg(&a.value, sig.params.get(i).map(|p| &p.1), env))
                        .collect();
                    return format!("this->{}({})", name, xs.join(", "));
                } else if let Some(params) = self.sym.find_signal(&obj_name, name) {
                    let xs: Vec<String> = args
                        .iter()
                        .enumerate()
                        .map(|(i, a)| self.emit_arg(&a.value, params.get(i).map(|p| &p.1), env))
                        .collect();
                    return format!("emit {}({})", name, xs.join(", "));
                } else if let Some(m) = self.sym.find_method(&obj_name, name) {
                    let ps = m.params();
                    let xs: Vec<String> = args
                        .iter()
                        .enumerate()
                        .map(|(i, a)| self.emit_arg(&a.value, ps.get(i).map(|p| &p.1), env))
                        .collect();
                    return format!("this->{}({})", name, xs.join(", "));
                }
            }
            if is_type_name(self.sym, name) {
                return self.emit_ctor(whole, name, args, env);
            }
            let xs: Vec<String> = args.iter().map(|a| self.emit_expr(&a.value, env)).collect();
            return format!("{}({})", name, xs.join(", "));
        }
        let c = self.emit_expr(callee, env);
        let xs: Vec<String> = args.iter().map(|a| self.emit_expr(&a.value, env)).collect();
        format!("({})({})", c, xs.join(", "))
    }

    fn emit_method_on_raw(
        &mut self,
        recv_ty: &Ty,
        name: &str,
        args: &[CallArg],
        recv: &str,
        env: &mut EmitEnv,
        whole: Option<&Expr>,
    ) -> String {
        match recv_ty {
            Ty::String => {
                let xs: Vec<String> = args
                    .iter()
                    .enumerate()
                    .map(|(i, a)| {
                        let exp = match name {
                            "split" | "startsWith" | "indexOf" => Some(Ty::String),
                            "left" => Some(Ty::Int),
                            "mid" => Some(Ty::Int),
                            _ => None,
                        };
                        let _ = i;
                        self.emit_arg(&a.value, exp.as_ref(), env)
                    })
                    .collect();
                match name {
                    "length" | "size" => format!("({}).size()", recv),
                    "split" => format!("({}).split({})", recv, xs.join(", ")),
                    "trimmed" | "toUpper" | "toLower" | "isEmpty" | "startsWith" | "indexOf" | "left" | "mid" => {
                        format!("({}).{}({})", recv, name, xs.join(", "))
                    }
                    _ => format!("({}).{}({})", recv, name, xs.join(", ")),
                }
            }
            Ty::List(inner) => match name {
                "append" => {
                    let xs: Vec<String> = args.iter().map(|a| self.emit_arg(&a.value, Some(inner), env)).collect();
                    format!("({}).append({})", recv, xs.join(", "))
                }
                "size" | "length" => format!("({}).size()", recv),
                "isEmpty" | "contains" => {
                    let xs: Vec<String> = args.iter().map(|a| self.emit_arg(&a.value, Some(inner), env)).collect();
                    format!("({}).{}({})", recv, name, xs.join(", "))
                }
                "join" => {
                    let xs: Vec<String> = args
                        .iter()
                        .map(|a| self.emit_arg(&a.value, Some(&Ty::String), env))
                        .collect();
                    format!("cute::join({}, {})", recv, xs.join(", "))
                }
                "sorted" => format!("cute::sorted({})", recv),
                "map" => {
                    let xs: Vec<String> = args.iter().map(|a| self.emit_expr(&a.value, env)).collect();
                    format!("cute::map({}, {})", recv, xs.join(", "))
                }
                "filter" => {
                    let xs: Vec<String> = args.iter().map(|a| self.emit_expr(&a.value, env)).collect();
                    format!("cute::filter({}, {})", recv, xs.join(", "))
                }
                _ => {
                    let xs: Vec<String> = args.iter().map(|a| self.emit_expr(&a.value, env)).collect();
                    format!("({}).{}({})", recv, name, xs.join(", "))
                }
            },
            Ty::Map(k, v) => match name {
                "value" => {
                    let xs: Vec<String> = args
                        .iter()
                        .enumerate()
                        .map(|(i, a)| {
                            let exp = if i == 0 { Some(&**k) } else { Some(&**v) };
                            self.emit_arg(&a.value, exp, env)
                        })
                        .collect();
                    format!("({}).value({})", recv, xs.join(", "))
                }
                "keys" => format!("({}).keys()", recv),
                "size" | "length" => format!("({}).size()", recv),
                "contains" => {
                    let xs: Vec<String> = args.iter().map(|a| self.emit_arg(&a.value, Some(k), env)).collect();
                    format!("({}).contains({})", recv, xs.join(", "))
                }
                _ => {
                    let xs: Vec<String> = args.iter().map(|a| self.emit_expr(&a.value, env)).collect();
                    format!("({}).{}({})", recv, name, xs.join(", "))
                }
            },
            Ty::Range => match name {
                "map" => {
                    let xs: Vec<String> = args.iter().map(|a| self.emit_expr(&a.value, env)).collect();
                    format!("cute::map({}, {})", recv, xs.join(", "))
                }
                "filter" => {
                    let xs: Vec<String> = args.iter().map(|a| self.emit_expr(&a.value, env)).collect();
                    format!("cute::filter({}, {})", recv, xs.join(", "))
                }
                _ => {
                    let xs: Vec<String> = args.iter().map(|a| self.emit_expr(&a.value, env)).collect();
                    format!("({}).{}({})", recv, name, xs.join(", "))
                }
            },
            Ty::Struct(st) => {
                let exp_tys: Vec<Ty> = self
                    .sym
                    .structs
                    .get(st)
                    .and_then(|i| i.methods.get(name))
                    .map(|s| s.params.iter().map(|p| p.1.clone()).collect())
                    .unwrap_or_default();
                let xs: Vec<String> = args
                    .iter()
                    .enumerate()
                    .map(|(i, a)| self.emit_arg(&a.value, exp_tys.get(i), env))
                    .collect();
                format!("({}).{}({})", recv, name, xs.join(", "))
            }
            Ty::Value(v) => {
                let m = self.sym.bindings.find_value_method(v, name);
                let xs: Vec<String> = args
                    .iter()
                    .enumerate()
                    .map(|(i, a)| {
                        let exp = m.as_ref().and_then(|m| m.params.get(i).map(|p| &p.ty));
                        self.emit_arg(&a.value, exp, env)
                    })
                    .collect();
                format!("({}).{}({})", recv, name, xs.join(", "))
            }
            Ty::Object { name: cls, .. } => {
                if let Some(m) = self.sym.find_method(cls, name) {
                    match &m {
                        MethodRes::Binding(b) => {
                            let ps = &b.params;
                            let xs: Vec<String> = args
                                .iter()
                                .enumerate()
                                .map(|(i, a)| self.emit_arg(&a.value, ps.get(i).map(|p| &p.ty), env))
                                .collect();
                            if b.transfer_self {
                                let target = "_self".to_string();
                                let call = format!("{}->{}({})", target, name, xs.join(", "));
                                if b.ret == Ty::Unit {
                                    return format!("cute::transfer({}, [&](auto* _self) {{ {}; }})", recv, call);
                                }
                                return format!("cute::transfer({}, [&](auto* _self) {{ return {}; }})", recv, call);
                            }
                            let xs: Vec<String> = xs
                                .into_iter()
                                .enumerate()
                                .map(|(i, s)| {
                                    if let Some(p) = ps.get(i) {
                                        if p.transfer && matches!(args[i].value.ty, Ty::Owned(_)) {
                                            return format!("({}).release()", s);
                                        }
                                    }
                                    s
                                })
                                .collect();
                            let call = format!("({})->{}({})", recv, name, xs.join(", "));
                            if let Some(kind) = b.ret_owned {
                                let inner = object_of(&b.ret);
                                let deferred = if kind == OwnedKind::DeleteLater { ", true" } else { "" };
                                return format!("cute::Owned<{}>{{{}{}}}", inner, call, deferred);
                            }
                            return call;
                        }
                        MethodRes::User(sig) => {
                            let xs: Vec<String> = args
                                .iter()
                                .enumerate()
                                .map(|(i, a)| self.emit_arg(&a.value, sig.params.get(i).map(|p| &p.1), env))
                                .collect();
                            return format!("({})->{}({})", recv, name, xs.join(", "));
                        }
                    }
                }
                if self.sym.find_signal(cls, name).is_some() {
                    let xs: Vec<String> = args.iter().map(|a| self.emit_expr(&a.value, env)).collect();
                    return format!("emit ({})->{}({})", recv, name, xs.join(", "));
                }
                let xs: Vec<String> = args.iter().map(|a| self.emit_expr(&a.value, env)).collect();
                let _ = whole;
                format!("({})->{}({})", recv, name, xs.join(", "))
            }
            _ => {
                let xs: Vec<String> = args.iter().map(|a| self.emit_expr(&a.value, env)).collect();
                format!("({}).{}({})", recv, name, xs.join(", "))
            }
        }
    }

    fn emit_arg(&mut self, e: &Expr, expected: Option<&Ty>, env: &mut EmitEnv) -> String {
        let mut v = self.emit_expr(e, env);
        if let Some(exp) = expected {
            match exp {
                Ty::Int32 => {
                    if !matches!(e.ty, Ty::Int32) {
                        v = format!("static_cast<int>({})", v);
                    }
                }
                Ty::Float => {
                    if is_integral(&e.ty) {
                        v = format!("static_cast<double>({})", v);
                    }
                }
                Ty::Object { .. } | Ty::Child(_) | Ty::Weak(_) => {
                    if matches!(e.ty, Ty::Owned(_)) {
                        v = format!("({}).get()", v);
                    }
                }
                _ => {}
            }
        }
        v
    }

    fn emit_static_or_ctor(
        &mut self,
        whole: &Expr,
        type_name: &str,
        name: &str,
        args: &[CallArg],
        env: &mut EmitEnv,
    ) -> String {
        if let Some(en) = self.sym.enums.get(type_name).cloned() {
            if let Some(case) = en.cases.iter().find(|c| c.name == name) {
                let args_cpp = self.emit_case_args(&case.fields, args, env);
                if en.is_plain {
                    return format!("{}::{}", en.cpp_name, name);
                }
                return format!(
                    "{}({}::{}{{ {}{} }})",
                    en.name,
                    en.name,
                    name,
                    args_cpp,
                    if args_cpp.is_empty() { "" } else { " " }
                );
            }
        }
        if let Some((_, _)) = self.sym.constant(&[type_name.to_string(), name.to_string()]) {
            return format!("{}::{}", type_name, name);
        }
        // static binding methods
        if let Some(m) = self.sym.bindings.find_method(type_name, name) {
            if m.is_static {
                let xs: Vec<String> = args
                    .iter()
                    .enumerate()
                    .map(|(i, a)| self.emit_arg(&a.value, m.params.get(i).map(|p| &p.ty), env))
                    .collect();
                let mut call = format!("{}::{}({})", type_name, name, xs.join(", "));
                if let Some(kind) = m.ret_owned {
                    let inner = object_of(&m.ret);
                    let deferred = if kind == OwnedKind::DeleteLater { ", true" } else { "" };
                    call = format!("cute::Owned<{}>{{{}{}}}", inner, call, deferred);
                }
                return call;
            }
        }
        if let Some(m) = self.sym.bindings.find_value_method(type_name, name) {
            if m.is_static {
                let xs: Vec<String> = args
                    .iter()
                    .enumerate()
                    .map(|(i, a)| self.emit_arg(&a.value, m.params.get(i).map(|p| &p.ty), env))
                    .collect();
                return format!("{}::{}({})", type_name, name, xs.join(", "));
            }
        }
        let _ = whole;
        let xs: Vec<String> = args.iter().map(|a| self.emit_expr(&a.value, env)).collect();
        format!("{}::{}({})", type_name, name, xs.join(", "))
    }

    fn emit_case_args(&mut self, fields: &[(String, Ty)], args: &[CallArg], env: &mut EmitEnv) -> String {
        let mut parts: Vec<String> = Vec::new();
        for (i, (fname, fty)) in fields.iter().enumerate() {
            if let Some(a) = args
                .iter()
                .find(|a| a.name.as_deref() == Some(fname.as_str()))
                .or_else(|| args.get(i))
            {
                parts.push(self.emit_arg(&a.value, Some(fty), env));
            } else {
                parts.push(format!("{}{{}}", cpp_type(fty)));
            }
        }
        parts.join(", ")
    }

    fn emit_ctor(&mut self, whole: &Expr, name: &str, args: &[CallArg], env: &mut EmitEnv) -> String {
        // User struct
        if let Some(st) = self.sym.structs.get(name).cloned() {
            let mut parts = Vec::new();
            for (i, (fname, fty)) in st.fields.iter().enumerate() {
                if let Some(a) = args
                    .iter()
                    .find(|a| a.name.as_deref() == Some(fname.as_str()))
                    .or_else(|| args.get(i))
                {
                    parts.push(self.emit_arg(&a.value, Some(fty), env));
                } else {
                    parts.push(format!("{}{{}}", cpp_type(fty)));
                }
            }
            return format!("{}{{ {} }}", name, parts.join(", "));
        }
        // User object
        if self.sym.names.objects.contains(name) {
            let mut set_stmts = String::new();
            let mut parent_expr: Option<String> = None;
            for a in args {
                if a.name.as_deref() == Some("parent") {
                    parent_expr = Some(self.emit_as_object(&a.value, env));
                } else if let Some(prop) = self.sym.find_prop(name, a.name.as_deref().unwrap_or("")) {
                    let v = self.emit_arg(&a.value, Some(&prop.ty), env);
                    let pname = a.name.as_deref().unwrap_or("");
                    set_stmts.push_str(&format!("        _self.set{}({});\n", cap(pname), v));
                } else if let Some(flder) = a.name.clone() {
                    let v = self.emit_expr(&a.value, env);
                    set_stmts.push_str(&format!("        _self.{} = {};\n", flder, v));
                }
            }
            let body = if set_stmts.is_empty() {
                "        (void)_self;\n".to_string()
            } else {
                set_stmts
            };
            let owned = matches!(whole.ty, Ty::Owned(_));
            if owned {
                return format!("cute::make_owned<{}>([&]({}& _self) {{\n{}}})", name, name, body);
            }
            let parent = parent_expr.unwrap_or_else(|| "nullptr".to_string());
            return format!(
                "cute::make_child<{}>({}, [&]({}& _self) {{\n{}}})",
                name, parent, name, body
            );
        }
        // Binding value class
        if let Some(v) = self.sym.bindings.values.get(name).cloned() {
            let chosen = self.choose_init(&v.inits, args);
            let xs = self.emit_init_args(&chosen, args, env, name);
            let _ = xs;
            return format!("{}({})", name, xs);
        }
        // Binding object class
        if let Some(class) = self.sym.bindings.classes.get(name).cloned() {
            let chosen = self.choose_init(&class.inits, args);
            let args_cpp = self.emit_init_args(&chosen, args, env, name);
            let mut new_expr = if (name == "QApplication" || name == "QGuiApplication") && args.len() == 1 {
                format!("new {}(cute::argc(), cute::argv())", name)
            } else {
                format!("new {}({})", name, args_cpp)
            };
            if matches!(whole.ty, Ty::Owned(_)) {
                return format!("cute::Owned<{}>{{{}}}", name, new_expr);
            }
            return new_expr;
        }
        let xs: Vec<String> = args.iter().map(|a| self.emit_expr(&a.value, env)).collect();
        format!("{}({})", name, xs.join(", "))
    }

    fn choose_init(&self, inits: &[crate::bindings::InitInfo], args: &[CallArg]) -> Vec<crate::bindings::ParamInfo> {
        for init in inits {
            if init.params.len() >= args.len() {
                let mut ok = true;
                for (i, arg) in args.iter().enumerate() {
                    match &arg.name {
                        Some(n) => {
                            if !init.params.iter().any(|p| &p.name == n) {
                                ok = false;
                                break;
                            }
                        }
                        None => {
                            if i >= init.params.len() {
                                ok = false;
                                break;
                            }
                        }
                    }
                }
                if ok {
                    return init.params.clone();
                }
            }
        }
        Vec::new()
    }

    fn emit_init_args(
        &mut self,
        params: &[crate::bindings::ParamInfo],
        args: &[CallArg],
        env: &mut EmitEnv,
        class_name: &str,
    ) -> String {
        let mut out = Vec::new();
        for (i, p) in params.iter().enumerate() {
            let a = args
                .iter()
                .find(|a| a.name.as_deref() == Some(p.name.as_str()))
                .or_else(|| args.get(i));
            if let Some(a) = a {
                if (class_name == "QApplication" || class_name == "QGuiApplication")
                    && args.len() == 1
                    && p.name == "args"
                {
                    continue;
                }
                let mut v = self.emit_arg(&a.value, Some(&p.ty), env);
                if p.parent && matches!(a.value.ty, Ty::Owned(_)) {
                    v = format!("({}).get()", v);
                }
                out.push(v);
            } else if !p.has_default {
                out.push(format!("{}()", cpp_type(&p.ty)));
            }
        }
        out.join(", ")
    }

    fn emit_as_object(&mut self, e: &Expr, env: &mut EmitEnv) -> String {
        let v = self.emit_expr(e, env);
        if matches!(e.ty, Ty::Owned(_)) {
            format!("({}).get()", v)
        } else {
            v
        }
    }

    // ---- object tree ----

    fn emit_tree_child_ctor(
        &mut self,
        child: &TreeChild,
        container: &str,
        parent_layout: Option<&str>,
        counter: &mut usize,
        env: &mut EmitEnv,
    ) -> String {
        let mut out = String::new();
        *counter += 1;
        let is_layout = child.ty.ends_with("Layout");
        let local = if is_layout {
            format!("_lay_{}_{}", child.ty, *counter)
        } else {
            format!("_child_{}", *counter)
        };
        let var = local.clone();
        out.push_str(&format!("    {}* {} = new {}();\n", child.ty, local, child.ty));
        if let Some(n) = &child.name {
            out.push_str(&format!("    this->{} = {};\n", n, local));
        }
        // entries: bindings and handlers and children
        let mut dynamic_bindings: Vec<(&str, &Expr)> = Vec::new();
        for e in &child.entries {
            match e {
                TreeEntry::Binding { prop, expr, .. } => {
                    let deps = self.binding_dep_info(expr, env.self_obj.as_deref());
                    if deps.is_empty() {
                        if let Some(p) = self.sym.find_prop(&child.ty, prop) {
                            let val = self.emit_arg(expr, Some(&p.ty), env);
                            out.push_str(&format!("    {}->{}({});\n", var, p.setter, val));
                        }
                    } else {
                        dynamic_bindings.push((prop.as_str(), expr));
                    }
                }
                TreeEntry::Handler { target, args, body, .. } => {
                    let sig_name = target.last().cloned().unwrap_or_default();
                    let sender = &var;
                    out.push_str(&self.emit_connect_child(
                        &child.ty,
                        sender,
                        &sig_name,
                        args.as_deref(),
                        body,
                        env,
                        "this",
                    ));
                }
                TreeEntry::Child(ch) => {
                    let sub =
                        self.emit_tree_child_ctor(ch, if is_layout { &var } else { &var }, Some(&var), counter, env);
                    out.push_str(&sub);
                }
            }
        }
        if is_layout {
            if let Some(pl) = parent_layout {
                out.push_str(&format!("    {}->addLayout({});\n", pl, var));
            } else {
                out.push_str(&format!("    this->setLayout({});\n", var));
            }
        } else if let Some(pl) = parent_layout {
            out.push_str(&format!("    {}->addWidget({});\n", pl, var));
        }
        // dynamic bindings after parent setup? emit after entire construction happens later via ctor finish; collect into env? we emit connect immediately after creation:
        for (prop, expr) in dynamic_bindings {
            let pname = match self.sym.find_prop(&child.ty, prop) {
                Some(p) => p,
                None => continue,
            };
            let deps = self.binding_dep_info(expr, env.self_obj.as_deref());
            let val = self.emit_arg(expr, Some(&pname.ty), env);
            let lam = self.fresh("apply");
            out.push_str(&format!(
                "    auto {} = [this, {}]() {{ {}->{}({}); }};\n",
                lam, var, var, pname.setter, val
            ));
            for (sender, cls, sig) in deps {
                if sender == "self" {
                    let objn = env.self_obj.clone().unwrap_or_default();
                    out.push_str(&format!(
                        "    QObject::connect(this, &{}::{}, this, {});\n",
                        objn, sig, lam
                    ));
                } else {
                    out.push_str(&format!(
                        "    QObject::connect(this->{}, &{}::{}, this, {});\n",
                        sender, cls, sig, lam
                    ));
                }
            }
            out.push_str(&format!("    {}();\n", lam));
        }
        out
    }

    fn binding_dep_info(&self, expr: &Expr, object: Option<&str>) -> Vec<(String, String, String)> {
        let mut out = Vec::new();
        if let Some(obj) = object {
            self.walk_binding_deps(expr, obj, &mut out);
        }
        // dedup
        let mut seen = HashSet::new();
        out.into_iter().filter(|x| seen.insert(x.clone())).collect()
    }

    fn walk_binding_deps(&self, expr: &Expr, object: &str, out: &mut Vec<(String, String, String)>) {
        match &expr.kind {
            ExprKind::Member { obj, name, .. } => {
                if let ExprKind::Ident(n) = &obj.kind {
                    if n == "self" {
                        if let Some(prop) = self.sym.find_prop(object, name) {
                            if let Some(sig) = prop.notify {
                                out.push(("self".to_string(), object.to_string(), sig));
                            }
                        }
                    } else if let Some(field) = self.sym.find_field(object, n) {
                        if let Some(cls) = object_ptr_type(&field.ty) {
                            let cls = cls.trim_end_matches('*').to_string();
                            if let Some(prop) = self.sym.find_prop(&cls, name) {
                                if let Some(sig) = prop.notify {
                                    out.push((n.clone(), cls, sig));
                                }
                            }
                        }
                    }
                }
                self.walk_binding_deps(obj, object, out);
            }
            ExprKind::Ident(n) => {
                if let Some(prop) = self.sym.find_prop(object, n) {
                    if let Some(sig) = prop.notify {
                        out.push(("self".to_string(), object.to_string(), sig));
                    }
                }
            }
            ExprKind::StringLit(parts) => {
                for p in parts {
                    if let StringPart::Expr(e) = p {
                        self.walk_binding_deps(e, object, out);
                    }
                }
            }
            ExprKind::Binary { lhs, rhs, .. } | ExprKind::Coalesce { lhs, rhs } | ExprKind::Range { lhs, rhs, .. } => {
                self.walk_binding_deps(lhs, object, out);
                self.walk_binding_deps(rhs, object, out);
            }
            ExprKind::Unary { expr, .. } | ExprKind::Force(expr) | ExprKind::Try(expr) | ExprKind::Await(expr) => {
                self.walk_binding_deps(expr, object, out);
            }
            ExprKind::Call { callee, args } => {
                self.walk_binding_deps(callee, object, out);
                for a in args {
                    self.walk_binding_deps(&a.value, object, out);
                }
            }
            ExprKind::If {
                cond,
                then_block,
                else_expr,
            } => {
                self.walk_binding_deps(cond, object, out);
                self.walk_block_binding_deps(then_block, object, out);
                if let Some(e) = else_expr {
                    self.walk_binding_deps(e, object, out);
                }
            }
            ExprKind::Block(b) => self.walk_block_binding_deps(b, object, out),
            ExprKind::Else { expr, fallback } => {
                self.walk_binding_deps(expr, object, out);
                self.walk_block_binding_deps(fallback, object, out);
            }
            _ => {}
        }
    }

    fn walk_block_binding_deps(&self, block: &Block, object: &str, out: &mut Vec<(String, String, String)>) {
        for stmt in &block.stmts {
            if let Stmt::Expr { expr, .. } = stmt {
                self.walk_binding_deps(expr, object, out);
            }
        }
    }

    fn emit_connect_child(
        &mut self,
        class: &str,
        sender: &str,
        sig_name: &str,
        args: Option<&[String]>,
        body: &Block,
        env: &mut EmitEnv,
        context: &str,
    ) -> String {
        let sig_params = self.sym.find_signal(class, sig_name).unwrap_or_default();
        let count = args.map(|a| a.len()).unwrap_or(0).min(sig_params.len());
        let lambda_params: Vec<String> = (0..count)
            .map(|i| {
                let (_pn, pty) = &sig_params[i];
                let name = args.and_then(|a| a.get(i).cloned()).unwrap_or_default();
                format!("{} {}", cpp_type(pty), name)
            })
            .collect();
        let mut env2 = env.clone();
        env2.push();
        for i in 0..count {
            if let Some(name) = args.and_then(|a| a.get(i).cloned()) {
                env2.declare(&name);
            }
        }
        let mut code = String::new();
        for i in 0..count {
            if let Some(name) = args.and_then(|a| a.get(i).cloned()) {
                code.push_str(&format!("    (void){};\n", name));
            }
        }
        self.emit_block(body, &mut env2, &mut code, 1);
        format!(
            "    QObject::connect({}, &{}::{}, {}, [this]({}) {{\n{}}});\n",
            sender,
            class,
            sig_name,
            context,
            lambda_params.join(", "),
            code
        )
    }

    fn emit_object_on_handler(
        &mut self,
        o: &ObjectDecl,
        target: &[String],
        args: &Option<Vec<String>>,
        _context: &Option<Expr>,
        body: &Block,
        env: &mut EmitEnv,
        out: &mut String,
        ind: usize,
    ) {
        let pad = "    ".repeat(ind);
        let (sender, cls, sig) = if target.len() >= 2 {
            let field_name = &target[0];
            let sig_name = &target[1];
            let cls = self
                .sym
                .find_field(&o.name, field_name)
                .and_then(|f| object_ptr_type(&f.ty))
                .map(|s| s.trim_end_matches('*').to_string())
                .unwrap_or_else(|| o.name.clone());
            (format!("this->{}", field_name), cls, sig_name.clone())
        } else {
            let sig_name = target.last().cloned().unwrap_or_default();
            // own prop notify or signal
            let cls = o.name.clone();
            (format!("this"), cls, sig_name)
        };
        let sig_params = self.sym.find_signal(&cls, &sig).unwrap_or_default();
        let count = args.as_ref().map(|a| a.len()).unwrap_or(0).min(sig_params.len());
        let lambda_params: Vec<String> = (0..count)
            .map(|i| {
                let (_pn, pty) = &sig_params[i];
                let name = args.as_ref().and_then(|a| a.get(i).cloned()).unwrap_or_default();
                format!("{} {}", cpp_type(pty), name)
            })
            .collect();
        let mut env2 = env.clone();
        env2.push();
        for i in 0..sig_params.len().min(args.as_ref().map(|a| a.len()).unwrap_or(0)) {
            if let Some(name) = args.as_ref().and_then(|a| a.get(i).cloned()) {
                env2.declare(&name);
            }
        }
        let mut code = String::new();
        for i in 0..count {
            if let Some(name) = args.as_ref().and_then(|a| a.get(i).cloned()) {
                code.push_str(&format!("{}(void){};\n", "    ".repeat(ind + 1), name));
            }
        }
        self.emit_block(body, &mut env2, &mut code, ind + 1);
        out.push_str(&format!(
            "{}QObject::connect({}, &{}::{}, this, [this]({}) {{\n{}{}}});\n",
            pad,
            sender,
            cls,
            sig,
            lambda_params.join(", "),
            code,
            pad
        ));
    }

    fn emit_free_on_handler(
        &mut self,
        target: &[String],
        args: &Option<Vec<String>>,
        context: Option<&Expr>,
        body: &Block,
        env: &mut EmitEnv,
        out: &mut String,
        ind: usize,
    ) {
        let pad = "    ".repeat(ind);
        let (sender_expr, cls, sig) = self.resolve_signal_target(target, env);
        let sig_params = self.sym.find_signal(&cls, &sig).unwrap_or_default();
        let mut env2 = env.clone();
        env2.push();
        let count = args.as_ref().map(|a| a.len()).unwrap_or(0).min(sig_params.len());
        let lambda_params: Vec<String> = (0..count)
            .map(|i| {
                let (_pn, pty) = &sig_params[i];
                let name = args.as_ref().and_then(|a| a.get(i).cloned()).unwrap_or_default();
                env2.declare(&name);
                format!("{} {}", cpp_type(pty), name)
            })
            .collect();
        let ctx_expr = if let Some(c) = context {
            let e = self.emit_expr(c, env);
            if matches!(c.ty, Ty::Owned(_)) {
                format!("({}).get()", e)
            } else {
                e
            }
        } else {
            sender_expr.clone()
        };
        let mut code = String::new();
        for i in 0..count {
            if let Some(name) = args.as_ref().and_then(|a| a.get(i).cloned()) {
                code.push_str(&format!("{}(void){};\n", "    ".repeat(ind + 1), name));
            }
        }
        self.emit_block(body, &mut env2, &mut code, ind + 1);
        out.push_str(&format!(
            "{}QObject::connect({}, &{}::{}, {}, [&]({}) {{\n{}{}}});\n",
            pad,
            sender_expr,
            cls,
            sig,
            ctx_expr,
            lambda_params.join(", "),
            code,
            pad
        ));
    }

    fn resolve_signal_target(&mut self, target: &[String], env: &mut EmitEnv) -> (String, String, String) {
        if target.len() >= 2 {
            let obj_name = &target[0];
            let sig = target.last().cloned().unwrap_or_default();
            let obj_ty = env.lookup_ty(obj_name);
            let sender = self.emit_ident(obj_name, env);
            let cls = match &obj_ty {
                Some(Ty::Owned(inner)) | Some(Ty::Child(inner)) | Some(Ty::Weak(inner)) => object_of(inner),
                Some(Ty::Object { name, .. }) => name.clone(),
                _ => "QObject".to_string(),
            };
            let raw = if matches!(obj_ty, Some(Ty::Owned(_))) {
                format!("({}).get()", sender)
            } else {
                sender
            };
            return (raw, cls, sig);
        }
        (
            "this".to_string(),
            env.self_obj.clone().unwrap_or_else(|| "QObject".to_string()),
            target.last().cloned().unwrap_or_default(),
        )
    }

    fn lookup_var_ty(&self, _name: &str, _env: &EmitEnv) -> Option<Ty> {
        // Types are carried on the expression nodes; this fallback is only used for signal targets.
        // The target object type is filled in by resolve_signal_target_typed when needed.
        None
    }

    // ---- pattern matching ----

    fn emit_match_stmt(
        &mut self,
        scrutinee: &Expr,
        arms: &[MatchArm],
        env: &mut EmitEnv,
        out: &mut String,
        ind: usize,
    ) {
        let pad = "    ".repeat(ind);
        let tmp = self.fresh("scrut");
        let sv = self.emit_expr(scrutinee, env);
        out.push_str(&format!("{}{{ auto {} = {};\n", pad, tmp, sv));
        let inner_ind = ind + 1;
        let inner_pad = "    ".repeat(inner_ind);
        self.emit_match_dispatch(scrutinee, arms, &tmp, env, out, inner_ind, &Ty::Unit, true);
        out.push_str(&format!("{}}}\n", inner_pad_outer(pad.as_str())));
        let _ = inner_pad;
    }

    fn emit_match_value(&mut self, whole: &Expr, scrutinee: &Expr, arms: &[MatchArm], env: &mut EmitEnv) -> String {
        let cty = cpp_type(&whole.ty);
        let tmp = self.fresh("scrut");
        let sv = self.emit_expr(scrutinee, env);
        let mut body = String::new();
        body.push_str(&format!("    auto {} = {};\n", tmp, sv));
        self.emit_match_dispatch(scrutinee, arms, &tmp, env, &mut body, 1, &whole.ty, false);
        format!("([&]() -> {} {{\n{}}}())", cty, body)
    }

    fn emit_match_dispatch(
        &mut self,
        scrutinee: &Expr,
        arms: &[MatchArm],
        tmp: &str,
        env: &mut EmitEnv,
        out: &mut String,
        ind: usize,
        ret_ty: &Ty,
        stmt_mode: bool,
    ) {
        let sty = scrutinee.ty.clone();
        match &sty {
            Ty::Result(ok, err) => {
                self.emit_result_match(arms, tmp, &ok, &err, env, out, ind, ret_ty, stmt_mode);
            }
            Ty::Enum(en) => {
                if let Some(sym) = self.sym.enums.get(en).cloned() {
                    if sym.is_plain {
                        self.emit_enum_if_chain(
                            sym.cpp_name.as_str(),
                            arms,
                            tmp,
                            &sty,
                            env,
                            out,
                            ind,
                            ret_ty,
                            stmt_mode,
                        );
                    } else {
                        self.emit_variant_match(&sym, arms, tmp, env, out, ind, ret_ty, stmt_mode);
                    }
                }
            }
            _ => {
                self.emit_enum_if_chain("", arms, tmp, &sty, env, out, ind, ret_ty, stmt_mode);
            }
        }
    }

    fn emit_arm_body(
        &mut self,
        body: &Expr,
        env: &mut EmitEnv,
        out: &mut String,
        ind: usize,
        ret_ty: &Ty,
        stmt_mode: bool,
    ) {
        let pad = "    ".repeat(ind);
        if *ret_ty == Ty::Unit || stmt_mode {
            match &body.kind {
                ExprKind::Block(b) => self.emit_block(b, env, out, ind),
                ExprKind::If { .. } => self.emit_stmt(
                    &Stmt::Expr {
                        expr: body.clone(),
                        span: body.span.clone(),
                    },
                    env,
                    out,
                    ind,
                ),
                _ => {
                    let v = self.emit_expr(body, env);
                    out.push_str(&format!("{}{};\n", pad, v));
                }
            }
        } else if let ExprKind::Block(b) = &body.kind {
            self.emit_block_value(b, env, ret_ty, out, ind);
        } else if let ExprKind::If {
            cond,
            then_block,
            else_expr,
        } = &body.kind
        {
            self.emit_if_value(cond, then_block, else_expr.as_deref(), env, ret_ty, out, ind);
        } else {
            let v = self.emit_expr(body, env);
            if env.is_async {
                out.push_str(&format!("{}co_return {};\n", pad, v));
            } else {
                out.push_str(&format!("{}return {};\n", pad, v));
            }
        }
    }

    fn emit_enum_if_chain(
        &mut self,
        cpp_enum: &str,
        arms: &[MatchArm],
        tmp: &str,
        sty: &Ty,
        env: &mut EmitEnv,
        out: &mut String,
        ind: usize,
        ret_ty: &Ty,
        stmt_mode: bool,
    ) {
        let pad = "    ".repeat(ind);
        let mut has_true = false;
        for (i, arm) in arms.iter().enumerate() {
            let cond = self.pattern_condition(&arm.pattern, sty, tmp, cpp_enum);
            if cond == "true" {
                has_true = true;
            }
            let bindings = self.pattern_bindings(&arm.pattern, sty, tmp);
            if i == 0 {
                if cond == "true" {
                    out.push_str(&format!("{}{{\n", pad));
                } else {
                    out.push_str(&format!("{}if ({}) {{\n", pad, cond));
                }
            } else if cond == "true" {
                out.push_str(&format!("{}}} else {{\n", pad));
            } else {
                out.push_str(&format!("{}}} else if ({}) {{\n", pad, cond));
            }
            env.push();
            for (n, v) in bindings {
                out.push_str(&format!(
                    "{}[[maybe_unused]] const auto& {} = {};\n",
                    "    ".repeat(ind + 1),
                    n,
                    v
                ));
                env.declare(&n);
            }
            self.emit_arm_body(&arm.body, env, out, ind + 1, ret_ty, stmt_mode);
            env.pop();
        }
        if !arms.is_empty() {
            out.push_str(&format!("{}}}\n", pad));
            if !has_true && *ret_ty != Ty::Unit && !stmt_mode {
                out.push_str(&format!("{}return {{}};\n", pad));
            }
        } else if *ret_ty != Ty::Unit && !stmt_mode {
            out.push_str(&format!("{}return {{}};\n", pad));
        }
    }

    fn pattern_is_catchall(&self, p: &Pattern) -> bool {
        match &p.kind {
            PatternKind::Wildcard => true,
            PatternKind::Name(path) => path.len() == 1 && self.sym.constant(path).is_none(),
            _ => false,
        }
    }

    fn pattern_condition(&self, p: &Pattern, sty: &Ty, val: &str, cpp_enum: &str) -> String {
        match &p.kind {
            PatternKind::Wildcard => "true".to_string(),
            PatternKind::Literal(l) => match l {
                LiteralPat::Int(v) => format!("{} == {}", val, v),
                LiteralPat::Float(v) => format!("{} == {}", val, format_float(*v)),
                LiteralPat::Bool(b) => format!("{} == {}", val, if *b { "true" } else { "false" }),
                LiteralPat::String(s) => format!("{} == {}", val, cpp_string(s)),
                LiteralPat::Null => format!("cute::is_null({})", val),
            },
            PatternKind::Name(path) => {
                if path.len() >= 2 {
                    if let Some((_, c)) = self.sym.constant(path) {
                        return format!("{} == {}", val, c);
                    }
                }
                if let Some((_, c)) = self
                    .sym
                    .constant(&[cpp_enum.to_string(), path.last().cloned().unwrap_or_default()])
                {
                    return format!("{} == {}", val, c);
                }
                if matches!(sty, Ty::Enum(_)) && path.len() == 1 {
                    return format!("{} == {}::{}", val, cpp_enum, path[0]);
                }
                "true".to_string()
            }
            PatternKind::Variant { path, args } => {
                // Nested variant inside Result error
                if path.len() >= 2 {
                    let enum_name = path[..path.len() - 1].join(".");
                    let case = path.last().unwrap();
                    if let Some(en) = self.sym.enums.get(&enum_name).cloned() {
                        if !en.is_plain {
                            let mut conds =
                                vec![format!("std::holds_alternative<{}::{}>({}.v)", en.cpp_name, case, val)];
                            for (i, a) in args.iter().enumerate() {
                                if let Some((_fn, fty)) = en
                                    .cases
                                    .iter()
                                    .find(|c| &c.name == case)
                                    .and_then(|c| c.fields.get(i))
                                    .cloned()
                                {
                                    let field_expr = format!(
                                        "std::get<{}::{}>({}.v).{}",
                                        en.cpp_name,
                                        case,
                                        val,
                                        en.cases.iter().find(|c| &c.name == case).unwrap().fields[i].0
                                    );
                                    if let Some(c) = self.pattern_condition_typed(&a.pattern, &fty, &field_expr) {
                                        conds.push(c);
                                    }
                                }
                            }
                            return conds.join(" && ");
                        }
                    }
                    if let Some((_, c)) = self.sym.constant(path) {
                        return format!("{} == {}", val, c);
                    }
                }
                "true".to_string()
            }
        }
    }

    fn pattern_condition_typed(&self, p: &Pattern, ty: &Ty, val: &str) -> Option<String> {
        match &p.kind {
            PatternKind::Wildcard => None,
            PatternKind::Name(path) if path.len() == 1 => {
                let _ = ty;
                None
            }
            _ => Some(self.pattern_condition(p, ty, val, "")),
        }
    }

    fn pattern_bindings(&self, p: &Pattern, sty: &Ty, val: &str) -> Vec<(String, String)> {
        let mut out = Vec::new();
        self.collect_pattern_bindings(p, sty, val, "", &mut out);
        out
    }

    fn collect_pattern_bindings(
        &self,
        p: &Pattern,
        sty: &Ty,
        val: &str,
        cpp_enum: &str,
        out: &mut Vec<(String, String)>,
    ) {
        match &p.kind {
            PatternKind::Name(path) if path.len() == 1 => {
                if matches!(sty, Ty::Enum(_)) && self.sym.constant(&[cpp_enum.to_string(), path[0].clone()]).is_some() {
                    return;
                }
                out.push((path[0].clone(), val.to_string()));
            }
            PatternKind::Variant { path, args } => {
                if path.len() >= 2 {
                    let enum_name = path[..path.len() - 1].join(".");
                    let case = path.last().unwrap();
                    if let Some(en) = self.sym.enums.get(&enum_name).cloned() {
                        if !en.is_plain {
                            let fields = en
                                .cases
                                .iter()
                                .find(|c| &c.name == case)
                                .map(|c| c.fields.clone())
                                .unwrap_or_default();
                            for (i, a) in args.iter().enumerate() {
                                let fname = a.field.clone().or_else(|| fields.get(i).map(|f| f.0.clone()));
                                if let Some(fn_) = fname {
                                    let fty = fields
                                        .iter()
                                        .find(|f| f.0 == fn_)
                                        .map(|f| f.1.clone())
                                        .unwrap_or(Ty::Unknown);
                                    let field_expr = format!("std::get<{}::{}>({}.v).{}", en.cpp_name, case, val, fn_);
                                    self.collect_pattern_bindings(&a.pattern, &fty, &field_expr, "", out);
                                }
                            }
                        }
                    } else if let Some((_, c)) = self.sym.constant(path) {
                        let _ = c;
                    }
                }
            }
            _ => {}
        }
    }

    fn emit_result_match(
        &mut self,
        arms: &[MatchArm],
        tmp: &str,
        ok_ty: &Ty,
        err_ty: &Ty,
        env: &mut EmitEnv,
        out: &mut String,
        ind: usize,
        ret_ty: &Ty,
        stmt_mode: bool,
    ) {
        let pad = "    ".repeat(ind);
        let pad1 = "        ".repeat(ind);
        let ok_arms: Vec<&MatchArm> = arms
            .iter()
            .filter(|a| matches!(&a.pattern.kind, PatternKind::Variant { path, .. } if path.last().map(|s| s.as_str()) == Some("Ok")))
            .collect();
        let err_arms: Vec<&MatchArm> = arms
            .iter()
            .filter(|a| matches!(&a.pattern.kind, PatternKind::Variant { path, .. } if path.last().map(|s| s.as_str()) == Some("Err")))
            .collect();
        let wild: Vec<&MatchArm> = arms
            .iter()
            .filter(|a| matches!(&a.pattern.kind, PatternKind::Wildcard))
            .collect();
        if !ok_arms.is_empty() || !err_arms.is_empty() {
            out.push_str(&format!("{}if ({}.isOk()) {{\n", pad, tmp));
            out.push_str(&format!("{}const auto& _ok = {}.value();\n", pad1, tmp));
            if ok_arms.is_empty() {
                if let Some(w) = wild.first() {
                    env.push();
                    self.emit_arm_body(&w.body, env, out, ind + 1, ret_ty, stmt_mode);
                    env.pop();
                }
            } else {
                self.emit_result_ok_arms(&ok_arms, ok_ty, "_ok", env, out, ind + 1, ret_ty, stmt_mode);
            }
            out.push_str(&format!("{}}} else {{\n", pad));
            out.push_str(&format!("{}const auto& _err = {}.error();\n", pad1, tmp));
            if err_arms.is_empty() {
                if let Some(w) = wild.first() {
                    env.push();
                    self.emit_arm_body(&w.body, env, out, ind + 1, ret_ty, stmt_mode);
                    env.pop();
                }
            } else {
                self.emit_result_err_arms(&err_arms, err_ty, "_err", env, out, ind + 1, ret_ty, stmt_mode);
            }
            out.push_str(&format!("{}}}\n", pad));
        } else if let Some(w) = wild.first() {
            env.push();
            self.emit_arm_body(&w.body, env, out, ind, ret_ty, stmt_mode);
            env.pop();
        }
    }

    fn emit_result_ok_arms(
        &mut self,
        arms: &[&MatchArm],
        ok_ty: &Ty,
        val: &str,
        env: &mut EmitEnv,
        out: &mut String,
        ind: usize,
        ret_ty: &Ty,
        stmt_mode: bool,
    ) {
        let pad = "    ".repeat(ind);
        for (i, arm) in arms.iter().enumerate() {
            let last = i + 1 == arms.len();
            let sub = match &arm.pattern.kind {
                PatternKind::Variant { args, .. } => args.first().map(|a| &a.pattern),
                _ => None,
            };
            let (cond, binds) = match sub {
                Some(p) => {
                    let c = self.pattern_condition(p, ok_ty, val, "");
                    let b = self.pattern_bindings(p, ok_ty, val);
                    (c, b)
                }
                None => ("true".to_string(), vec![]),
            };
            if cond == "true" || last {
                if i == 0 {
                    if cond == "true" {
                        // open no condition block? still use block for bindings
                        out.push_str(&format!("{}{{\n", pad));
                    } else {
                        out.push_str(&format!("{}if ({}) {{\n", pad, cond));
                    }
                } else {
                    out.push_str(&format!("{}}} else {{\n", pad));
                }
            } else if i == 0 {
                out.push_str(&format!("{}if ({}) {{\n", pad, cond));
            } else {
                out.push_str(&format!("{}}} else if ({}) {{\n", pad, cond));
            }
            env.push();
            for (n, v) in binds {
                out.push_str(&format!(
                    "{}[[maybe_unused]] const auto& {} = {};\n",
                    "    ".repeat(ind + 1),
                    n,
                    v
                ));
                env.declare(&n);
            }
            self.emit_arm_body(&arm.body, env, out, ind + 1, ret_ty, stmt_mode);
            env.pop();
        }
        if !arms.is_empty() {
            out.push_str(&format!("{}}}\n", pad));
        }
    }

    fn emit_result_err_arms(
        &mut self,
        arms: &[&MatchArm],
        err_ty: &Ty,
        val: &str,
        env: &mut EmitEnv,
        out: &mut String,
        ind: usize,
        ret_ty: &Ty,
        stmt_mode: bool,
    ) {
        let pad = "    ".repeat(ind);
        for (i, arm) in arms.iter().enumerate() {
            let last = i + 1 == arms.len();
            let sub = match &arm.pattern.kind {
                PatternKind::Variant { args, .. } => args.first().map(|a| &a.pattern),
                _ => None,
            };
            let (cond, binds) = match sub {
                Some(p) => {
                    let c = self.pattern_condition(p, err_ty, val, "");
                    let b = self.pattern_bindings(p, err_ty, val);
                    (c, b)
                }
                None => ("true".to_string(), vec![]),
            };
            if i == 0 {
                if cond == "true" || last {
                    out.push_str(&format!("{}{{\n", pad));
                } else {
                    out.push_str(&format!("{}if ({}) {{\n", pad, cond));
                }
            } else if cond == "true" || last {
                out.push_str(&format!("{}}} else {{\n", pad));
            } else {
                out.push_str(&format!("{}}} else if ({}) {{\n", pad, cond));
            }
            env.push();
            for (n, v) in binds {
                out.push_str(&format!(
                    "{}[[maybe_unused]] const auto& {} = {};\n",
                    "    ".repeat(ind + 1),
                    n,
                    v
                ));
                env.declare(&n);
            }
            self.emit_arm_body(&arm.body, env, out, ind + 1, ret_ty, stmt_mode);
            env.pop();
        }
        if !arms.is_empty() {
            out.push_str(&format!("{}}}\n", pad));
        }
    }

    fn emit_variant_match(
        &mut self,
        sym: &crate::checker::EnumSym,
        arms: &[MatchArm],
        tmp: &str,
        env: &mut EmitEnv,
        out: &mut String,
        ind: usize,
        ret_ty: &Ty,
        stmt_mode: bool,
    ) {
        let pad = "    ".repeat(ind);
        let pad1 = "        ".repeat(ind);
        let norm_ret: Option<String> = if *ret_ty == Ty::Unit || stmt_mode {
            None
        } else {
            Some(cpp_type(ret_ty))
        };
        let _ = pad1;
        let lam = if let Some(rt) = &norm_ret {
            format!("return std::visit([&](const auto& _val) -> {} {{\n", rt)
        } else {
            "std::visit([&](const auto& _val) {\n".to_string()
        };
        out.push_str(&format!("{}{}", pad, lam));
        out.push_str(&format!("{}    using _T = std::decay_t<decltype(_val)>;\n", pad));
        let mut first = true;
        for arm in arms {
            let case_name = match &arm.pattern.kind {
                PatternKind::Name(path) => path.last().cloned().unwrap_or_default(),
                PatternKind::Variant { path, .. } => path.last().cloned().unwrap_or_default(),
                PatternKind::Wildcard => {
                    continue;
                }
                _ => continue,
            };
            let case = match sym.cases.iter().find(|c| c.name == case_name) {
                Some(c) => c,
                None => continue,
            };
            if first {
                out.push_str(&format!(
                    "{}    if constexpr (std::is_same_v<_T, {}::{}>) {{\n",
                    pad, sym.cpp_name, case_name
                ));
                first = false;
            } else {
                out.push_str(&format!(
                    "{}    }} else if constexpr (std::is_same_v<_T, {}::{}>) {{\n",
                    pad, sym.cpp_name, case_name
                ));
            }
            let mut env2 = env.clone();
            env2.push();
            // bind fields
            let not_used_args: Vec<PatternArg> = match &arm.pattern.kind {
                PatternKind::Variant { args, .. } => args.clone(),
                _ => vec![],
            };
            if !not_used_args.is_empty() {
                for (i, a) in not_used_args.iter().enumerate() {
                    let fname = a.field.clone().or_else(|| case.fields.get(i).map(|f| f.0.clone()));
                    if let Some(fn_) = fname {
                        let fty = case
                            .fields
                            .iter()
                            .find(|f| f.0 == fn_)
                            .map(|f| f.1.clone())
                            .unwrap_or(Ty::Unknown);
                        let field_expr = format!("_val.{}", fn_);
                        match &a.pattern.kind {
                            PatternKind::Name(path) if path.len() == 1 => {
                                out.push_str(&format!("{}        const auto& {} = {};\n", pad, path[0], field_expr));
                                env2.declare(&path[0]);
                            }
                            PatternKind::Wildcard => {}
                            _ => {
                                let _ = fty;
                            }
                        }
                    }
                }
            }
            self.emit_arm_body(&arm.body, &mut env2, out, ind + 2, ret_ty, stmt_mode);
            env2.pop();
        }
        // wildcard/final else
        if let Some(w) = arms.iter().find(|a| matches!(a.pattern.kind, PatternKind::Wildcard)) {
            if first {
                out.push_str(&format!("{}    {{\n", pad));
                first = false;
            } else {
                out.push_str(&format!("{}    }} else {{\n", pad));
            }
            let mut env2 = env.clone();
            self.emit_arm_body(&w.body, &mut env2, out, ind + 2, ret_ty, stmt_mode);
        } else if !first {
            out.push_str(&format!("{}    }} else {{\n", pad));
            if let Some(_rt) = &norm_ret {
                out.push_str(&format!("{}        return {{}};\n", pad));
            }
        }
        if !first {
            out.push_str(&format!("{}    }}\n", pad));
        }
        out.push_str(&format!("{}}}, {}.v);\n", pad, tmp));
    }

    // ---- main wrapper ----

    fn emit_main(&mut self, main_fn: &FnDecl, out: &mut String) {
        let ret_ty = main_fn.ret.as_ref().map(|t| self.sym.resolve_ty(t)).unwrap_or(Ty::Unit);
        let has_args = !main_fn.params.is_empty();
        let mut env = EmitEnv::new();
        env.is_async = main_fn.is_async;
        let user_ret = if main_fn.is_async {
            if ret_ty == Ty::Unit {
                "QCoro::Task<void>".to_string()
            } else {
                format!("QCoro::Task<{}>", cpp_type(&ret_ty))
            }
        } else if ret_ty == Ty::Unit {
            "void".to_string()
        } else {
            cpp_type(&ret_ty)
        };
        let arg_param = if has_args {
            let pty = self.sym.resolve_ty(&main_fn.params[0].ty);
            format!("{} {}", cpp_type(&pty), main_fn.params[0].name)
        } else {
            String::new()
        };
        out.push_str(&format!("static {} cute_user_main({}) {{\n", user_ret, arg_param));
        if has_args {
            let pty = self.sym.resolve_ty(&main_fn.params[0].ty);
            let pname = main_fn.params[0].name.clone();
            env.declare_ty(&pname, pty);
            out.push_str(&format!("    (void){};\n", pname));
        }
        if let Some(body) = &main_fn.body {
            self.emit_function_body(body, &ret_ty, &mut env, out, 1);
        }
        if ret_ty != Ty::Unit
            && !main_fn
                .body
                .as_ref()
                .map(|b| matches!(b.stmts.last(), Some(Stmt::Expr { .. })))
                .unwrap_or(false)
        {
            if main_fn.is_async {
                out.push_str("    co_return 0;\n");
            } else {
                out.push_str("    return 0;\n");
            }
        }
        out.push_str("}\n\n");
        out.push_str("int main(int argc, char** argv) {\n");
        out.push_str("    cute::init_args(argc, argv);\n");
        if main_fn.is_async {
            out.push_str("    QCoreApplication app(argc, argv);\n");
            let call_args = if has_args { "cute::args()" } else { "" };
            if ret_ty == Ty::Unit {
                out.push_str(&format!(
                    "    QCoro::run_task(cute_user_main({}));\n    return 0;\n",
                    call_args
                ));
            } else {
                out.push_str(&format!(
                    "    return static_cast<int>(QCoro::run_task(cute_user_main({})));\n",
                    call_args
                ));
            }
        } else {
            let call_args = if has_args { "cute::args()" } else { "" };
            if ret_ty == Ty::Unit {
                out.push_str(&format!("    cute_user_main({});\n    return 0;\n", call_args));
            } else {
                out.push_str(&format!(
                    "    return static_cast<int>(cute_user_main({}));\n",
                    call_args
                ));
            }
        }
        out.push_str("}\n");
    }
}

fn format_float(v: f64) -> String {
    let s = format!("{:?}", v);
    if s.contains('.') || s.contains('e') || s.contains('E') {
        s
    } else {
        format!("{}.0", s)
    }
}

fn needs_object_ptr(ty: &Ty) -> bool {
    matches!(ty, Ty::Owned(_))
}

fn expr_path(e: &Expr) -> Option<Vec<String>> {
    match &e.kind {
        ExprKind::Ident(n) => Some(vec![n.clone()]),
        ExprKind::Member {
            obj,
            name,
            optional: false,
        } => {
            let mut p = expr_path(obj)?;
            p.push(name.clone());
            Some(p)
        }
        _ => None,
    }
}

fn is_type_name(sym: &Symbols, name: &str) -> bool {
    sym.names.structs.contains(name)
        || sym.names.enums.contains(name)
        || sym.names.objects.contains(name)
        || sym.bindings.classes.contains_key(name)
        || sym.bindings.values.contains_key(name)
}

fn inner_pad_outer(pad: &str) -> String {
    pad.to_string()
}
