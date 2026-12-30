//! Closures and function values. A closure is local, stored or connected to a
//! signal. A local one refers to the variables around it; a stored one holds
//! its own copies and checked references, so it may outlive them.

use super::generics::{substitute, type_arguments};
use super::*;
use crate::background::Mark;
use crate::deletes::{self, Framed, SELF};

/// What a closure's frame needs when it may be kept.
#[derive(Clone, Debug)]
pub(super) struct Stored {
    /// For messages about `self`.
    pub at: Span,
    pub is_async: bool,
    /// Class instances it keeps alive, by C++ name.
    pub strong: Vec<String>,
}

/// The type that the place a closure goes to expects.
#[derive(Clone, Debug)]
pub(super) struct Expected {
    pub sig: FnSig,
    /// The value may only be called while the variables around it live.
    pub local: bool,
}

/// What a function or method name used as a value is wanted for.
#[derive(Clone)]
pub(super) enum Want<'a> {
    /// A place with a function type.
    Typed(Expected),
    /// `map`, `filter` and `sorted` give these, and take what comes back.
    Elements(&'a [Ty]),
    /// `connect` sends these, and keeps what it is given.
    Kept(&'a [Ty]),
    /// `let f = name`.
    Infer,
}

impl Expected {
    pub fn of(ty: &Ty) -> Option<Expected> {
        let (sig, local) = match ty {
            Ty::Fn(sig) => (sig, false),
            Ty::LocalFn(sig) => (sig, true),
            Ty::Optional(t) => return Expected::of(t),
            _ => return None,
        };
        Some(Expected {
            sig: sig.clone(),
            local,
        })
    }

    fn ty(&self) -> Ty {
        if self.local {
            Ty::LocalFn(self.sig.clone())
        } else {
            Ty::Fn(self.sig.clone())
        }
    }
}

/// The type a function value has for a parameter: the target keeps it or not as
/// it declares, but the value itself is one like any other.
fn as_stored(ty: &Ty) -> Ty {
    ty.map(&|t| match t {
        Ty::LocalFn(sig) => Some(Ty::Fn(sig.clone())),
        _ => None,
    })
}

/// What calling the method gives.
fn result_of(m: &Method) -> Ty {
    match m.ret_ownership {
        Ownership::Borrowed => m.ret.clone(),
        _ => m.ret.clone().owned_result(),
    }
}

/// `a`, `self.a.b`: reading it again later gives the current object.
fn is_path(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Ident(..) | ExprKind::SelfExpr => true,
        ExprKind::Member { obj, optional, .. } => !optional && is_path(obj),
        _ => false,
    }
}

impl Lowerer<'_> {
    /// A closure literal. What it captures follows from the type wanted.
    pub(super) fn closure_value(
        &mut self,
        params: &[(Name, Option<TypeRef>)],
        body: &Expr,
        expected: Option<&Ty>,
    ) -> Val {
        match expected.and_then(Expected::of) {
            Some(expected) => self.closure(params, body, None, None, Some(expected)),
            None => self.closure(params, body, None, None, None),
        }
    }

    /// `allowed` is given for closures stored in a connection, `expected` when
    /// the place has a function type, `types` when only the parameters are
    /// known.
    pub(super) fn closure(
        &mut self,
        params: &[(Name, Option<TypeRef>)],
        body: &Expr,
        types: Option<&[Ty]>,
        allowed: Option<Vec<String>>,
        expected: Option<Expected>,
    ) -> Val {
        let connection = allowed.is_some();
        // A coroutine can outlive its caller, so it always holds its own.
        let is_stored = expected.as_ref().is_some_and(|e| !e.local || e.sig.is_async);
        let is_async = expected.as_ref().is_some_and(|e| e.sig.is_async) || std::mem::take(&mut self.probe_async);
        let types = expected
            .as_ref()
            .map(|e| e.sig.params.clone())
            .or(types.map(<[Ty]>::to_vec));
        if let Some(e) = &expected {
            if e.sig.params.len() != params.len() {
                let n = e.sig.params.len();
                let noun = if n == 1 { "parameter" } else { "parameters" };
                let message = format!("`{}` needs a closure with {n} {noun}, not {}", e.sig, params.len());
                return self.fail(message, body.span);
            }
        }
        let raw = std::mem::take(&mut self.raw_handler);
        let elements = self.elements.take();
        let weak_handler = std::mem::take(&mut self.weak_handler);
        let outer = self.ctx.clone();
        let mut borrow = std::mem::take(&mut self.borrow);
        let before = self.flow();
        let awaits = self.awaits;
        if connection {
            // A handler runs after `init`.
            for var in self.scopes.iter_mut().flat_map(|s| &mut s.vars) {
                var.state.unset = false;
            }
        }
        let loops = std::mem::take(&mut self.loop_flows);
        self.ctx.in_closure = true;
        // A handler is a method of its own; a stored closure checks `self`
        // at every use already.
        if connection {
            self.ctx.running = self.is_object_method();
            self.ctx.self_checked |= weak_handler;
        }
        // A local closure runs as part of this body; the others do not.
        let around = (connection || is_stored).then(|| std::mem::take(&mut self.acts));
        self.ctx.typed_closure = expected.is_some();
        self.ctx.in_handler |= connection;
        self.ctx.may_assert &= !connection;
        self.ctx.is_async = is_async;
        self.ctx.in_init = false;
        self.ctx.loops.clear();
        // A stored closure inside this one still is in `init`.
        self.ctx.self_forbidden = match () {
            _ if outer.in_init => Some("init"),
            _ if outer.in_deinit => Some("deinit"),
            _ => outer.self_forbidden,
        };
        if is_stored {
            self.ctx.in_stored = true;
            self.ctx.in_handler = false;
            self.ctx.in_stops = false;
            self.ctx.may_assert = false;
            self.ctx.guarded = is_async;
            self.ctx.releases_ret = false;
            self.ctx.keeps_ret = false;
            self.ctx.gives_ret = false;
            self.ctx.checked_ret = false;
            self.ctx.raw_ret = false;
        }
        self.ctx.ret = match &expected {
            _ if connection => Some(Ty::Unit),
            Some(e) => Some((*e.sig.ret).clone()),
            None => None,
        };
        self.scopes.push(Scope {
            vars: Vec::new(),
            closure: Some(Frame {
                allowed,
                stored: is_stored.then(|| Stored {
                    at: body.span,
                    is_async,
                    strong: Vec::new(),
                }),
                captures: Vec::new(),
                watched: Vec::new(),
                uses_this: false,
                uses_outer: false,
                uses_closure: false,
                returned: Borrow::default(),
            }),
        });
        let mut param_types = Vec::new();
        let mut pictures = Vec::new();
        for (i, (name, declared)) in params.iter().enumerate() {
            let given = types.as_ref().and_then(|t| t.get(i));
            let ty = match (declared, given) {
                (Some(t), _) => {
                    let ty = self.sym.resolve(t, &outer.type_params).unwrap_or_else(|d| {
                        self.errors.push(d);
                        Ty::Error
                    });
                    if let Some(want) = given.filter(|w| expected.is_some() && **w != ty && ty != Ty::Error) {
                        self.error(format!("`{}` is a `{want}` here, not a `{ty}`", name.text), name.span);
                    }
                    ty
                }
                (None, Some(t)) => t.clone(),
                (None, None) => {
                    self.error(format!("write the type of `{}`", name.text), name.span);
                    Ty::Error
                }
            };
            let cname = self.declare(name, ty.clone(), false);
            if self.sym.is_picture(&ty) {
                pictures.push(painted(&cname));
            }
            if self.sym.owns(&ty) {
                self.set_source(&name.text, elements.clone());
            }
            param_types.push(ty);
        }
        let ret = self.ctx.ret.clone();
        let discards = connection || ret == Some(Ty::Unit);
        let sink = if discards { Sink::Discard } else { Sink::Return };
        let errors = self.errors.len();
        let (mut lines, diverges) = self.capture(|s| match &body.kind {
            ExprKind::Block(b) => s.block(b, sink),
            _ => s.into(body, sink),
        });
        if let Some(e) = &expected {
            if !diverges && *e.sig.ret != Ty::Unit && self.errors.len() == errors {
                self.error(format!("not every path returns a `{}`", e.sig.ret), body.span);
            }
        }
        if is_async && !diverges {
            lines.push("co_return;".into());
        }
        lines.splice(0..0, pictures);
        let ret = self.ctx.ret.clone().unwrap_or(Ty::Unit);
        self.ctx = outer;
        if let Some(around) = around {
            let acts = std::mem::replace(&mut self.acts, around);
            if connection {
                deletes::wrap(&mut lines, self.frames.len());
                self.frames.push(Framed {
                    acts,
                    this: "this",
                    building: false,
                });
            }
        }
        self.loop_flows = loops;
        let frame = self.scopes.last_mut().and_then(|s| s.closure.take());
        // Coroutine parameters are copies in its frame, and those of a
        // connection to Qt are converted below.
        let guarded = if is_async {
            self.async_guards(params, &param_types, frame.as_ref())
        } else {
            Vec::new()
        };
        if is_async && guarded.is_empty() {
            // There is nothing to watch after all.
            lines.retain(|l| l != GUARD_CHECK);
        }
        let mut plist = self.finish_params();
        if raw {
            let converted = self.convert_params(&mut plist, &param_types);
            lines.splice(0..0, converted);
        }
        self.awaits = awaits;
        self.set_flow(Some(before));
        let Some(f) = frame else { return Val::error() };
        borrow.add(&f.returned);
        if connection && f.uses_this && !self.self_is_qobject() {
            // Nothing disconnects it when `self` goes away.
            self.error(
                "closure captures `self`, which is not an `object`; copy what it needs into a `let` first",
                body.span,
            );
        }
        self.borrow = borrow;
        if !connection && !is_stored {
            let fields = self.sym.replaced_by(body);
            for field in &fields {
                // It may run as soon as it is passed on.
                self.invalidate(&format!("field:{field}"), field, None);
            }
            self.closure_effects.extend(fields);
        }
        if let Some(stored) = f.stored {
            let Some(expected) = expected else { return Val::error() };
            let code = self.stored_code(&expected.sig, &f.captures, f.uses_this, plist, lines, guarded);
            let mut val = Val::new(code, expected.ty());
            if !stored.strong.is_empty() {
                self.kept.push((stored.at, stored.strong.clone()));
            }
            val.strong = stored.strong;
            return val;
        }
        let captures_nothing = !connection && !f.uses_outer && !f.uses_this;
        let captures = if connection {
            let mut list: Vec<String> = Vec::new();
            if f.uses_this && weak_handler && !self.ctx.self_checked && !self.in_stored_closure() {
                let name = self.ctx.self_ty.clone().unwrap_or_default();
                let class = self.use_type(&name);
                let from = self.this();
                list.push(format!("cute_self = cute::Checked<{class}>({from})"));
            } else if f.uses_this {
                // A closure around this one holds `self` under another name.
                list.push(self.captured_self());
            }
            list.extend(f.captures.into_iter().map(|(_, init)| init));
            list.join(", ")
        } else if captures_nothing && f.uses_closure {
            // It may outlive the closures around it that it uses, so it takes
            // copies of them.
            "=".into()
        } else {
            "&".into()
        };
        let arrow = match &ret {
            _ if connection => String::new(),
            Ty::Unit => String::new(),
            t if t.is_local_fn() => " -> auto".into(),
            t if expected.is_some() => format!(" -> {}", self.cpp_local(t)),
            t => format!(" -> {}", self.cpp(t)),
        };
        let code = format!("[{captures}]({}){arrow} {{\n{}\n}}", plist.join(", "), lines.join("\n"));
        let ty = match expected {
            Some(e) => e.ty(),
            None => Ty::LocalFn(FnSig {
                is_async: false,
                params: param_types,
                ret: Box::new(ret),
            }),
        };
        Val {
            captures_nothing,
            ..Val::new(code, ty)
        }
    }

    /// The capture a connection needs for `self`.
    fn captured_self(&self) -> String {
        if self.in_stored_closure() || self.ctx.self_checked {
            "cute_self".into()
        } else {
            "this".into()
        }
    }

    pub(super) fn in_stored_closure(&self) -> bool {
        self.scopes
            .iter()
            .any(|s| s.closure.as_ref().is_some_and(|f| f.stored.is_some()))
    }

    /// The statement that stops a coroutine whose objects are gone. Called
    /// while the parameters are still in scope.
    fn async_guards(&mut self, params: &[(Name, Option<TypeRef>)], types: &[Ty], frame: Option<&Frame>) -> Vec<String> {
        let mut watched = Vec::new();
        let object_self = self.self_is_qobject();
        if let Some(frame) = frame {
            if frame.uses_this && object_self {
                watched.push("cute_self.get()".to_string());
            }
            watched.extend(frame.watched.iter().cloned());
        }
        for ((name, _), ty) in params.iter().zip(types) {
            match ty.object() {
                _ if ty.is_owner() => {}
                Some(object) if self.sym.is_qobject(object) => watched.push(self.use_var(&name.text)),
                // A checked reference, which stops the program when used late.
                Some(object) if self.sym.is_plain(object) => {}
                None if !ty.holds_object() => {}
                _ => {
                    let message = format!(
                        "an `async fn` cannot borrow `{}`: it may be deleted while the function waits",
                        name.text
                    );
                    self.error(message, name.span);
                }
            }
        }
        if watched.is_empty() {
            return Vec::new();
        }
        vec![format!("const cute::Guard cute_guard{{{}}};", watched.join(", "))]
    }

    /// The C++ of a closure that holds what it captured.
    fn stored_code(
        &mut self,
        sig: &FnSig,
        captures: &[(String, String)],
        uses_self: bool,
        params: Vec<String>,
        body: Vec<String>,
        guards: Vec<String>,
    ) -> String {
        let mut names: Vec<String> = captures.iter().map(|(n, _)| n.clone()).collect();
        let mut inits: Vec<String> = captures.iter().map(|(n, init)| format!("{n} = {init}")).collect();
        let mut locked = None;
        if uses_self {
            let name = self.ctx.self_ty.clone().unwrap_or_default();
            let nested = self.in_stored_closure();
            match self.sym.types.get(&name).map(|t| t.kind) {
                Some(TypeKind::Class) => {
                    let from = if nested {
                        "std::weak_ptr(cute_self)".to_string()
                    } else {
                        format!("{}->weak_from_this()", self.this())
                    };
                    inits.insert(0, format!("cute_weak = {from}"));
                    locked = Some("auto cute_self = cute::alive(cute_weak);".to_string());
                    names.insert(0, "cute_self".into());
                }
                _ => {
                    let class = self.use_type(&name);
                    let from = if nested { "cute_self" } else { self.this() };
                    inits.insert(0, format!("cute_self = cute::Checked<{class}>({from})"));
                    names.insert(0, "cute_self".into());
                }
            }
        }
        let ret = match &*sig.ret {
            Ty::Unit => "void".to_string(),
            t => self.cpp_local(t),
        };
        let mut lines: Vec<String> = locked.into_iter().collect();
        let ret = if sig.is_async {
            let ret = format!("QCoro::Task<{ret}>");
            // A coroutine reads its captures through the closure, which may be
            // gone after it waited. Parameters are copied into its frame.
            let mut declared: Vec<String> = names.iter().map(|n| format!("[[maybe_unused]] auto {n}")).collect();
            declared.extend(params.iter().cloned());
            let mut passed = names.clone();
            passed.extend(params.iter().map(|p| {
                let name = p.rsplit([' ', '&']).next().unwrap_or_default();
                format!("std::move({name})")
            }));
            lines.push(format!("return []({}) -> {ret} {{", declared.join(", ")));
            lines.extend(guards);
            lines.extend(body);
            lines.push(format!("}}({});", passed.join(", ")));
            ret
        } else {
            lines.extend(body);
            ret
        };
        let signature = self.cpp_fn(sig);
        format!(
            "{signature}([{}]({}) -> {ret} {{\n{}\n}})",
            inits.join(", "),
            params.join(", "),
            lines.join("\n")
        )
    }

    /// How a stored closure holds the variable, whose type outside is `ty`.
    /// Returns the initialiser, the type inside, and whether it reads through
    /// `.data()` there. `None` when it cannot be captured; that is reported.
    pub(super) fn capture_stored(
        &mut self,
        var: &Var,
        ty: &Ty,
        weak: bool,
        is_async: bool,
        span: Span,
    ) -> Option<(String, Ty, bool)> {
        let name = &var.name;
        if ty.is_local_fn() {
            let message = if var.is_param {
                format!("`{name}` is only valid during this call; mark the parameter `@stored` to keep it")
            } else {
                format!(
                    "`{name}` refers to the variables around it, so it cannot be kept; give it a type: \
                     `let {name}: {ty} = ...`"
                )
            };
            self.error(message, span);
            return None;
        }
        if matches!(ty, Ty::Sink(_)) {
            let message = format!("a stored closure cannot capture `{name}`: a `Sink` is only passed down");
            self.error(message, span);
            return None;
        }
        if var.mutable {
            self.error(
                format!("closure captures `{name}`, which is a `var`; copy it into a `let` first"),
                span,
            );
            return None;
        }
        if self.sym.is_move_only(ty) {
            let message = format!("a stored closure cannot capture `{name}`: a `{ty}` cannot be copied");
            self.error(message, span);
            return None;
        }
        if matches!(ty, Ty::Task(_)) || matches!(ty, Ty::Result(..)) && ty.is_unique() {
            self.error(
                format!("a stored closure cannot capture `{name}`, which can only be used once"),
                span,
            );
            return None;
        }
        if let Some(object) = self.uncapturable(ty, is_async) {
            let message = if is_async {
                format!("an `async` closure cannot capture `{name}`: a `{object}` may be deleted while it waits")
            } else {
                format!("a stored closure cannot capture `{name}`: a `{object}` cannot be checked later")
            };
            self.error(message, span);
            return None;
        }
        let cname = var.cname.clone();
        let (inner, source) = match ty {
            Ty::Owned(inner) => ((**inner).clone(), format!("{cname}.get()")),
            t if t.owns_elements() => (t.view_of_owned().unwrap_or(Ty::Error), format!("{cname}.view()")),
            t => (t.clone(), cname.clone()),
        };
        let (object, nullable) = match &inner {
            Ty::Object(n) => (n.clone(), false),
            Ty::Optional(t) => match &**t {
                Ty::Object(n) => (n.clone(), true),
                _ => return Some((source, inner, weak)),
            },
            _ => return Some((source, inner, weak)),
        };
        let class = self.use_type(&object);
        let source = if self.sym.is_qobject(&object) {
            source
        } else {
            // It may have been created by Qt under another name.
            format!("cute::kept<{class}>({source})")
        };
        let kind = if nullable { "Weak" } else { "Checked" };
        // A `Weak` is read through `.data()`.
        let weak = weak || nullable;
        Some((format!("cute::{kind}<{class}>({source})"), inner, weak))
    }

    /// The object type in `ty` whose references nothing could check later.
    fn uncapturable(&self, ty: &Ty, is_async: bool) -> Option<String> {
        let of = |t: &Ty| self.uncapturable(t, is_async);
        match ty {
            Ty::Object(n) => {
                let checked = if self.sym.is_qobject(n) {
                    !self.sym.hides_qobjects(n)
                } else {
                    !is_async && !self.sym.hides_qobjects(n) && !self.sym.qt_creates(n)
                };
                (!checked).then(|| n.clone())
            }
            Ty::List(t) | Ty::Set(t) | Ty::Optional(t) | Ty::Owned(t) => of(t),
            Ty::Map(k, v) | Ty::Result(k, v) => of(k).or_else(|| of(v)),
            Ty::Class(_, args) => args.iter().find_map(of),
            _ => None,
        }
    }

    // ----- functions and methods as values -----

    /// `square`, `repo.save` or `self.refresh` as a value: the closure that
    /// calls it. `None` when `e` does not name a function or method.
    pub(super) fn function_value(&mut self, e: &Expr, want: Want) -> Option<Val> {
        let (methods, name, receiver): (Vec<Rc<Method>>, String, Option<(Expr, Ty)>) = match &e.kind {
            ExprKind::Ident(name, _) if !self.is_local(name) => {
                let owner = self.ctx.self_ty.clone();
                if owner.as_ref().is_some_and(|t| self.sym.field_of(t, name).is_some()) {
                    return None;
                }
                let own = owner.map(|t| self.sym.methods_of(&t, name)).unwrap_or_default();
                let found = if own.is_empty() {
                    self.sym.functions.get(name).cloned().into_iter().collect()
                } else {
                    own
                };
                (found, name.clone(), None)
            }
            ExprKind::Member {
                obj,
                name,
                optional: false,
            } => {
                if self.scope_path(obj).is_some() {
                    return None;
                }
                let ty = match obj.kind {
                    ExprKind::SelfExpr => Ty::Object(self.ctx.self_ty.clone()?),
                    _ => self.probe(obj),
                };
                let ty = ty.non_null().unwrap_or(ty);
                let ty = match ty {
                    Ty::Owned(t) => *t,
                    t => t,
                };
                let (class, _) = self.member_owner(&ty);
                let class = class?;
                if self.sym.field_of(&class, &name.text).is_some() {
                    return None;
                }
                (
                    self.sym.methods_of(&class, &name.text),
                    name.text.clone(),
                    Some(((**obj).clone(), ty)),
                )
            }
            _ => return None,
        };
        if methods.is_empty() {
            return None;
        }
        let map = match &receiver {
            Some((_, ty)) => self.member_owner(ty).1,
            None => Box::new(Ty::clone),
        };
        let mut candidates: Vec<(Rc<Method>, Vec<Ty>, Ty)> = methods
            .iter()
            .map(|m| {
                let params = m.params.iter().map(|p| as_stored(&map(&p.ty))).collect();
                (m.clone(), params, map(&result_of(m)))
            })
            .collect();
        for (method, params, ret) in &mut candidates {
            if !method.generics.is_empty() && !self.fix_types(method, &name, &want, params, ret, e.span) {
                return Some(Val::error());
            }
        }
        let wanted = want.clone();
        let (index, expected) = self.pick_function(&candidates, &name, want, e.span)?;
        let Some(index) = index else { return Some(Val::error()) };
        let (method, params, _) = &candidates[index];
        if let Some(job) = &mut self.job {
            let mark = crate::background::callee_mark(self.sym, method, &name);
            match e.kind {
                ExprKind::Ident(..) => job.mark_ident(e.span, mark),
                _ => job.mark_member(e.span, mark),
            }
        }
        if matches!(method.loan, Loan::HandsBack | Loan::HandsBackSelf | Loan::Moves) {
            let message = format!("`{name}` moves items, so it cannot be used as a value; call it in a closure");
            self.error(message, e.span);
        }
        if self.sym.starts_thread(method) {
            self.refuse_thread(e.span);
        }
        if let (true, Want::Elements(_)) = (method.is_async, &wanted) {
            return Some(self.fail(
                format!("`{name}` is `async`, so `map`, `filter` and `sorted` cannot call it"),
                e.span,
            ));
        }
        if method.is_test {
            return Some(self.fail(
                format!("`{name}` is a test helper; it cannot be used as a value"),
                e.span,
            ));
        }
        if params.iter().any(Ty::is_owner) {
            let message = format!("`{name}` cannot be used as a value: it takes an `owned` parameter");
            return Some(self.fail(message, e.span));
        }
        let is_async = method.is_async;
        let callee = match (receiver, &e.kind) {
            (Some((obj, _)), ExprKind::Member { name, .. }) if !is_path(&obj) => {
                // `make().run` calls `make` once, now.
                let obj = self.receiver_in_local(&obj)?;
                Expr {
                    span: e.span,
                    kind: ExprKind::Member {
                        obj: Box::new(obj),
                        name: name.clone(),
                        optional: false,
                    },
                }
            }
            _ => e.clone(),
        };
        let names: Vec<Name> = (0..params.len())
            .map(|i| Name {
                text: format!("cute_a{i}"),
                span: e.span,
            })
            .collect();
        let args = names
            .iter()
            .map(|n| Arg {
                name: None,
                value: Expr {
                    kind: ExprKind::Ident(n.text.clone(), Vec::new()),
                    span: e.span,
                },
            })
            .collect();
        let mut body = Expr {
            kind: ExprKind::Call(Box::new(callee), args),
            span: e.span,
        };
        if is_async {
            body = Expr {
                kind: ExprKind::Await(Box::new(body)),
                span: e.span,
            };
        }
        let types = params.clone();
        let params: Vec<(Name, Option<TypeRef>)> = names.into_iter().map(|n| (n, None)).collect();
        Some(match expected {
            Some(expected) => self.closure(&params, &body, None, None, Some(expected)),
            None => self.closure(&params, &body, Some(&types), None, None),
        })
    }

    /// Puts the type arguments of a generic function into `params` and `ret`,
    /// when the function type that is wanted says what all of them are. The
    /// call in the value then infers the same ones.
    fn fix_types(&mut self, f: &Method, name: &str, want: &Want, params: &mut [Ty], ret: &mut Ty, at: Span) -> bool {
        let (given, result) = match want {
            Want::Typed(expected) => (&expected.sig.params[..], Some(&*expected.sig.ret)),
            Want::Elements(types) | Want::Kept(types) => (*types, None),
            Want::Infer => {
                let message = format!("`{name}` is generic; write the type: `let f: fn(...) = {name}`");
                self.error(message, at);
                return false;
            }
        };
        let known = match type_arguments(params, ret, given, result) {
            // A different number of parameters is reported as a mismatch.
            _ if given.len() != params.len() => return true,
            known => known,
        };
        if let Some(open) = f.generics.iter().find(|g| !known.contains_key(&g.name)) {
            let message = format!(
                "the function type does not say what `{}` of `{name}` is; write a closure",
                open.name
            );
            self.error(message, at);
            return false;
        }
        for t in params.iter_mut() {
            *t = substitute(t, &known);
        }
        *ret = substitute(ret, &known);
        true
    }

    /// Which version of a function fits, and the type the value gets. The outer
    /// `None` is never returned for a name that is a function: a mismatch is
    /// reported and gives no index.
    #[allow(clippy::type_complexity)]
    fn pick_function(
        &mut self,
        candidates: &[(Rc<Method>, Vec<Ty>, Ty)],
        name: &str,
        want: Want,
        at: Span,
    ) -> Option<(Option<usize>, Option<Expected>)> {
        let own = |m: &Method, params: &[Ty], ret: &Ty| FnSig {
            is_async: m.is_async,
            params: params.to_vec(),
            ret: Box::new(ret.clone()),
        };
        match want {
            Want::Infer => {
                let [(m, params, ret)] = candidates else {
                    let message = format!("`{name}` has several versions; write the type: `let f: fn(...) = ...`");
                    self.error(message, at);
                    return Some((None, None));
                };
                let expected = Expected {
                    sig: own(m, params, ret),
                    local: false,
                };
                Some((Some(0), Some(expected)))
            }
            Want::Elements(types) => {
                let index = self.best_fit(candidates, types, None, name, at);
                Some((index, None))
            }
            Want::Kept(types) => {
                let index = self.best_fit(candidates, types, None, name, at);
                let expected = index.map(|i| {
                    let (m, params, ret) = &candidates[i];
                    Expected {
                        sig: own(m, params, ret),
                        local: false,
                    }
                });
                Some((index, expected))
            }
            Want::Typed(expected) => {
                let index = self.best_fit(candidates, &expected.sig.params, Some(&expected.sig), name, at);
                Some((index, Some(expected)))
            }
        }
    }

    fn best_fit(
        &mut self,
        candidates: &[(Rc<Method>, Vec<Ty>, Ty)],
        given: &[Ty],
        sig: Option<&FnSig>,
        name: &str,
        at: Span,
    ) -> Option<usize> {
        let fits: Vec<usize> = (0..candidates.len())
            .filter(|i| {
                let (m, params, ret) = &candidates[*i];
                let takes = params.len() == given.len()
                    && given.iter().zip(params).all(|(g, p)| self.cost(g, p, true).is_some());
                let gives = sig.is_none_or(|s| {
                    let waits = s.is_async || !m.is_async;
                    waits && (*s.ret == Ty::Unit || self.cost(ret, &s.ret, false).is_some())
                });
                takes && gives
            })
            .collect();
        // The one that converts least, as for a call.
        let cost = |i: &usize| -> u32 {
            let params = candidates[*i].1.iter();
            given
                .iter()
                .zip(params)
                .filter_map(|(g, p)| self.cost(g, p, true))
                .sum()
        };
        let least = fits.iter().map(cost).min();
        let best: Vec<usize> = fits.iter().copied().filter(|i| Some(cost(i)) == least).collect();
        match best.as_slice() {
            [one] => Some(*one),
            _ => {
                let wanted = match sig {
                    Some(s) => s.to_string(),
                    None => {
                        let list: Vec<String> = given.iter().map(Ty::to_string).collect();
                        format!("fn({})", list.join(", "))
                    }
                };
                let message = match (fits.len(), candidates) {
                    (0, [(m, params, ret)]) => {
                        let own = FnSig {
                            is_async: m.is_async,
                            params: params.clone(),
                            ret: Box::new(ret.clone()),
                        };
                        let defaults = m.params.iter().any(|p| p.optional);
                        let note = if defaults {
                            "; default arguments are not part of a function value"
                        } else {
                            ""
                        };
                        format!("`{name}` is a `{own}`, not a `{wanted}`{note}")
                    }
                    (0, _) => format!("no version of `{name}` is a `{wanted}`"),
                    _ => format!("several versions of `{name}` are a `{wanted}`; write a closure"),
                };
                self.error(message, at);
                None
            }
        }
    }

    /// Evaluates the receiver of a method value now and returns its name.
    fn receiver_in_local(&mut self, obj: &Expr) -> Option<Expr> {
        let val = self.expr(obj, None);
        let val = self.require_non_null(val, obj);
        if val.ty == Ty::Error {
            return None;
        }
        self.counter += 1;
        let name = Name {
            text: format!("cute_recv{}", self.counter),
            span: obj.span,
        };
        let ty = match &val.ty {
            Ty::Owned(t) if val.lvalue => (**t).clone(),
            t => t.clone(),
        };
        let val = self.coerce(val, &ty, obj.span);
        let cname = self.declare(&name, ty.clone(), false);
        self.declared_from(&val.borrow);
        let cpp = self.cpp_local(&ty);
        self.emit(format!("{cpp} {cname} = {};", val.code));
        Some(Expr {
            kind: ExprKind::Ident(name.text, Vec::new()),
            span: obj.span,
        })
    }

    // ----- calling -----

    pub(super) fn call_value(&mut self, val: Val, args: &[Arg], callee: &Expr) -> Val {
        self.acts.direct = true;
        // A job has only the function values that its own code made, and that
        // code is followed.
        self.mark_call(Mark::Safe);
        let val = self.require_non_null(val, callee);
        let (Ty::Fn(sig) | Ty::LocalFn(sig)) = val.ty.clone() else {
            if val.ty == Ty::Error {
                return val;
            }
            return self.fail(format!("`{}` is not a function", expr_text(callee)), callee.span);
        };
        if self.deps.is_some() {
            return self.fail(
                "a binding cannot call a function value: it would not notice a change of what it reads",
                callee.span,
            );
        }
        let kept = matches!(val.ty, Ty::Fn(_));
        let is_param = matches!(&callee.kind, ExprKind::Ident(n, _) if self.var_mut(n).is_some_and(|v| v.is_param));
        let FnSig { is_async, params, ret } = sig;
        let infos: Vec<ParamInfo> = params
            .into_iter()
            .map(|ty| ParamInfo {
                name: String::new(),
                ty,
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
        let what = expr_text(callee);
        let mut val = val;
        // The arguments may replace the field that the value is read from.
        if args.iter().any(|a| may_have_effects(&a.value)) {
            self.spill(&mut val);
        }
        self.effects += 1;
        let Some(vals) = self.arguments(&infos, args, &what, false, callee.span) else {
            return Val::error();
        };
        self.may_take(&self.borrow.clone());
        if !kept {
            self.after_closures(callee.span);
        }
        if kept || is_param {
            let fields = self.sym.value_effects.clone();
            self.replace_fields(&fields, &what, callee.span);
        }
        let code = format!("{}({})", val.op(), join_codes(&vals));
        if is_async {
            self.uses_async = true;
            return Val::new(code, Ty::Task(ret));
        }
        let code = self.element(code, &ret);
        self.read(Val::new(code, *ret))
    }
}

impl Lowerer<'_> {
    /// `signal.connect(f)` with a function value. The connection gets a copy.
    pub(super) fn connect_value(&mut self, sender: &str, signal: &Rc<Signal>, arg: &Expr, span: Span) -> Val {
        let types: Vec<Ty> = signal.params.iter().map(|p| p.ty.clone()).collect();
        let val = match self.function_value_taking(arg, &types) {
            Some(val) => val,
            None => self.expr(arg, None),
        };
        if val.ty == Ty::Error {
            return val;
        }
        let val = self.require_non_null(val, arg);
        let (Ty::Fn(sig) | Ty::LocalFn(sig)) = val.ty.clone() else {
            return self.fail(
                format!("`connect` takes a closure or a function, found `{}`", val.ty),
                arg.span,
            );
        };
        // A connection outlives the call that makes it.
        let val = self.coerce(val, &Ty::Fn(sig.clone()), arg.span);
        if val.ty == Ty::Error {
            return val;
        }
        let takes = sig.params.len() <= types.len()
            && types
                .iter()
                .zip(&sig.params)
                .all(|(given, p)| self.cost(given, p, true).is_some());
        if !takes || sig.is_async || matches!(*sig.ret, Ty::Result(..)) {
            let list: Vec<String> = types.iter().map(Ty::to_string).collect();
            let message = format!(
                "`{}` sends ({}), so it cannot call a `{sig}`",
                signal.name,
                list.join(", ")
            );
            return self.fail(message, arg.span);
        }
        let own_destroyed = signal.name == "destroyed" && matches!(sender, "this" | SELF | "cute_self.get()");
        if own_destroyed && self.is_object_method() {
            self.error("`destroyed` is emitted after the fields are gone; use `deinit`", span);
        }
        let interface = self.sym.is_interface(&signal.owner);
        let (receiver, links) = if self.self_is_qobject() {
            let this = self.this();
            (this.to_string(), Some(format!("{this}->cute_links")))
        } else if interface {
            (format!("{sender}->cute_object()"), None)
        } else {
            (sender.to_string(), None)
        };
        let raw = self.raw_signal(signal);
        let mut params = Vec::new();
        let mut passed = Vec::new();
        for (i, (ty, want)) in types.iter().zip(&sig.params).enumerate() {
            let name = format!("cute_a{i}");
            let declared = if raw { self.cpp_raw(ty) } else { self.cpp(ty) };
            params.push(format!("{declared} {name}"));
            let value = if raw { self.checked_from_qt(name, ty) } else { name };
            let given = Val::new(value, ty.clone());
            passed.push(self.coerce(given, want, arg.span).code);
        }
        let held = self.fresh();
        let call = format!("static_cast<void>({held}({}));", passed.join(", "));
        // What a `std::function` is given is taken in full, used or not.
        if interface {
            for ty in types.iter().skip(sig.params.len()) {
                params.push(self.cpp(ty));
            }
        }
        let lambda = format!("[{held} = {}]({}) {{ {call} }}", val.code, params.join(", "));
        let connect = if interface {
            format!("{sender}->cute_on_{}({receiver}, {lambda})", signal.name)
        } else {
            let class = self.use_type(&signal.owner);
            let reference = self.signal_ref(&signal.owner, &signal.name, &class);
            let sender = self.watched_sender(sender, signal, &reference);
            let connect = self.connect_function(signal);
            format!("{connect}({sender}, {reference}, {receiver}, {lambda})")
        };
        let code = match links {
            Some(links) => format!("{links}.add({connect})"),
            None => connect,
        };
        Val::new(code, Ty::Struct("Connection".into()))
    }

    /// A function or method name that takes at most what a signal sends.
    fn function_value_taking(&mut self, e: &Expr, sent: &[Ty]) -> Option<Val> {
        for n in (0..=sent.len()).rev() {
            let before = self.checkpoint();
            let (lines, val) = self.capture(|s| s.function_value(e, Want::Kept(&sent[..n])));
            match val {
                Some(val) if val.ty != Ty::Error => {
                    self.buf.extend(lines);
                    return Some(val);
                }
                None => return None,
                // Another number of parameters may fit.
                Some(val) if n == 0 => {
                    self.buf.extend(lines);
                    return Some(val);
                }
                Some(_) => self.roll_back(before),
            }
        }
        None
    }
}
