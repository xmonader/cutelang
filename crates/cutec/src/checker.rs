use std::collections::{HashMap, HashSet};

use crate::ast::*;
use crate::bindings::{Bindings, MethodInfo};
use crate::diag::Diagnostic;
use crate::types::Ty;

#[derive(Clone, Debug, Default)]
pub struct TypeNames {
    pub structs: HashSet<String>,
    pub enums: HashSet<String>,
    pub objects: HashSet<String>,
}

#[derive(Clone, Debug)]
pub struct FnSig {
    pub params: Vec<(String, Ty)>,
    pub ret: Ty,
    pub is_async: bool,
}

#[derive(Clone, Debug)]
pub struct StructInfo {
    pub name: String,
    pub fields: Vec<(String, Ty)>,
    pub methods: HashMap<String, FnSig>,
}

#[derive(Clone, Debug)]
pub struct OwnProp {
    pub ty: Ty,
    pub notify: String,
}

#[derive(Clone, Debug)]
pub struct OwnField {
    pub ty: Ty,
    pub kind: RefKind,
}

#[derive(Clone, Debug)]
pub struct ObjInfo {
    pub name: String,
    pub base: Option<String>,
    pub props: HashMap<String, OwnProp>,
    pub fields: HashMap<String, OwnField>,
    pub methods: HashMap<String, FnSig>,
    pub signals: HashMap<String, Vec<(String, Ty)>>,
    pub inits: Vec<Vec<(String, Ty)>>,
}

#[derive(Clone, Debug)]
pub struct EnumCaseSym {
    pub name: String,
    pub fields: Vec<(String, Ty)>,
}

#[derive(Clone, Debug)]
pub struct EnumSym {
    pub name: String,
    pub cpp_name: String,
    pub cases: Vec<EnumCaseSym>,
    pub is_plain: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Symbols {
    pub names: TypeNames,
    pub structs: HashMap<String, StructInfo>,
    pub enums: HashMap<String, EnumSym>,
    pub objects: HashMap<String, ObjInfo>,
    pub functions: HashMap<String, FnSig>,
    pub bindings: Bindings,
}

#[derive(Clone, Debug)]
pub struct PropRes {
    pub ty: Ty,
    pub getter: String,
    pub setter: String,
    pub notify: Option<String>,
}

#[derive(Clone, Debug)]
pub enum MethodRes {
    User(FnSig),
    Binding(MethodInfo),
}

impl MethodRes {
    pub fn ret(&self) -> Ty {
        match self {
            MethodRes::User(f) => f.ret.clone(),
            MethodRes::Binding(m) => m.ret.clone(),
        }
    }
    pub fn params(&self) -> Vec<(String, Ty)> {
        match self {
            MethodRes::User(f) => f.params.clone(),
            MethodRes::Binding(m) => m.params.iter().map(|p| (p.name.clone(), p.ty.clone())).collect(),
        }
    }
}

impl Symbols {
    pub fn resolve_ty(&self, tr: &TypeRef) -> Ty {
        resolve_ty_ref(tr, &self.names, &self.bindings)
    }

    pub fn object_info(&self, name: &str) -> Option<&ObjInfo> {
        self.objects.get(name)
    }

    pub fn find_prop(&self, object: &str, name: &str) -> Option<PropRes> {
        let mut current = object.to_string();
        let mut guard = 0;
        while let Some(info) = self.objects.get(&current) {
            if let Some(p) = info.props.get(name) {
                return Some(PropRes {
                    ty: p.ty.clone(),
                    getter: name.to_string(),
                    setter: format!("set{}", capitalize(name)),
                    notify: Some(p.notify.clone()),
                });
            }
            current = match info.base.clone() {
                Some(b) => b,
                None => return None,
            };
            guard += 1;
            if guard > 64 {
                return None;
            }
        }
        self.bindings.find_prop(&current, name).map(|p| PropRes {
            ty: p.ty,
            getter: p.getter,
            setter: p.setter,
            notify: p.notify,
        })
    }

    pub fn find_field(&self, object: &str, name: &str) -> Option<OwnField> {
        let mut current = Some(object.to_string());
        let mut guard = 0;
        while let Some(cur) = current {
            if let Some(info) = self.objects.get(&cur) {
                if let Some(f) = info.fields.get(name) {
                    return Some(f.clone());
                }
                current = info.base.clone();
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

    pub fn find_method(&self, object: &str, name: &str) -> Option<MethodRes> {
        let mut current = object.to_string();
        let mut guard = 0;
        while let Some(info) = self.objects.get(&current) {
            if let Some(f) = info.methods.get(name) {
                return Some(MethodRes::User(f.clone()));
            }
            current = match info.base.clone() {
                Some(b) => b,
                None => return None,
            };
            guard += 1;
            if guard > 64 {
                return None;
            }
        }
        self.bindings.find_method(&current, name).map(MethodRes::Binding)
    }

    pub fn find_signal(&self, object: &str, name: &str) -> Option<Vec<(String, Ty)>> {
        let mut current = object.to_string();
        let mut guard = 0;
        while let Some(info) = self.objects.get(&current) {
            if let Some(params) = info.signals.get(name) {
                return Some(params.clone());
            }
            current = match info.base.clone() {
                Some(b) => b,
                None => return None,
            };
            guard += 1;
            if guard > 64 {
                return None;
            }
        }
        self.bindings
            .find_signal(&current, name)
            .map(|s| s.params.into_iter().map(|p| (p.name, p.ty)).collect())
    }

    pub fn is_qobject(&self, name: &str) -> bool {
        let mut current = Some(name.to_string());
        let mut guard = 0;
        while let Some(cur) = current {
            if cur == "QObject" {
                return true;
            }
            if let Some(info) = self.objects.get(&cur) {
                current = info.base.clone();
            } else {
                return self.bindings.is_qobject(&cur);
            }
            guard += 1;
            if guard > 64 {
                return false;
            }
        }
        false
    }

    pub fn object_class_of(&self, name: &str) -> Option<String> {
        if self.objects.contains_key(name) || self.bindings.classes.contains_key(name) {
            Some(name.to_string())
        } else {
            None
        }
    }

    pub fn enum_sym(&self, name: &str) -> Option<EnumSym> {
        self.enums.get(name).cloned()
    }

    pub fn enum_case(&self, enum_name: &str, case: &str) -> Option<EnumCaseSym> {
        self.enums
            .get(enum_name)
            .and_then(|e| e.cases.iter().find(|c| c.name == case).cloned())
    }

    pub fn constant(&self, path: &[String]) -> Option<(Ty, String)> {
        if path.len() < 2 {
            return None;
        }
        let qualifier = path[..path.len() - 1].join(".");
        let case = path.last().unwrap();
        // user enum
        for e in self.enums.values() {
            if e.name == qualifier || (path.len() == 2 && e.name == path[0]) {
                if e.cases.iter().any(|c| &c.name == case) {
                    let constant = if e.is_plain {
                        format!("{}::{}", e.cpp_name, case)
                    } else {
                        format!("{}::{}", e.cpp_name, case)
                    };
                    return Some((Ty::Enum(e.name.clone()), constant));
                }
            }
        }
        // binding enum
        if let Some((info, case)) = self.bindings.enum_for_constant(path) {
            let prefix = match info.cpp_name.rsplit_once("::") {
                Some((p, _)) => p.to_string(),
                None => info.cpp_name.clone(),
            };
            return Some((Ty::QtEnum(info.cpp_name.clone()), format!("{}::{}", prefix, case)));
        }
        None
    }
}

fn capitalize(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

pub fn resolve_ty_ref(tr: &TypeRef, names: &TypeNames, bindings: &Bindings) -> Ty {
    let ty = resolve_base(&tr.base, names, bindings);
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

fn resolve_base(base: &TypeBase, names: &TypeNames, bindings: &Bindings) -> Ty {
    match base {
        TypeBase::Named { name, .. } => match name.as_str() {
            "Int" => Ty::Int,
            "Int32" => Ty::Int32,
            "Float" => Ty::Float,
            "Bool" => Ty::Bool,
            "String" => Ty::String,
            "Unit" | "Void" => Ty::Unit,
            _ => {
                if names.structs.contains(name) {
                    Ty::Struct(name.clone())
                } else if names.enums.contains(name) {
                    Ty::Enum(name.clone())
                } else if names.objects.contains(name) {
                    Ty::Object {
                        name: name.clone(),
                        nullable: false,
                    }
                } else if bindings.classes.contains_key(name) {
                    Ty::Object {
                        name: name.clone(),
                        nullable: false,
                    }
                } else if bindings.enums.contains_key(name) {
                    Ty::QtEnum(name.replace('.', "::"))
                } else if bindings.values.contains_key(name) {
                    Ty::Value(name.clone())
                } else if name.contains('.') {
                    Ty::QtEnum(name.replace('.', "::"))
                } else {
                    Ty::Unknown
                }
            }
        },
        TypeBase::List(inner) => Ty::List(Box::new(resolve_ty_ref(inner, names, bindings))),
        TypeBase::Map(k, v) => Ty::Map(
            Box::new(resolve_ty_ref(k, names, bindings)),
            Box::new(resolve_ty_ref(v, names, bindings)),
        ),
        TypeBase::Set(inner) => Ty::Set(Box::new(resolve_ty_ref(inner, names, bindings))),
        TypeBase::Optional(inner) => make_optional(resolve_ty_ref(inner, names, bindings)),
        TypeBase::Result(t, e) => Ty::Result(
            Box::new(resolve_ty_ref(t, names, bindings)),
            Box::new(resolve_ty_ref(e, names, bindings)),
        ),
    }
}

fn sig_from(f: &FnDecl, names: &TypeNames, bindings: &Bindings) -> FnSig {
    FnSig {
        params: f
            .params
            .iter()
            .map(|p| (p.name.clone(), resolve_ty_ref(&p.ty, names, bindings)))
            .collect(),
        ret: f
            .ret
            .as_ref()
            .map(|t| resolve_ty_ref(t, names, bindings))
            .unwrap_or(Ty::Unit),
        is_async: f.is_async,
    }
}

pub fn build_symbols(program: &Program, bindings: Bindings) -> Symbols {
    let mut names = TypeNames::default();
    for item in &program.items {
        match item {
            Item::Struct(s) => {
                names.structs.insert(s.name.clone());
            }
            Item::Enum(e) => {
                names.enums.insert(e.name.clone());
            }
            Item::Object(o) => {
                names.objects.insert(o.name.clone());
            }
            Item::Fn(_) => {}
        }
    }
    let mut sym = Symbols {
        names: names.clone(),
        bindings,
        ..Symbols::default()
    };
    for item in &program.items {
        match item {
            Item::Fn(f) => {
                sym.functions.insert(f.name.clone(), sig_from(f, &names, &sym.bindings));
            }
            Item::Struct(s) => {
                let fields = s
                    .fields
                    .iter()
                    .map(|f| (f.name.clone(), resolve_ty_ref(&f.ty, &names, &sym.bindings)))
                    .collect();
                let methods = s
                    .methods
                    .iter()
                    .map(|m| (m.name.clone(), sig_from(m, &names, &sym.bindings)))
                    .collect();
                sym.structs.insert(
                    s.name.clone(),
                    StructInfo {
                        name: s.name.clone(),
                        fields,
                        methods,
                    },
                );
            }
            Item::Enum(e) => {
                let cases = e
                    .cases
                    .iter()
                    .map(|c| EnumCaseSym {
                        name: c.name.clone(),
                        fields: c
                            .fields
                            .iter()
                            .map(|(n, t)| (n.clone(), resolve_ty_ref(t, &names, &sym.bindings)))
                            .collect(),
                    })
                    .collect();
                let is_plain = e.cases.iter().all(|c| c.fields.is_empty());
                sym.enums.insert(
                    e.name.clone(),
                    EnumSym {
                        name: e.name.clone(),
                        cpp_name: e.name.clone(),
                        cases,
                        is_plain,
                    },
                );
            }
            Item::Object(o) => {
                let mut props = HashMap::new();
                let mut fields = HashMap::new();
                let mut methods = HashMap::new();
                let mut signals = HashMap::new();
                let mut inits = Vec::new();
                for member in &o.members {
                    match member {
                        ObjectMember::Prop { name, ty, .. } => {
                            props.insert(
                                name.clone(),
                                OwnProp {
                                    ty: resolve_ty_ref(ty, &names, &sym.bindings),
                                    notify: format!("{}Changed", name),
                                },
                            );
                        }
                        ObjectMember::Field { name, ty, kind, .. } => {
                            fields.insert(
                                name.clone(),
                                OwnField {
                                    ty: resolve_ty_ref(ty, &names, &sym.bindings),
                                    kind: kind.clone(),
                                },
                            );
                        }
                        ObjectMember::Method(f) => {
                            methods.insert(f.name.clone(), sig_from(f, &names, &sym.bindings));
                        }
                        ObjectMember::Signal { name, params, .. } => {
                            signals.insert(
                                name.clone(),
                                params
                                    .iter()
                                    .map(|p| (p.name.clone(), resolve_ty_ref(&p.ty, &names, &sym.bindings)))
                                    .collect::<Vec<_>>(),
                            );
                        }
                        ObjectMember::Init { params, .. } => {
                            inits.push(
                                params
                                    .iter()
                                    .map(|p| (p.name.clone(), resolve_ty_ref(&p.ty, &names, &sym.bindings)))
                                    .collect(),
                            );
                        }
                        ObjectMember::Tree { children, .. } => {
                            collect_tree_fields(children, &names, &sym.bindings, &mut fields);
                        }
                        _ => {}
                    }
                }
                for prop in props.keys() {
                    signals.entry(format!("{}Changed", prop)).or_insert_with(Vec::new);
                }
                sym.objects.insert(
                    o.name.clone(),
                    ObjInfo {
                        name: o.name.clone(),
                        base: o.base.clone(),
                        props,
                        fields,
                        methods,
                        signals,
                        inits,
                    },
                );
            }
        }
    }
    sym
}

fn collect_tree_fields(
    children: &[TreeChild],
    names: &TypeNames,
    bindings: &Bindings,
    fields: &mut HashMap<String, OwnField>,
) {
    for child in children {
        let ty = resolve_ty_ref(&TypeRef::named(&child.ty, child.span.clone()), names, bindings);
        if let Some(name) = &child.name {
            fields.insert(
                name.clone(),
                OwnField {
                    ty: Ty::Child(Box::new(ty)),
                    kind: RefKind::Child,
                },
            );
        }
        for entry in &child.entries {
            if let TreeEntry::Child(nested) = entry {
                collect_tree_fields(std::slice::from_ref(nested), names, bindings, fields);
            }
        }
    }
}

#[derive(Clone, Debug)]
struct VarInfo {
    ty: Ty,
    #[allow(dead_code)]
    mutable: bool,
}

#[derive(Clone, Debug)]
struct Env {
    scopes: Vec<HashMap<String, VarInfo>>,
    self_obj: Option<String>,
    self_struct: Option<String>,
    in_handler: bool,
    in_tree: bool,
    return_ty: Ty,
    is_async: bool,
    bound: HashMap<String, usize>,
}

impl Env {
    fn new() -> Env {
        Env {
            scopes: vec![HashMap::new()],
            self_obj: None,
            self_struct: None,
            in_handler: false,
            in_tree: false,
            return_ty: Ty::Unit,
            is_async: false,
            bound: HashMap::new(),
        }
    }
    fn push(&mut self) {
        self.scopes.push(HashMap::new());
    }
    fn pop(&mut self) {
        self.scopes.pop();
    }
    fn insert(&mut self, name: String, ty: Ty, mutable: bool) {
        if let Some(scope) = self.scopes.last_mut() {
            scope.insert(name, VarInfo { ty, mutable });
        }
    }
    fn lookup(&self, name: &str) -> Option<Ty> {
        for scope in self.scopes.iter().rev() {
            if let Some(v) = scope.get(name) {
                return Some(v.ty.clone());
            }
        }
        None
    }
    fn outer_names(&self) -> Vec<String> {
        let mut out = Vec::new();
        for scope in &self.scopes {
            for name in scope.keys() {
                out.push(name.clone());
            }
        }
        out
    }
}

pub fn check_program(program: &mut Program, bindings: Bindings) -> (Symbols, Vec<Diagnostic>) {
    let symbols = build_symbols(program, bindings);
    let mut checker = Checker {
        sym: symbols,
        diags: Vec::new(),
    };
    for item in &mut program.items {
        match item {
            Item::Fn(f) => checker.check_free_fn(f),
            Item::Struct(s) => checker.check_struct(s),
            Item::Object(o) => checker.check_object(o),
            Item::Enum(_) => {}
        }
    }
    (checker.sym, checker.diags)
}

struct Checker {
    sym: Symbols,
    diags: Vec<Diagnostic>,
}

impl Checker {
    fn err(&mut self, msg: impl Into<String>, span: Span) {
        self.diags.push(Diagnostic::new(msg, span));
    }

    fn check_free_fn(&mut self, f: &mut FnDecl) {
        let mut env = Env::new();
        env.return_ty = self
            .sym
            .functions
            .get(&f.name)
            .map(|s| s.ret.clone())
            .unwrap_or(Ty::Unit);
        env.is_async = f.is_async;
        self.check_fn_body(f, &mut env);
    }

    fn check_struct(&mut self, s: &mut StructDecl) {
        for method in &mut s.methods {
            let mut env = Env::new();
            env.self_struct = Some(s.name.clone());
            env.return_ty = self
                .sym
                .structs
                .get(&s.name)
                .and_then(|i| i.methods.get(&method.name))
                .map(|sig| sig.ret.clone())
                .unwrap_or(Ty::Unit);
            self.check_fn_body(method, &mut env);
        }
    }

    fn check_object(&mut self, o: &mut ObjectDecl) {
        if !o.type_params.is_empty() {
            self.err("object types cannot be generic", o.span.clone());
        }
        // Object-typed plain fields need an ownership kind.
        for member in &o.members {
            if let ObjectMember::Field {
                name, ty, kind, span, ..
            } = member
            {
                if *kind == RefKind::Plain {
                    let resolved = self.sym.resolve_ty(ty);
                    if matches!(resolved, Ty::Object { .. }) {
                        let _ = name;
                        self.err("object-typed field needs `owned`, `child` or `weak`", span.clone());
                    }
                }
            }
        }

        let mut bound = HashMap::new();
        for member in &o.members {
            if let ObjectMember::Tree { children, .. } = member {
                self.collect_bound_paths(children, &o.name, &mut bound);
            }
        }

        for member in &mut o.members {
            match member {
                ObjectMember::Method(f) => {
                    let mut env = Env::new();
                    env.self_obj = Some(o.name.clone());
                    env.bound = bound.clone();
                    env.return_ty = self
                        .sym
                        .objects
                        .get(&o.name)
                        .and_then(|i| i.methods.get(&f.name))
                        .map(|s| s.ret.clone())
                        .unwrap_or(Ty::Unit);
                    env.is_async = f.is_async;
                    self.check_fn_body(f, &mut env);
                }
                ObjectMember::Init { params, body, .. } => {
                    let mut env = Env::new();
                    env.self_obj = Some(o.name.clone());
                    env.bound = bound.clone();
                    for p in params {
                        let ty = self.sym.resolve_ty(&p.ty);
                        env.insert(p.name.clone(), ty, true);
                    }
                    self.check_block(body, &mut env);
                }
                ObjectMember::Deinit { body, .. } => {
                    let mut env = Env::new();
                    env.self_obj = Some(o.name.clone());
                    env.bound = bound.clone();
                    self.check_block(body, &mut env);
                }
                ObjectMember::On {
                    target,
                    args,
                    context,
                    body,
                    span,
                } => {
                    let mut env = Env::new();
                    env.self_obj = Some(o.name.clone());
                    env.bound = bound.clone();
                    self.check_handler(target, args, context, body, span.clone(), &mut env);
                }
                ObjectMember::Tree { children, .. } => {
                    let mut env = Env::new();
                    env.self_obj = Some(o.name.clone());
                    env.in_tree = true;
                    env.bound = bound.clone();
                    self.check_tree(children, &o.name, &mut env);
                }
                _ => {}
            }
        }
    }

    fn collect_bound_paths(&mut self, children: &[TreeChild], object: &str, bound: &mut HashMap<String, usize>) {
        for child in children {
            for entry in &child.entries {
                match entry {
                    TreeEntry::Binding { prop, expr, span } => {
                        if let Some(name) = &child.name {
                            if self.binding_has_deps(expr, object, Some((name, &child.ty))).0 {
                                bound.insert(format!("{}.{}", name, prop), span.line);
                            }
                        }
                    }
                    TreeEntry::Child(nested) => self.collect_bound_paths(std::slice::from_ref(nested), object, bound),
                    TreeEntry::Handler { .. } => {}
                }
            }
        }
    }

    fn check_fn_body(&mut self, f: &mut FnDecl, env: &mut Env) {
        env.push();
        for p in &f.params {
            let ty = self.sym.resolve_ty(&p.ty);
            env.insert(p.name.clone(), ty, true);
        }
        if let Some(body) = &mut f.body {
            let ret = env.return_ty.clone();
            self.check_block(body, env);
            if let Some(Stmt::Expr { expr, .. }) = body.stmts.last() {
                if matches!(ret, Ty::Object { .. }) {
                    if let ExprKind::Ident(name) = &expr.kind {
                        if matches!(expr.ty, Ty::Owned(_)) {
                            self.err(
                                format!(
                                    "returns a borrowed reference to `{}`, which is deleted at the end of its scope",
                                    name
                                ),
                                expr.span.clone(),
                            );
                        }
                    }
                }
            }
        }
        env.pop();
    }

    fn check_block(&mut self, block: &mut Block, env: &mut Env) -> Ty {
        env.push();
        let n = block.stmts.len();
        let mut value_ty = Ty::Unit;
        for (i, stmt) in block.stmts.iter_mut().enumerate() {
            if i + 1 == n {
                if let Stmt::Expr { expr, .. } = stmt {
                    let expected = if env.return_ty != Ty::Unit {
                        Some(env.return_ty.clone())
                    } else {
                        None
                    };
                    let ty = self.check_expr(expr, env, expected.as_ref());
                    if matches!(ty, Ty::Result(_, _)) && env.return_ty == Ty::Unit {
                        self.err("unused `Result`", expr.span.clone());
                    }
                    if ty != Ty::Unit {
                        value_ty = ty;
                    }
                    continue;
                }
            }
            self.check_stmt(stmt, env);
        }
        env.pop();
        value_ty
    }

    fn check_stmt(&mut self, stmt: &mut Stmt, env: &mut Env) {
        match stmt {
            Stmt::Let {
                name,
                ty,
                init,
                mutable,
                ..
            } => {
                let expected = ty.as_ref().map(|t| self.sym.resolve_ty(t));
                let init_ty = self.check_expr(init, env, expected.as_ref());
                let final_ty = expected.unwrap_or(init_ty);
                env.insert(name.clone(), final_ty, *mutable);
            }
            Stmt::Expr { expr, .. } => {
                let ty = self.check_expr(expr, env, None);
                if matches!(ty, Ty::Result(_, _)) {
                    self.err("unused `Result`", expr.span.clone());
                }
            }
            Stmt::Return { value, span } => {
                let expected = env.return_ty.clone();
                if let Some(v) = value {
                    self.check_expr(v, env, Some(&expected));
                    if matches!(expected, Ty::Object { .. }) {
                        if let ExprKind::Ident(name) = &v.kind {
                            if matches!(v.ty, Ty::Owned(_)) {
                                self.err(
                                    format!(
                                        "returns a borrowed reference to `{}`, which is deleted at the end of its scope",
                                        name
                                    ),
                                    v.span.clone(),
                                );
                            }
                        }
                    }
                }
                let _ = span;
            }
            Stmt::Break(_) | Stmt::Continue(_) => {}
            Stmt::For { var, iter, body, .. } => {
                let iter_ty = self.check_expr(iter, env, None);
                let elem = match iter_ty {
                    Ty::List(inner) => *inner,
                    Ty::Set(inner) => *inner,
                    Ty::Map(k, _) => *k,
                    Ty::Range => Ty::Int,
                    Ty::Optional(inner) => *inner,
                    other => other,
                };
                env.push();
                env.insert(var.clone(), elem, true);
                self.check_block(body, env);
                env.pop();
            }
            Stmt::While { cond, body, .. } => {
                self.check_expr(cond, env, Some(&Ty::Bool));
                self.check_block(body, env);
            }
            Stmt::On {
                target,
                args,
                context,
                body,
                span,
            } => {
                self.check_handler(target, args, context, body, span.clone(), env);
            }
        }
    }

    fn check_handler(
        &mut self,
        target: &[String],
        args: &Option<Vec<String>>,
        context: &mut Option<Expr>,
        body: &mut Block,
        span: Span,
        env: &mut Env,
    ) {
        let mut handler_env = env.clone();
        handler_env.in_handler = true;
        let mut sender_name = String::new();
        let mut context_name = String::new();
        let mut params: Vec<(String, Ty)> = Vec::new();
        if let Some(obj_name) = env.self_obj.clone() {
            if target.len() == 1 {
                sender_name = "self".to_string();
                if let Some(ps) = self.sym.find_signal(&obj_name, &target[0]) {
                    params = ps;
                }
            } else {
                let sender = &target[0];
                sender_name = sender.clone();
                if let Some(field) = self.sym.find_field(&obj_name, sender) {
                    if let Some((class, _)) = object_of(&field.ty) {
                        if let Some(ps) = self.sym.find_signal(&class, target.last().unwrap()) {
                            params = ps;
                        }
                    }
                }
            }
        } else if target.len() >= 2 {
            let sender = &target[0];
            sender_name = sender.clone();
            if let Some(ty) = env.lookup(sender) {
                if let Some((class, _)) = object_of(&ty) {
                    if let Some(ps) = self.sym.find_signal(&class, target.last().unwrap()) {
                        params = ps;
                    }
                }
            }
        }
        if let Some(ctx) = context {
            self.check_expr(ctx, env, None);
            if let ExprKind::Ident(name) = &ctx.kind {
                context_name = name.clone();
            }
        } else {
            context_name = sender_name.clone();
        }

        handler_env.push();
        if let Some(names) = args {
            for (i, name) in names.iter().enumerate() {
                let ty = params.get(i).map(|(_, t)| t.clone()).unwrap_or(Ty::Unknown);
                handler_env.insert(name.clone(), ty, false);
            }
        }
        self.check_block(body, &mut handler_env);
        handler_env.pop();

        // Capture rule for borrowed objects in free-function handlers.
        if env.self_obj.is_none() {
            let outer = env.outer_names();
            let mut declared = HashSet::new();
            if let Some(names) = args {
                for n in names {
                    declared.insert(n.clone());
                }
            }
            let mut uses = Vec::new();
            collect_uses_block(body, &mut declared, &mut uses);
            let mut reported = HashSet::new();
            for (name, use_span) in uses {
                if declared.contains(&name) || !outer.iter().any(|n| n == &name) {
                    continue;
                }
                if name == sender_name || name == context_name {
                    continue;
                }
                if let Some(ty) = env.lookup(&name) {
                    if let Ty::Object { .. } = ty {
                        if reported.insert(name.clone()) {
                            self.err(
                                format!(
                                    "closure captures borrowed `{}`, which is neither the sender nor the context",
                                    name
                                ),
                                use_span,
                            );
                        }
                    }
                }
            }
        }
        let _ = span;
    }

    fn check_tree(&mut self, children: &mut [TreeChild], object: &str, env: &mut Env) {
        for child in children {
            let class_ty = self.sym.resolve_ty(&TypeRef::named(&child.ty, child.span.clone()));
            let class_name = object_of(&class_ty).map(|(n, _)| n);
            for entry in &mut child.entries {
                match entry {
                    TreeEntry::Binding { prop, expr, span } => {
                        let target_ty = class_name
                            .as_ref()
                            .and_then(|c| self.sym.find_prop(c, prop))
                            .map(|p| p.ty)
                            .unwrap_or(Ty::Unknown);
                        self.check_expr(expr, env, Some(&target_ty));
                        let _ = self.binding_has_deps(
                            expr,
                            object,
                            child.name.as_ref().map(|n| (n.as_str(), child.ty.as_str())),
                        );
                        let _ = span;
                    }
                    TreeEntry::Handler {
                        target,
                        args,
                        body,
                        span,
                    } => {
                        let mut h_env = env.clone();
                        h_env.in_handler = true;
                        let mut params = Vec::new();
                        if let Some(class) = &class_name {
                            if target.len() == 1 {
                                if let Some(ps) = self.sym.find_signal(class, &target[0]) {
                                    params = ps;
                                }
                            }
                        }
                        h_env.push();
                        if let Some(names) = args {
                            for (i, n) in names.iter().enumerate() {
                                let ty = params.get(i).map(|(_, t)| t.clone()).unwrap_or(Ty::Unknown);
                                h_env.insert(n.clone(), ty, false);
                            }
                        }
                        self.check_block(body, &mut h_env);
                        h_env.pop();
                        let _ = span;
                    }
                    TreeEntry::Child(nested) => {
                        self.check_tree(std::slice::from_mut(nested), object, env);
                    }
                }
            }
        }
    }

    fn binding_has_deps(
        &mut self,
        expr: &Expr,
        object: &str,
        child: Option<(&str, &str)>,
    ) -> (bool, Vec<(String, String, String)>) {
        let mut deps = Vec::new();
        let mut errors = Vec::new();
        self.walk_binding(expr, object, child, &mut deps, &mut errors);
        let nonempty = !deps.is_empty();
        for (msg, span) in errors {
            self.err(msg, span);
        }
        (nonempty, deps)
    }

    fn walk_binding(
        &self,
        expr: &Expr,
        object: &str,
        child: Option<(&str, &str)>,
        deps: &mut Vec<(String, String, String)>,
        errors: &mut Vec<(String, Span)>,
    ) {
        match &expr.kind {
            ExprKind::Ident(name) => {
                if let Some(prop) = self.sym.find_prop(object, name) {
                    if let Some(notify) = prop.notify {
                        deps.push(("self".to_string(), object.to_string(), notify));
                    }
                } else if let Some(field) = self.sym.find_field(object, name) {
                    if matches!(field.ty, Ty::Object { .. } | Ty::Owned(_) | Ty::Child(_) | Ty::Weak(_)) {
                        // object child field alone is not a property read
                    } else {
                        errors.push((
                            format!("binding reads `{}`, which has no change signal", name),
                            expr.span.clone(),
                        ));
                    }
                }
            }
            ExprKind::Member { obj, name, .. } => {
                let mut handled = false;
                if let Some((child_name, child_ty)) = child {
                    if let ExprKind::Ident(root) = &obj.kind {
                        if root == child_name {
                            let child_class = self.sym.resolve_ty(&TypeRef::named(child_ty, expr.span.clone()));
                            if let Some((class, _)) = object_of(&child_class) {
                                if let Some(prop) = self.sym.find_prop(&class, name) {
                                    handled = true;
                                    if let Some(notify) = prop.notify {
                                        deps.push((child_name.to_string(), class, notify));
                                    } else {
                                        errors.push((
                                            format!(
                                                "binding reads `{}.{}`, which has no change signal",
                                                child_name, name
                                            ),
                                            expr.span.clone(),
                                        ));
                                    }
                                }
                            }
                        }
                    }
                }
                if !handled {
                    self.walk_binding(obj, object, child, deps, errors);
                }
            }
            ExprKind::Call { callee, args } => {
                if let ExprKind::Member { obj, .. } = &callee.kind {
                    self.walk_binding(obj, object, child, deps, errors);
                } else {
                    self.walk_binding(callee, object, child, deps, errors);
                }
                for arg in args {
                    self.walk_binding(&arg.value, object, child, deps, errors);
                }
            }
            ExprKind::StringLit(parts) => {
                for part in parts {
                    if let StringPart::Expr(e) = part {
                        self.walk_binding(e, object, child, deps, errors);
                    }
                }
            }
            ExprKind::Index { obj, idx } => {
                self.walk_binding(obj, object, child, deps, errors);
                self.walk_binding(idx, object, child, deps, errors);
            }
            ExprKind::Unary { expr, .. } | ExprKind::Force(expr) | ExprKind::Try(expr) | ExprKind::Await(expr) => {
                self.walk_binding(expr, object, child, deps, errors)
            }
            ExprKind::Binary { lhs, rhs, .. } | ExprKind::Coalesce { lhs, rhs } | ExprKind::Range { lhs, rhs, .. } => {
                self.walk_binding(lhs, object, child, deps, errors);
                self.walk_binding(rhs, object, child, deps, errors);
            }
            ExprKind::If {
                cond,
                then_block,
                else_expr,
            } => {
                self.walk_binding(cond, object, child, deps, errors);
                self.walk_block_binding(then_block, object, child, deps, errors);
                if let Some(e) = else_expr {
                    self.walk_binding(e, object, child, deps, errors);
                }
            }
            ExprKind::IfLet {
                expr,
                then_block,
                else_expr,
                ..
            } => {
                self.walk_binding(expr, object, child, deps, errors);
                self.walk_block_binding(then_block, object, child, deps, errors);
                if let Some(e) = else_expr {
                    self.walk_binding(e, object, child, deps, errors);
                }
            }
            ExprKind::Match { scrutinee, arms } => {
                self.walk_binding(scrutinee, object, child, deps, errors);
                for arm in arms {
                    self.walk_binding(&arm.body, object, child, deps, errors);
                }
            }
            ExprKind::Block(block) => self.walk_block_binding(block, object, child, deps, errors),
            ExprKind::Closure { body, .. } => self.walk_binding(body, object, child, deps, errors),
            ExprKind::Array(items) => {
                for i in items {
                    self.walk_binding(i, object, child, deps, errors);
                }
            }
            ExprKind::MapLit(items) => {
                for (k, v) in items {
                    self.walk_binding(k, object, child, deps, errors);
                    self.walk_binding(v, object, child, deps, errors);
                }
            }
            ExprKind::Assign { target, value, .. } => {
                self.walk_binding(target, object, child, deps, errors);
                self.walk_binding(value, object, child, deps, errors);
            }
            ExprKind::Else { expr, fallback } => {
                self.walk_binding(expr, object, child, deps, errors);
                self.walk_block_binding(fallback, object, child, deps, errors);
            }
            _ => {}
        }
    }

    fn walk_block_binding(
        &self,
        block: &Block,
        object: &str,
        child: Option<(&str, &str)>,
        deps: &mut Vec<(String, String, String)>,
        errors: &mut Vec<(String, Span)>,
    ) {
        for stmt in &block.stmts {
            if let Stmt::Expr { expr, .. } = stmt {
                self.walk_binding(expr, object, child, deps, errors);
            }
        }
    }

    fn check_expr(&mut self, expr: &mut Expr, env: &mut Env, expected: Option<&Ty>) -> Ty {
        let ty = match &mut expr.kind {
            ExprKind::IntLit(_) => Ty::Int,
            ExprKind::FloatLit(_) => Ty::Float,
            ExprKind::BoolLit(_) => Ty::Bool,
            ExprKind::Null => Ty::Null,
            ExprKind::StringLit(parts) => {
                for part in parts {
                    if let StringPart::Expr(e) = part {
                        self.check_expr(e, env, None);
                    }
                }
                Ty::String
            }
            ExprKind::Ident(name) => self.resolve_ident(name, env),
            ExprKind::SelfExpr => {
                if let Some(obj) = &env.self_obj {
                    Ty::Object {
                        name: obj.clone(),
                        nullable: false,
                    }
                } else if let Some(st) = &env.self_struct {
                    Ty::Struct(st.clone())
                } else {
                    Ty::Unknown
                }
            }
            ExprKind::Member { obj, name, optional } => self.check_member(expr.span.clone(), obj, name, *optional, env),
            ExprKind::Index { obj, idx } => {
                let obj_ty = self.check_expr(obj, env, None);
                self.check_expr(idx, env, None);
                match obj_ty {
                    Ty::List(inner) => *inner,
                    Ty::Map(_, v) => *v,
                    Ty::String => Ty::String,
                    other => other,
                }
            }
            ExprKind::Call { callee, args } => self.check_call(expr.span.clone(), callee, args, env, expected),
            ExprKind::Unary { op, expr: inner } => {
                let t = self.check_expr(inner, env, None);
                if op == "!" {
                    Ty::Bool
                } else {
                    t
                }
            }
            ExprKind::Binary { op, lhs, rhs } => {
                let lt = self.check_expr(lhs, env, None);
                let rt = self.check_expr(rhs, env, None);
                match op.as_str() {
                    "==" | "!=" | "<" | "<=" | ">" | ">=" | "&&" | "||" => Ty::Bool,
                    "|" => {
                        if matches!(lt, Ty::QtEnum(_) | Ty::Flags(_)) {
                            lt
                        } else {
                            rt
                        }
                    }
                    "+" | "-" | "*" | "/" | "%" => {
                        if matches!(lt, Ty::Float) || matches!(rt, Ty::Float) {
                            Ty::Float
                        } else {
                            Ty::Int
                        }
                    }
                    _ => Ty::Unknown,
                }
            }
            ExprKind::Range { lhs, rhs, .. } => {
                self.check_expr(lhs, env, Some(&Ty::Int));
                self.check_expr(rhs, env, Some(&Ty::Int));
                Ty::Range
            }
            ExprKind::Coalesce { lhs, rhs } => {
                let lt = self.check_expr(lhs, env, None);
                let inner = nullable_inner(&lt).unwrap_or(lt);
                self.check_expr(rhs, env, Some(&inner));
                inner
            }
            ExprKind::If {
                cond,
                then_block,
                else_expr,
            } => {
                self.check_expr(cond, env, Some(&Ty::Bool));
                let then_ty = self.check_block(then_block, env);
                if let Some(e) = else_expr {
                    let else_ty = self.check_expr(e, env, Some(&then_ty));
                    if then_ty == Ty::Unit {
                        else_ty
                    } else {
                        then_ty
                    }
                } else {
                    Ty::Unit
                }
            }
            ExprKind::IfLet {
                name,
                expr: inner,
                then_block,
                else_expr,
            } => {
                let inner_ty = self.check_expr(inner, env, None);
                let unwrapped = nullable_inner(&inner_ty).unwrap_or(inner_ty);
                env.push();
                env.insert(name.clone(), unwrapped, false);
                let then_ty = self.check_block(then_block, env);
                env.pop();
                if let Some(e) = else_expr {
                    self.check_expr(e, env, Some(&then_ty));
                }
                then_ty
            }
            ExprKind::Match { scrutinee, arms } => self.check_match(scrutinee, arms, env),
            ExprKind::Block(block) => self.check_block(block, env),
            ExprKind::Closure { params, body } => {
                env.push();
                let mut tys = Vec::new();
                for p in params {
                    let ty = p.ty.as_ref().map(|t| self.sym.resolve_ty(t)).unwrap_or(Ty::Unknown);
                    tys.push(ty.clone());
                    env.insert(p.name.clone(), ty, false);
                }
                let body_ty = self.check_expr(body, env, None);
                env.pop();
                Ty::Closure(tys, Box::new(body_ty))
            }
            ExprKind::Array(items) => {
                let elem_expected = match expected {
                    Some(Ty::List(inner)) => Some((**inner).clone()),
                    _ => None,
                };
                let mut elem_ty = elem_expected.clone().unwrap_or(Ty::Unknown);
                for item in items {
                    let t = self.check_expr(item, env, elem_expected.as_ref());
                    if elem_ty == Ty::Unknown {
                        elem_ty = t;
                    }
                }
                Ty::List(Box::new(elem_ty))
            }
            ExprKind::MapLit(items) => {
                let (key_expected, val_expected) = match expected {
                    Some(Ty::Map(k, v)) => (Some((**k).clone()), Some((**v).clone())),
                    _ => (None, None),
                };
                let mut key_ty = key_expected.clone().unwrap_or(Ty::Unknown);
                let mut val_ty = val_expected.clone().unwrap_or(Ty::Unknown);
                for (k, v) in items {
                    let kt = self.check_expr(k, env, key_expected.as_ref());
                    let vt = self.check_expr(v, env, val_expected.as_ref());
                    if key_ty == Ty::Unknown {
                        key_ty = kt;
                    }
                    if val_ty == Ty::Unknown {
                        val_ty = vt;
                    }
                }
                Ty::Map(Box::new(key_ty), Box::new(val_ty))
            }
            ExprKind::Assign { target, op, value } => {
                self.check_assign(expr.span.clone(), target, op, value, env);
                Ty::Unit
            }
            ExprKind::Try(inner) => {
                if env.in_handler {
                    self.err("`?` cannot propagate out of a handler", expr.span.clone());
                }
                let inner_ty = self.check_expr(inner, env, None);
                match inner_ty {
                    Ty::Result(ok, _) => *ok,
                    other => other,
                }
            }
            ExprKind::Force(inner) => {
                let inner_ty = self.check_expr(inner, env, None);
                nullable_inner(&inner_ty).unwrap_or(inner_ty)
            }
            ExprKind::Await(inner) => self.check_expr(inner, env, None),
            ExprKind::Else { expr: inner, fallback } => {
                let inner_ty = self.check_expr(inner, env, None);
                let unwrapped = match inner_ty {
                    Ty::Result(ok, _) => *ok,
                    other => nullable_inner(&other).unwrap_or(other),
                };
                self.check_block(fallback, env);
                unwrapped
            }
        };
        expr.ty = ty.clone();
        ty
    }

    fn resolve_ident(&mut self, name: &str, env: &Env) -> Ty {
        if let Some(ty) = env.lookup(name) {
            return ty;
        }
        if let Some(obj) = &env.self_obj {
            if let Some(prop) = self.sym.find_prop(obj, name) {
                return prop.ty;
            }
            if let Some(field) = self.sym.find_field(obj, name) {
                return field.ty;
            }
            if self.sym.find_signal(obj, name).is_some() {
                return Ty::Unit;
            }
        }
        if let Some(st) = &env.self_struct {
            if let Some(info) = self.sym.structs.get(st) {
                if let Some((_, ty)) = info.fields.iter().find(|(n, _)| n == name) {
                    return ty.clone();
                }
            }
        }
        if let Some(sig) = self.sym.functions.get(name) {
            return Ty::Closure(
                sig.params.iter().map(|(_, t)| t.clone()).collect(),
                Box::new(sig.ret.clone()),
            );
        }
        if let Some((ty, _)) = self.sym.constant(&[name.to_string()]) {
            return ty;
        }
        Ty::Unknown
    }

    fn check_member(&mut self, span: Span, obj: &mut Expr, name: &str, optional: bool, env: &mut Env) -> Ty {
        if let ExprKind::Ident(type_name) = &obj.kind {
            if is_type_name(&self.sym, type_name) {
                if let Some((ty, _)) = self.sym.constant(&[type_name.clone(), name.to_string()]) {
                    return ty;
                }
            }
        }
        let obj_ty = self.check_expr(obj, env, None);
        if let Some(inner) = nullable_inner(&obj_ty) {
            if !optional {
                let name = expr_name(obj);
                self.err(format!("`{}` may be null", name), obj.span.clone());
            }
            let member_ty = self.member_type(&inner, name, span, env);
            return if optional { make_optional(member_ty) } else { member_ty };
        }
        self.member_type(&obj_ty, name, span, env)
    }

    fn member_type(&mut self, ty: &Ty, name: &str, span: Span, env: &mut Env) -> Ty {
        match ty {
            Ty::Owned(_) | Ty::Child(_) | Ty::Weak(_) => {
                let inner = unwrap_ownership(ty);
                return self.member_type(&inner, name, span, env);
            }
            Ty::Object { name: obj, .. } => {
                if let Some(prop) = self.sym.find_prop(obj, name) {
                    return prop.ty;
                }
                if let Some(field) = self.sym.find_field(obj, name) {
                    return field.ty;
                }
                if self.sym.find_signal(obj, name).is_some() {
                    return Ty::Unit;
                }
                if let Some(m) = self.sym.find_method(obj, name) {
                    return Ty::Closure(m.params().iter().map(|(_, t)| t.clone()).collect(), Box::new(m.ret()));
                }
                Ty::Unknown
            }
            Ty::Struct(st) => {
                if let Some(info) = self.sym.structs.get(st) {
                    if let Some((_, fty)) = info.fields.iter().find(|(n, _)| n == name) {
                        return fty.clone();
                    }
                    if let Some(sig) = info.methods.get(name) {
                        return Ty::Closure(
                            sig.params.iter().map(|(_, t)| t.clone()).collect(),
                            Box::new(sig.ret.clone()),
                        );
                    }
                }
                Ty::Unknown
            }
            Ty::Value(v) => {
                if let Some(m) = self.sym.bindings.find_value_method(v, name) {
                    return Ty::Closure(m.params.iter().map(|p| p.ty.clone()).collect(), Box::new(m.ret.clone()));
                }
                Ty::Unknown
            }
            Ty::String => Ty::Unknown,
            _ => {
                let _ = env;
                let _ = span;
                Ty::Unknown
            }
        }
    }

    fn check_call(
        &mut self,
        span: Span,
        callee: &mut Expr,
        args: &mut [CallArg],
        env: &mut Env,
        expected: Option<&Ty>,
    ) -> Ty {
        // Type-qualified call: Type.member(...)
        if let ExprKind::Member {
            obj, name, optional, ..
        } = &mut callee.kind
        {
            if let ExprKind::Ident(type_name) = &obj.kind {
                if is_type_name(&self.sym, type_name) {
                    return self.check_static_or_ctor(span, type_name, name, args, env, expected);
                }
                if type_name == "String" {
                    if name == "fromUtf8" {
                        for arg in args {
                            self.check_expr(&mut arg.value, env, None);
                        }
                        return Ty::String;
                    }
                }
            }
            let opt = *optional;
            let recv_ty = self.check_expr(obj, env, None);
            let mut unwrapped = recv_ty.clone();
            let mut nullable = false;
            if let Some(inner) = nullable_inner(&recv_ty) {
                nullable = true;
                if !opt {
                    let n = expr_name(obj);
                    self.err(format!("`{}` may be null", n), obj.span.clone());
                }
                unwrapped = inner;
            }
            unwrapped = unwrap_ownership(&unwrapped);
            let ret = self.check_method_call(span, &unwrapped, name, args, env, expected);
            return if nullable || opt { make_optional(ret) } else { ret };
        }
        if let ExprKind::Ident(name) = &callee.kind.clone() {
            if name == "print" {
                for arg in args {
                    self.check_expr(&mut arg.value, env, Some(&Ty::String));
                }
                return Ty::Unit;
            }
            if name == "sleep" {
                for arg in args {
                    self.check_expr(&mut arg.value, env, Some(&Ty::Int));
                }
                return Ty::Unit;
            }
            if name == "abs" || name == "min" || name == "max" {
                let mut first = Ty::Unknown;
                for (i, arg) in args.iter_mut().enumerate() {
                    let t = self.check_expr(&mut arg.value, env, None);
                    if i == 0 {
                        first = t;
                    }
                }
                return first;
            }
            if name == "Ok" || name == "Err" {
                for arg in args {
                    self.check_expr(&mut arg.value, env, None);
                }
                if let Some(Ty::Result(_, _)) = expected {
                    return expected.unwrap().clone();
                }
                return Ty::Result(Box::new(Ty::Unknown), Box::new(Ty::Unknown));
            }
            if let Some(sig) = self.sym.functions.get(name).cloned() {
                for (i, arg) in args.iter_mut().enumerate() {
                    let exp = sig.params.get(i).map(|(_, t)| t.clone());
                    self.check_expr(&mut arg.value, env, exp.as_ref());
                }
                return sig.ret;
            }
            if let Some(obj) = env.self_obj.clone() {
                if let Some(sig) = self.sym.objects.get(&obj).and_then(|i| i.methods.get(name)).cloned() {
                    for (i, arg) in args.iter_mut().enumerate() {
                        let exp = sig.params.get(i).map(|(_, t)| t.clone());
                        self.check_expr(&mut arg.value, env, exp.as_ref());
                    }
                    return sig.ret;
                }
                if let Some(params) = self.sym.find_signal(&obj, name) {
                    for (i, arg) in args.iter_mut().enumerate() {
                        let exp = params.get(i).map(|(_, t)| t.clone());
                        self.check_expr(&mut arg.value, env, exp.as_ref());
                    }
                    return Ty::Unit;
                }
                if let Some(m) = self.sym.find_method(&obj, name) {
                    let params = m.params();
                    for (i, arg) in args.iter_mut().enumerate() {
                        let exp = params.get(i).map(|(_, t)| t.clone());
                        self.check_expr(&mut arg.value, env, exp.as_ref());
                    }
                    return m.ret();
                }
            }
            if is_type_name(&self.sym, name) {
                return self.check_ctor(span, name, args, env);
            }
            if let Some(Ty::Closure(params, ret)) = env.lookup(name) {
                for (i, arg) in args.iter_mut().enumerate() {
                    let exp = params.get(i).cloned();
                    self.check_expr(&mut arg.value, env, exp.as_ref());
                }
                return *ret;
            }
            // Unknown call: still check arguments.
            for arg in args {
                self.check_expr(&mut arg.value, env, None);
            }
            return Ty::Unknown;
        }
        // Any other callee (closure value).
        let callee_ty = self.check_expr(callee, env, None);
        for arg in args {
            self.check_expr(&mut arg.value, env, None);
        }
        match callee_ty {
            Ty::Closure(_, ret) => *ret,
            other => other,
        }
    }

    fn check_static_or_ctor(
        &mut self,
        span: Span,
        type_name: &str,
        name: &str,
        args: &mut [CallArg],
        env: &mut Env,
        expected: Option<&Ty>,
    ) -> Ty {
        if let Some(info) = self.sym.enums.get(type_name).cloned() {
            if let Some(case) = info.cases.iter().find(|c| c.name == name).cloned() {
                for (i, arg) in args.iter_mut().enumerate() {
                    let exp = case.fields.get(i).map(|(_, t)| t.clone());
                    self.check_expr(&mut arg.value, env, exp.as_ref());
                }
                return Ty::Enum(info.name);
            }
        }
        if let Some((ty, _)) = self.sym.constant(&[type_name.to_string(), name.to_string()]) {
            let _ = span;
            return ty;
        }
        // Static methods on binding classes and value types.
        if let Some(m) = self.sym.bindings.find_method(type_name, name) {
            if m.is_static {
                for (i, arg) in args.iter_mut().enumerate() {
                    let exp = m.params.get(i).map(|p| p.ty.clone());
                    self.check_expr(&mut arg.value, env, exp.as_ref());
                }
                return m.ret;
            }
        }
        let value_method = self
            .sym
            .bindings
            .values
            .get(type_name)
            .and_then(|v| v.methods.get(name))
            .and_then(|ms| ms.first())
            .cloned();
        if let Some(m) = value_method {
            if m.is_static {
                for (i, arg) in args.iter_mut().enumerate() {
                    let exp = m.params.get(i).map(|p| p.ty.clone());
                    self.check_expr(&mut arg.value, env, exp.as_ref());
                }
                return m.ret;
            }
        }
        let _ = expected;
        for arg in args {
            self.check_expr(&mut arg.value, env, None);
        }
        Ty::Unknown
    }

    fn check_method_call(
        &mut self,
        span: Span,
        recv: &Ty,
        name: &str,
        args: &mut [CallArg],
        env: &mut Env,
        expected: Option<&Ty>,
    ) -> Ty {
        match recv {
            Ty::String => {
                let expected_params: Vec<Option<Ty>> = match name {
                    "split" | "startsWith" => vec![Some(Ty::String)],
                    "indexOf" => vec![Some(Ty::String)],
                    "left" => vec![Some(Ty::Int)],
                    "mid" => vec![Some(Ty::Int), Some(Ty::Int)],
                    _ => vec![],
                };
                for (i, arg) in args.iter_mut().enumerate() {
                    let exp = expected_params.get(i).cloned().flatten();
                    self.check_expr(&mut arg.value, env, exp.as_ref());
                }
                match name {
                    "length" | "size" | "indexOf" => Ty::Int,
                    "isEmpty" | "startsWith" => Ty::Bool,
                    "split" => Ty::List(Box::new(Ty::String)),
                    "trimmed" | "left" | "mid" | "toUpper" | "toLower" => Ty::String,
                    _ => Ty::Unknown,
                }
            }
            Ty::List(inner) => match name {
                "append" => {
                    if let Some(arg) = args.first_mut() {
                        self.check_expr(&mut arg.value, env, Some(inner));
                    }
                    Ty::Unit
                }
                "size" | "length" => Ty::Int,
                "isEmpty" => Ty::Bool,
                "contains" => {
                    if let Some(arg) = args.first_mut() {
                        self.check_expr(&mut arg.value, env, Some(inner));
                    }
                    Ty::Bool
                }
                "join" => {
                    for arg in args.iter_mut() {
                        self.check_expr(&mut arg.value, env, Some(&Ty::String));
                    }
                    Ty::String
                }
                "sorted" => Ty::List(inner.clone()),
                "map" => {
                    let mut result = Ty::Unknown;
                    if let Some(arg) = args.first_mut() {
                        if let ExprKind::Closure { params, body } = &mut arg.value.kind {
                            env.push();
                            let mut tys = Vec::new();
                            for (i, p) in params.iter_mut().enumerate() {
                                let ty = p.ty.as_ref().map(|t| self.sym.resolve_ty(t)).unwrap_or_else(|| {
                                    if i == 0 {
                                        (**inner).clone()
                                    } else {
                                        Ty::Unknown
                                    }
                                });
                                tys.push(ty.clone());
                                env.insert(p.name.clone(), ty, false);
                            }
                            result = self.check_expr(body, env, None);
                            env.pop();
                        } else {
                            self.check_expr(&mut arg.value, env, None);
                        }
                    }
                    Ty::List(Box::new(result))
                }
                "filter" => {
                    if let Some(arg) = args.first_mut() {
                        if let ExprKind::Closure { params, body } = &mut arg.value.kind {
                            env.push();
                            if let Some(p) = params.first_mut() {
                                let ty =
                                    p.ty.as_ref()
                                        .map(|t| self.sym.resolve_ty(t))
                                        .unwrap_or_else(|| (**inner).clone());
                                env.insert(p.name.clone(), ty, false);
                            }
                            self.check_expr(body, env, None);
                            env.pop();
                        }
                    }
                    Ty::List(inner.clone())
                }
                _ => {
                    for arg in args {
                        self.check_expr(&mut arg.value, env, None);
                    }
                    Ty::Unknown
                }
            },
            Ty::Map(k, v) => match name {
                "value" => {
                    if let Some(arg) = args.first_mut() {
                        self.check_expr(&mut arg.value, env, Some(k));
                    }
                    if let Some(arg) = args.get_mut(1) {
                        self.check_expr(&mut arg.value, env, Some(v));
                    }
                    (**v).clone()
                }
                "keys" => Ty::List(k.clone()),
                "size" | "length" => Ty::Int,
                "contains" => {
                    if let Some(arg) = args.first_mut() {
                        self.check_expr(&mut arg.value, env, Some(k));
                    }
                    Ty::Bool
                }
                _ => {
                    for arg in args {
                        self.check_expr(&mut arg.value, env, None);
                    }
                    Ty::Unknown
                }
            },
            Ty::Range => match name {
                "map" => {
                    let mut result = Ty::Unknown;
                    if let Some(arg) = args.first_mut() {
                        if let ExprKind::Closure { params, body } = &mut arg.value.kind {
                            env.push();
                            if let Some(p) = params.first_mut() {
                                env.insert(p.name.clone(), Ty::Int, false);
                            }
                            result = self.check_expr(body, env, None);
                            env.pop();
                        }
                    }
                    Ty::List(Box::new(result))
                }
                "filter" => {
                    if let Some(arg) = args.first_mut() {
                        if let ExprKind::Closure { params, body } = &mut arg.value.kind {
                            env.push();
                            if let Some(p) = params.first_mut() {
                                env.insert(p.name.clone(), Ty::Int, false);
                            }
                            self.check_expr(body, env, None);
                            env.pop();
                        }
                    }
                    Ty::List(Box::new(Ty::Int))
                }
                _ => Ty::Unknown,
            },
            Ty::Object { name: obj, .. } => {
                if let Some(m) = self.sym.find_method(obj, name) {
                    let params = m.params();
                    for (i, arg) in args.iter_mut().enumerate() {
                        let exp = params.get(i).map(|(_, t)| t.clone());
                        self.check_expr(&mut arg.value, env, exp.as_ref());
                    }
                    if let MethodRes::Binding(b) = &m {
                        if let Some(kind) = b.ret_owned {
                            let ret = b.ret.clone();
                            let _ = kind;
                            return Ty::Owned(Box::new(ret));
                        }
                    }
                    return m.ret();
                }
                if let Some(params) = self.sym.find_signal(obj, name) {
                    for (i, arg) in args.iter_mut().enumerate() {
                        let exp = params.get(i).map(|(_, t)| t.clone());
                        self.check_expr(&mut arg.value, env, exp.as_ref());
                    }
                    return Ty::Unit;
                }
                for arg in args {
                    self.check_expr(&mut arg.value, env, None);
                }
                Ty::Unknown
            }
            Ty::Struct(st) => {
                if let Some(info) = self.sym.structs.get(st).cloned() {
                    if let Some(sig) = info.methods.get(name).cloned() {
                        for (i, arg) in args.iter_mut().enumerate() {
                            let exp = sig.params.get(i).map(|(_, t)| t.clone());
                            self.check_expr(&mut arg.value, env, exp.as_ref());
                        }
                        return sig.ret;
                    }
                }
                for arg in args {
                    self.check_expr(&mut arg.value, env, None);
                }
                Ty::Unknown
            }
            Ty::Value(v) => {
                if let Some(m) = self.sym.bindings.find_value_method(v, name) {
                    for (i, arg) in args.iter_mut().enumerate() {
                        let exp = m.params.get(i).map(|p| p.ty.clone());
                        self.check_expr(&mut arg.value, env, exp.as_ref());
                    }
                    return m.ret;
                }
                for arg in args {
                    self.check_expr(&mut arg.value, env, None);
                }
                Ty::Unknown
            }
            _ => {
                let _ = span;
                let _ = expected;
                for arg in args {
                    self.check_expr(&mut arg.value, env, None);
                }
                Ty::Unknown
            }
        }
    }

    fn check_ctor(&mut self, span: Span, name: &str, args: &mut [CallArg], env: &mut Env) -> Ty {
        if self.sym.names.structs.contains(name) {
            let info = self.sym.structs.get(name).cloned();
            if let Some(info) = info {
                for (i, arg) in args.iter_mut().enumerate() {
                    let exp = if let Some(n) = &arg.name {
                        info.fields.iter().find(|(f, _)| f == n).map(|(_, t)| t.clone())
                    } else {
                        info.fields.get(i).map(|(_, t)| t.clone())
                    };
                    self.check_expr(&mut arg.value, env, exp.as_ref());
                }
            }
            return Ty::Struct(name.to_string());
        }
        if self.sym.names.objects.contains(name) {
            let mut parent_nonnull = false;
            for arg in args.iter_mut() {
                if arg.name.as_deref() == Some("parent") {
                    let t = self.check_expr(&mut arg.value, env, None);
                    if is_nullable(&t) {
                        self.err("parent may be null, so ownership is unknown", span.clone());
                    } else if !matches!(t, Ty::Null) {
                        parent_nonnull = true;
                    }
                } else {
                    self.check_expr(&mut arg.value, env, None);
                }
            }
            let ty = Ty::Object {
                name: name.to_string(),
                nullable: false,
            };
            if env.in_tree || parent_nonnull {
                Ty::Object {
                    name: name.to_string(),
                    nullable: false,
                }
            } else {
                Ty::Owned(Box::new(ty))
            }
        } else if let Some(value_info) = self.sym.bindings.values.get(name).cloned() {
            let _ = value_info;
            for arg in args.iter_mut() {
                self.check_expr(&mut arg.value, env, None);
            }
            Ty::Value(name.to_string())
        } else if let Some(class) = self.sym.bindings.classes.get(name).cloned() {
            // Select an init overload that fits the supplied arguments.
            let mut chosen: Option<Vec<crate::bindings::ParamInfo>> = None;
            for init in &class.inits {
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
                        chosen = Some(init.params.clone());
                        break;
                    }
                }
            }
            let mut parent_nonnull = false;
            for (i, arg) in args.iter_mut().enumerate() {
                let exp = chosen.as_ref().and_then(|params| {
                    if let Some(n) = &arg.name {
                        params.iter().find(|p| &p.name == n).map(|p| p.ty.clone())
                    } else {
                        params.get(i).map(|p| p.ty.clone())
                    }
                });
                let t = self.check_expr(&mut arg.value, env, exp.as_ref());
                let is_parent = arg.name.as_deref() == Some("parent")
                    || chosen
                        .as_ref()
                        .and_then(|params| {
                            if let Some(n) = &arg.name {
                                params.iter().find(|p| &p.name == n)
                            } else {
                                params.get(i)
                            }
                        })
                        .map(|p| p.parent)
                        .unwrap_or(false);
                if is_parent {
                    if is_nullable(&t) {
                        self.err("parent may be null, so ownership is unknown", span.clone());
                    } else if !matches!(t, Ty::Null) {
                        parent_nonnull = true;
                    }
                }
            }
            let ty = Ty::Object {
                name: name.to_string(),
                nullable: false,
            };
            if env.in_tree || parent_nonnull {
                Ty::Object {
                    name: name.to_string(),
                    nullable: false,
                }
            } else {
                Ty::Owned(Box::new(ty))
            }
        } else {
            for arg in args {
                self.check_expr(&mut arg.value, env, None);
            }
            Ty::Unknown
        }
    }

    fn check_assign(&mut self, span: Span, target: &mut Expr, _op: &str, value: &mut Expr, env: &mut Env) {
        let target_ty = match &mut target.kind {
            ExprKind::Ident(name) => {
                if let Some(ty) = env.lookup(name) {
                    ty
                } else if let Some(obj) = &env.self_obj {
                    if let Some(prop) = self.sym.find_prop(obj, name) {
                        prop.ty
                    } else if let Some(field) = self.sym.find_field(obj, name) {
                        field.ty
                    } else {
                        Ty::Unknown
                    }
                } else if let Some(st) = &env.self_struct {
                    self.sym
                        .structs
                        .get(st)
                        .and_then(|i| i.fields.iter().find(|(n, _)| n == name))
                        .map(|(_, t)| t.clone())
                        .unwrap_or(Ty::Unknown)
                } else {
                    Ty::Unknown
                }
            }
            ExprKind::Member { obj, name, .. } => {
                let recv_ty = self.check_expr(obj, env, None);
                if let Some(inner) = nullable_inner(&recv_ty) {
                    let _ = inner;
                    let n = expr_name(obj);
                    self.err(format!("`{}` may be null", n), obj.span.clone());
                }
                let base = unwrap_ownership(&nullable_inner(&recv_ty).unwrap_or(recv_ty));
                let ty = match &base {
                    Ty::Object { name: obj_name, .. } => self
                        .sym
                        .find_prop(obj_name, name)
                        .map(|p| p.ty)
                        .or_else(|| self.sym.find_field(obj_name, name).map(|f| f.ty))
                        .unwrap_or(Ty::Unknown),
                    Ty::Struct(st) => self
                        .sym
                        .structs
                        .get(st)
                        .and_then(|i| i.fields.iter().find(|(n, _)| n == name))
                        .map(|(_, t)| t.clone())
                        .unwrap_or(Ty::Unknown),
                    _ => Ty::Unknown,
                };
                if let Some(path) = expr_path(target) {
                    if env.self_obj.is_some() {
                        if let Some(line) = env.bound.get(&path) {
                            self.err(format!("`{}` is bound at line {}", path, line), span.clone());
                        }
                    }
                }
                ty
            }
            ExprKind::Index { obj, idx } => {
                let obj_ty = self.check_expr(obj, env, None);
                self.check_expr(idx, env, None);
                match obj_ty {
                    Ty::List(inner) => *inner,
                    Ty::Map(_, v) => *v,
                    _ => Ty::Unknown,
                }
            }
            _ => {
                self.check_expr(target, env, None);
                Ty::Unknown
            }
        };
        self.check_expr(value, env, Some(&target_ty));
        target.ty = target_ty;
    }

    fn check_match(&mut self, scrutinee: &mut Expr, arms: &mut [MatchArm], env: &mut Env) -> Ty {
        let scrut_ty = self.check_expr(scrutinee, env, None);
        let mut covered = HashSet::new();
        let mut has_wildcard = false;
        for arm in arms.iter() {
            match &arm.pattern.kind {
                PatternKind::Wildcard => has_wildcard = true,
                PatternKind::Name(path) | PatternKind::Variant { path, .. } => {
                    if let Some(last) = path.last() {
                        covered.insert(last.clone());
                    }
                }
                _ => {}
            }
        }
        let mut missing = Vec::new();
        if !has_wildcard {
            if let Ty::Enum(name) = &scrut_ty {
                if let Some(info) = self.sym.enums.get(name) {
                    for case in &info.cases {
                        if !covered.contains(&case.name) {
                            missing.push(case.name.clone());
                        }
                    }
                }
            } else if let Ty::Result(_, _) = &scrut_ty {
                if !covered.contains("Ok") {
                    missing.push("Ok".to_string());
                }
                if !covered.contains("Err") {
                    missing.push("Err".to_string());
                }
            }
        }
        if !missing.is_empty() {
            let list = missing
                .iter()
                .map(|m| format!("`{}`", m))
                .collect::<Vec<_>>()
                .join(", ");
            self.err(
                format!("match is not exhaustive: missing {}", list),
                scrutinee.span.clone(),
            );
        }
        let mut result_ty = Ty::Unit;
        for arm in arms.iter_mut() {
            env.push();
            let mut binds = HashMap::new();
            self.bind_pattern(&arm.pattern, &scrut_ty, &mut binds);
            for (name, ty) in binds {
                env.insert(name, ty, false);
            }
            let ty = self.check_expr(&mut arm.body, env, None);
            if result_ty == Ty::Unit {
                result_ty = ty;
            }
            env.pop();
        }
        result_ty
    }

    fn bind_pattern(&mut self, pat: &Pattern, scrut_ty: &Ty, binds: &mut HashMap<String, Ty>) {
        match &pat.kind {
            PatternKind::Wildcard | PatternKind::Literal(_) => {}
            PatternKind::Name(path) => {
                if path.len() == 1 {
                    let name = &path[0];
                    if let Ty::Enum(enum_name) = scrut_ty {
                        if self.sym.enum_case(enum_name, name).is_some() {
                            return;
                        }
                    }
                    if let Ty::Result(_, _) = scrut_ty {
                        if name == "Ok" || name == "Err" {
                            return;
                        }
                    }
                    if self.sym.constant(&[name.clone()]).is_some() {
                        return;
                    }
                    binds.insert(name.clone(), scrut_ty.clone());
                }
            }
            PatternKind::Variant { path, args } => {
                if let Ty::Result(ok, err) = scrut_ty {
                    let last = path.last().map(|s| s.as_str()).unwrap_or("");
                    let inner = if last == "Ok" { (**ok).clone() } else { (**err).clone() };
                    if let Some(arg) = args.first() {
                        self.bind_pattern(&arg.pattern, &inner, binds);
                    }
                } else if let Ty::Enum(enum_name) = scrut_ty {
                    let case_name = path.last().cloned().unwrap_or_default();
                    if let Some(case) = self.sym.enum_case(enum_name, &case_name) {
                        for (i, arg) in args.iter().enumerate() {
                            let field_ty = if let Some(field) = &arg.field {
                                case.fields.iter().find(|(n, _)| n == field).map(|(_, t)| t.clone())
                            } else {
                                case.fields.get(i).map(|(_, t)| t.clone())
                            };
                            if let Some(ft) = field_ty {
                                self.bind_pattern(&arg.pattern, &ft, binds);
                            }
                        }
                    }
                } else if let Some(arg) = args.first() {
                    self.bind_pattern(&arg.pattern, scrut_ty, binds);
                }
            }
        }
    }
}

fn is_type_name(sym: &Symbols, name: &str) -> bool {
    sym.names.objects.contains(name)
        || sym.names.structs.contains(name)
        || sym.names.enums.contains(name)
        || sym.bindings.classes.contains_key(name)
        || sym.bindings.values.contains_key(name)
        || sym.bindings.enums.contains_key(name)
}

fn object_of(ty: &Ty) -> Option<(String, bool)> {
    match ty {
        Ty::Object { name, nullable } => Some((name.clone(), *nullable)),
        Ty::Owned(inner) | Ty::Child(inner) | Ty::Weak(inner) => object_of(inner),
        Ty::Optional(inner) => object_of(inner),
        _ => None,
    }
}

pub fn nullable_inner(ty: &Ty) -> Option<Ty> {
    match ty {
        Ty::Optional(inner) => Some((**inner).clone()),
        Ty::Object { name, nullable: true } => Some(Ty::Object {
            name: name.clone(),
            nullable: false,
        }),
        Ty::Weak(inner) => Some((**inner).clone()),
        _ => None,
    }
}

fn unwrap_ownership(ty: &Ty) -> Ty {
    match ty {
        Ty::Owned(inner) | Ty::Child(inner) | Ty::Weak(inner) => unwrap_ownership(inner),
        other => other.clone(),
    }
}

fn is_nullable(ty: &Ty) -> bool {
    matches!(ty, Ty::Optional(_) | Ty::Weak(_)) || matches!(ty, Ty::Object { nullable, .. } if *nullable)
}

fn expr_name(expr: &Expr) -> String {
    match &expr.kind {
        ExprKind::Ident(name) => name.clone(),
        ExprKind::Member { name, .. } => name.clone(),
        ExprKind::Call { callee, .. } => expr_name(callee),
        _ => "value".to_string(),
    }
}

fn expr_path(expr: &Expr) -> Option<String> {
    match &expr.kind {
        ExprKind::Ident(name) => Some(name.clone()),
        ExprKind::Member { obj, name, .. } => expr_path(obj).map(|p| format!("{}.{}", p, name)),
        _ => None,
    }
}

fn collect_uses_block(block: &Block, declared: &mut HashSet<String>, uses: &mut Vec<(String, Span)>) {
    for stmt in &block.stmts {
        match stmt {
            Stmt::Let { name, init, .. } => {
                collect_uses_expr(init, declared, uses);
                declared.insert(name.clone());
            }
            Stmt::Expr { expr, .. } => collect_uses_expr(expr, declared, uses),
            Stmt::Return { value, .. } => {
                if let Some(v) = value {
                    collect_uses_expr(v, declared, uses);
                }
            }
            Stmt::For { var, iter, body, .. } => {
                collect_uses_expr(iter, declared, uses);
                let mut inner = declared.clone();
                inner.insert(var.clone());
                collect_uses_block(body, &mut inner, uses);
            }
            Stmt::While { cond, body, .. } => {
                collect_uses_expr(cond, declared, uses);
                let mut inner = declared.clone();
                collect_uses_block(body, &mut inner, uses);
            }
            Stmt::On { body, .. } => {
                let mut inner = declared.clone();
                collect_uses_block(body, &mut inner, uses);
            }
            _ => {}
        }
    }
}

fn collect_uses_expr(expr: &Expr, declared: &mut HashSet<String>, uses: &mut Vec<(String, Span)>) {
    match &expr.kind {
        ExprKind::Ident(name) => uses.push((name.clone(), expr.span.clone())),
        ExprKind::StringLit(parts) => {
            for part in parts {
                if let StringPart::Expr(e) = part {
                    collect_uses_expr(e, declared, uses);
                }
            }
        }
        ExprKind::Member { obj, .. } => collect_uses_expr(obj, declared, uses),
        ExprKind::Index { obj, idx } => {
            collect_uses_expr(obj, declared, uses);
            collect_uses_expr(idx, declared, uses);
        }
        ExprKind::Call { callee, args } => {
            collect_uses_expr(callee, declared, uses);
            for a in args {
                collect_uses_expr(&a.value, declared, uses);
            }
        }
        ExprKind::Unary { expr, .. } | ExprKind::Force(expr) | ExprKind::Try(expr) | ExprKind::Await(expr) => {
            collect_uses_expr(expr, declared, uses)
        }
        ExprKind::Binary { lhs, rhs, .. } | ExprKind::Coalesce { lhs, rhs } | ExprKind::Range { lhs, rhs, .. } => {
            collect_uses_expr(lhs, declared, uses);
            collect_uses_expr(rhs, declared, uses);
        }
        ExprKind::If {
            cond,
            then_block,
            else_expr,
        } => {
            collect_uses_expr(cond, declared, uses);
            collect_uses_block(then_block, declared, uses);
            if let Some(e) = else_expr {
                collect_uses_expr(e, declared, uses);
            }
        }
        ExprKind::IfLet {
            name,
            expr,
            then_block,
            else_expr,
        } => {
            collect_uses_expr(expr, declared, uses);
            let mut inner = declared.clone();
            inner.insert(name.clone());
            collect_uses_block(then_block, &mut inner, uses);
            if let Some(e) = else_expr {
                collect_uses_expr(e, declared, uses);
            }
        }
        ExprKind::Match { scrutinee, arms } => {
            collect_uses_expr(scrutinee, declared, uses);
            for arm in arms {
                collect_uses_expr(&arm.body, declared, uses);
            }
        }
        ExprKind::Block(b) => collect_uses_block(b, declared, uses),
        ExprKind::Closure { params, body } => {
            let mut inner = declared.clone();
            for p in params {
                inner.insert(p.name.clone());
            }
            collect_uses_expr(body, &mut inner, uses);
        }
        ExprKind::Array(items) => {
            for i in items {
                collect_uses_expr(i, declared, uses);
            }
        }
        ExprKind::MapLit(items) => {
            for (k, v) in items {
                collect_uses_expr(k, declared, uses);
                collect_uses_expr(v, declared, uses);
            }
        }
        ExprKind::Assign { target, value, .. } => {
            collect_uses_expr(target, declared, uses);
            collect_uses_expr(value, declared, uses);
        }
        ExprKind::Else { expr, fallback } => {
            collect_uses_expr(expr, declared, uses);
            collect_uses_block(fallback, declared, uses);
        }
        _ => {}
    }
}
