//! Methods that change a value where it is kept: a list element, a map entry,
//! a field.
//!
//! Such a method is handed a reference to that storage. If it can reach the
//! list, map or object that holds the storage, it can free it under itself,
//! so it then works on a copy, which is written back to the same place when it
//! returns. Which methods can is known only when every body of the module is
//! lowered, so both forms are written and `deletes::choose` picks one.

use super::*;

const TEMPORARY_COPY: &str = "this changes a temporary copy; keep it in a `var` first";

/// The types of Qt that are passed like values but change what they stand for.
const HANDLES: [&str; 5] = ["QTextCursor", "QTextBlock", "QSqlDatabase", "QSqlQuery", "QPainter"];

/// The name under which `deletes::choose` finds what a method of `ty` does.
fn method_key(ty: &Ty, method: &str) -> String {
    match ty {
        Ty::Struct(n) => format!("{n}.{method}"),
        _ => method.to_string(),
    }
}

impl<'a> Lowerer<'a> {
    /// The local value that the storage named by `e` is part of: `self` of a
    /// struct, a variable or a parameter. `None` if the path goes through a
    /// reference, or starts at something that is not a place.
    pub(super) fn local_root(&mut self, e: &Expr) -> Option<String> {
        let in_struct = matches!(
            self.ctx.self_ty.as_ref().and_then(|t| self.sym.types.get(t)),
            Some(t) if t.kind == TypeKind::Struct
        );
        match &e.kind {
            ExprKind::Ident(name, _) if self.is_local(name) => Some(name.clone()),
            ExprKind::Ident(..) | ExprKind::SelfExpr if in_struct => Some("self".into()),
            ExprKind::Member { obj, .. } => {
                if matches!(obj.kind, ExprKind::SelfExpr) {
                    return in_struct.then(|| "self".into());
                }
                let ty = self.probe(obj);
                match ty.non_null().unwrap_or(ty) {
                    Ty::Struct(_) => self.local_root(obj),
                    _ => None,
                }
            }
            ExprKind::Index(obj, _) => {
                let ty = self.probe(obj);
                match ty.non_null().unwrap_or(ty) {
                    Ty::List(_) | Ty::Map(..) => self.local_root(obj),
                    _ => None,
                }
            }
            ExprKind::Force(inner) => self.local_root(inner),
            _ => None,
        }
    }

    /// Whether the storage named by `e` stays where it is while `method` runs
    /// on it, whatever the method does: only the caller can reach it.
    fn stays_put(&mut self, e: &Expr, params_take_closures: bool, args: &[Arg]) -> bool {
        if !is_place(e) {
            return true;
        }
        let Some(root) = self.local_root(e) else {
            return false;
        };
        // A closure can reach any local of its surroundings, and an argument
        // that reads the root shares its buffers.
        let mut mentioned = false;
        for a in args {
            walk_expr(&a.value, &mut |node| {
                if let Node::Expr(n) = node {
                    mentioned |= match &n.kind {
                        ExprKind::Ident(name, _) => *name == root,
                        ExprKind::SelfExpr => root == "self",
                        ExprKind::Closure(..) => true,
                        _ => false,
                    };
                }
            });
        }
        // A closure that outlives the statement holds its own captures, which
        // a second call of it reaches again.
        let declared = (0..self.scopes.len())
            .rev()
            .find(|d| self.scopes[*d].vars.iter().any(|v| v.name == root));
        let captured = declared.is_some_and(|d| {
            self.scopes[d + 1..]
                .iter()
                .any(|s| s.closure.as_ref().is_some_and(|f| f.stored.is_some()))
        });
        !mentioned && !params_take_closures && !captured
    }

    fn takes_closures(&self, ty: &Ty, method: &str) -> bool {
        let class = self.member_owner(ty).0.unwrap_or_default();
        let methods = self.sym.methods_of(&class, method);
        methods
            .iter()
            .any(|m| m.params.iter().any(|p| p.ty.signature().is_some()))
    }

    fn is_own_value(&self, ty: &Ty) -> bool {
        match ty {
            Ty::Struct(n) => self.sym.types.get(n).is_some_and(|t| !t.is_extern),
            _ => false,
        }
    }

    /// Calls a method that changes the value at `code`, the storage that `obj`
    /// names. `after` writes a property back, and then `code` is a local.
    fn call_changing(
        &mut self,
        (code, ty): (String, Ty),
        copied: bool,
        obj: &Expr,
        name: &Name,
        args: &[Arg],
        span: Span,
    ) -> Val {
        let key = method_key(&ty, &name.text);
        // Only a method of a struct of the program runs Cute code on it.
        let takes = self.takes_closures(&ty, &name.text);
        let guard = !copied && self.is_own_value(&ty) && !self.stays_put(obj, takes, args);
        let target = match guard {
            true => format!("{}_", self.fresh()),
            false => code.clone(),
        };
        // The arguments run before the value is reached, which they may
        // delete along with its owner.
        self.hold_args = args.iter().any(|a| may_have_effects(&a.value));
        let mut result = self.method_call(Val::place(target.clone(), ty), obj, name, args, span);
        self.hold_args = false;
        if guard && result.ty != Ty::Error {
            let on_copy = format!(
                "cute::on_copy([&]() -> auto & {{ return {code}; }}, [&](auto &{target}) {{ return {}; }})",
                result.code
            );
            let in_place = result.code.replace(&target, &code);
            result.code = crate::deletes::choice(&key, &on_copy, &in_place);
            result.atom = true;
        }
        result
    }

    /// `obj.name(args)` where the method changes the value that `obj` names.
    pub(super) fn change_value(&mut self, obj: &Expr, name: &Name, args: &[Arg], span: Span) -> Val {
        let held = std::mem::replace(&mut self.hold_index, true);
        // Only a method of a struct of the program can give the object on the
        // way another name while it runs on the value.
        let own = self.probe(obj);
        let own = self.is_own_value(&own);
        let held_object = std::mem::replace(&mut self.hold_object, own);
        let place = self.place(obj);
        self.hold_index = held;
        self.hold_object = held_object;
        let Some((code, ty, after)) = place else {
            return Val::error();
        };
        let kind = ty.clone();
        let result = self.call_changing((code, ty), !after.is_empty(), obj, name, args, span);
        if !is_place(obj) && self.change_is_lost(&result.ty, &kind, &name.text, span) {
            return self.fail(TEMPORARY_COPY, obj.span);
        }
        if after.is_empty() || result.ty == Ty::Error {
            return result;
        }
        // Write the changed copy back through the property setter.
        let result = if result.ty == Ty::Unit {
            self.emit(format!("{};", result.code));
            Val::new("", Ty::Unit)
        } else {
            let tmp = self.fresh();
            self.emit(format!("auto {tmp} = {};", result.code));
            Val::new(tmp, result.ty)
        };
        self.buf.extend(after);
        result
    }

    /// Whether a change to a temporary of type `ty`, by a call at `span` that
    /// gives `result`, is all the call did. Qt's values are copies too, but a
    /// few stand for something else, so only their setters are sure to be lost.
    fn change_is_lost(&self, result: &Ty, ty: &Ty, method: &str, span: Span) -> bool {
        let unused = *result == Ty::Unit || self.discarded == Some(span);
        if !matches!(ty, Ty::Struct(_)) || self.is_own_value(ty) {
            return unused;
        }
        let handle = matches!(ty, Ty::Struct(n) if HANDLES.contains(&n.as_str()));
        let setter = method
            .strip_prefix("set")
            .is_some_and(|rest| rest.starts_with(char::is_uppercase));
        setter && unused && !handle
    }

    /// Whether the value that `e` names is in a temporary, so that changing it
    /// changes nothing anyone sees.
    fn in_temporary(&mut self, e: &Expr) -> bool {
        match &e.kind {
            ExprKind::Ident(..) | ExprKind::SelfExpr => false,
            ExprKind::Member { obj, .. } => {
                let ty = self.probe(obj);
                matches!(ty.non_null().unwrap_or(ty), Ty::Struct(_)) && self.in_temporary(obj)
            }
            ExprKind::Index(obj, _) => self.in_temporary(obj),
            ExprKind::Force(inner) => self.in_temporary(inner),
            _ => true,
        }
    }

    /// Like `place`, for the receiver of `?.`: emits an `if` for every step
    /// that may find nothing, counted in `opens`.
    fn found_place(&mut self, e: &Expr, opens: &mut usize) -> Option<(String, Ty, Vec<String>)> {
        let found = match &e.kind {
            ExprKind::Index(obj, key) => {
                let ty = self.probe(obj);
                match ty.non_null().unwrap_or(ty) {
                    Ty::Map(k, v) => {
                        let (map, _, after) = self.found_place(obj, opens)?;
                        let key = self.target_index(key, &k);
                        self.emit(format!("if ({map}.contains({})) {{", key.code));
                        *opens += 1;
                        let what = self.null_message(e, e.span);
                        (format!("cute::entry({map}, {}, {what})", key.code), *v, after)
                    }
                    Ty::List(t) => {
                        let (list, _, after) = self.found_place(obj, opens)?;
                        let index = self.target_index(key, &Ty::Int);
                        (format!("cute::item({list}, {})", index.code), *t, after)
                    }
                    _ => self.place(e)?,
                }
            }
            ExprKind::Member { obj, name, optional } => {
                let ty = self.probe(obj);
                // Only `?.` may skip a value that is null.
                if !optional && ty.non_null().is_some() {
                    self.receiver_non_null(Val::new("", ty.clone()), obj);
                }
                let ty = ty.non_null().unwrap_or(ty);
                if let Ty::Struct(n) = &ty {
                    let Some(field) = self.sym.field_of(n, &name.text) else {
                        return self.place(e);
                    };
                    self.mark_field(n, e.span, false);
                    self.check_private(field.is_private, &field.owner, &name.text, name.span);
                    let (code, _, after) = self.found_place(obj, opens)?;
                    (format!("{code}.{}", field.getter), field.ty.clone(), after)
                } else if matches!(obj.kind, ExprKind::SelfExpr) || ty == Ty::Error {
                    self.place(e)?
                } else {
                    let mut recv = self.expr(obj, None);
                    if recv.ty == Ty::Error {
                        return None;
                    }
                    let nullable = recv.ty.non_null();
                    // The same object when the change is written back.
                    self.hold(&mut recv, obj);
                    if let Some(inner) = nullable {
                        if *optional {
                            self.emit(format!("if ({}) {{", recv.code));
                            *opens += 1;
                        }
                        recv.ty = inner;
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
                    self.mark_field(&field.owner, e.span, false);
                    match self.field_target(recv.dot(), field, name.span, false)? {
                        Target::Place { code, ty, after } => (code, ty, after),
                        Target::Prop { recv, field } => self.property_copy(recv, &field),
                        Target::Element { .. } => return None,
                    }
                }
            }
            _ => self.place(e)?,
        };
        let (code, ty, after) = found;
        let Some(inner) = ty.non_null() else {
            return Some((code, ty, after));
        };
        self.emit(format!("if ({code}) {{"));
        *opens += 1;
        let what = self.null_message(e, e.span);
        Some((format!("cute::unwrap({code}, {what})"), inner, after))
    }

    /// `obj?.name(args)` where the method changes the value that `obj` names.
    pub(super) fn optional_change(&mut self, obj: &Expr, name: &Name, args: &[Arg], span: Span) -> Val {
        let temporary = self.in_temporary(obj);
        let mut opens = 0;
        let (lines, done) = self.capture(|s| {
            let held = std::mem::replace(&mut s.hold_index, true);
            let place = s.found_place(obj, &mut opens);
            s.hold_index = held;
            let (code, ty, after) = place?;
            let kind = ty.clone();
            let result = s.call_changing((code, ty), !after.is_empty(), obj, name, args, span);
            if temporary && s.change_is_lost(&result.ty, &kind, &name.text, span) {
                return Some((s.fail(TEMPORARY_COPY, obj.span), after));
            }
            Some((result, after))
        });
        let Some((result, after)) = done else {
            return Val::error();
        };
        if result.ty == Ty::Error {
            return result;
        }
        let close = std::iter::repeat_n("}".to_string(), opens);
        if result.ty == Ty::Unit {
            self.buf.extend(lines);
            self.emit(format!("{};", result.code));
            self.buf.extend(after);
            self.buf.extend(close);
            return Val::new("", Ty::Unit);
        }
        let ty = match &result.ty {
            Ty::Owned(t) => Ty::Owned(Box::new(t.clone().optional())),
            t => t.clone().optional(),
        };
        let out = self.fresh();
        let cpp = self.cpp(&ty);
        self.emit(format!("{cpp} {out}{{}};"));
        self.buf.extend(lines);
        self.emit(format!("{out} = {};", result.code));
        self.buf.extend(after);
        self.buf.extend(close);
        Val::new(out, ty)
    }

    /// Whether letting go of a value of this type can run a `deinit`: it
    /// holds, somewhere, the last reference to a class instance.
    pub(super) fn drop_runs_code(&self, ty: &Ty, seen: &mut HashSet<String>) -> bool {
        match ty {
            Ty::Class(..) | Ty::Interface(_) | Ty::Fn(_) | Ty::Param(_) | Ty::Owned(_) => true,
            Ty::List(t) | Ty::Set(t) | Ty::Optional(t) => self.drop_runs_code(t, seen),
            Ty::Map(a, b) | Ty::Result(a, b) => self.drop_runs_code(a, seen) || self.drop_runs_code(b, seen),
            Ty::Struct(name) => {
                let own = self.sym.types.get(name).filter(|t| !t.is_extern);
                seen.insert(name.clone())
                    && own.is_some_and(|t| t.fields.iter().any(|f| self.drop_runs_code(&f.ty, seen)))
            }
            Ty::Enum(name) => {
                let own = self.sym.enums.get(name).filter(|e| !e.is_extern);
                let mut fields = own.into_iter().flat_map(|e| &e.cases).flat_map(|c| &c.fields);
                seen.insert(name.clone()) && fields.any(|(_, t)| self.drop_runs_code(t, seen))
            }
            _ => false,
        }
    }

    /// The value a `const` method of a struct works on. The method may change
    /// what holds it, and must go on seeing the value it was called on.
    pub(super) fn own_receiver(
        &mut self,
        recv: &Val,
        obj: &Expr,
        name: &str,
        args: &[Arg],
        methods: &[Rc<Method>],
    ) -> Val {
        let mut out = recv.clone();
        let reads = methods.iter().all(|m| !m.is_extern && m.is_const && !m.is_static);
        if !reads || !self.is_own_value(&recv.ty) || self.is_fixed(recv) {
            return out;
        }
        let takes = self.takes_closures(&recv.ty, name);
        if !self.stays_put(obj, takes, args) {
            let copy = format!("cute::value_of({})", recv.code);
            out.code = crate::deletes::choice(&method_key(&recv.ty, name), &copy, &recv.code);
            out.atom = true;
        }
        out
    }
}
