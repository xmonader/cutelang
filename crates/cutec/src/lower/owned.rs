//! Lists and maps that own their objects, `[owned T]` and `[K: owned T]`, and
//! the ones whose elements are children, `[child T]` and `[K: child T]`.
//!
//! An owned list is the only owner of its elements: what goes in moves there,
//! and everything read out of it is borrowed, except what a removing call
//! hands back. Reading it goes through a borrowed view, so the rules for `[T]`
//! apply; the calls that change it are checked here.

use super::*;
use crate::borrow::Owner;

/// Holds a call of `append`, as in `if c { xs.append(a) .. }`.
fn appends_inside(e: &Expr) -> bool {
    let mut found = false;
    walk_expr(e, &mut |node| {
        if let Node::Expr(e) = node {
            if let ExprKind::Call(callee, _) = &e.kind {
                found |= matches!(&callee.kind, ExprKind::Member { name, .. } if name.text == "append");
            }
        }
    });
    found
}

/// A literal of new objects whose type nobody wrote.
pub(super) const UNTYPED_LIST: &str =
    "a list cannot own objects here; write its type, as in `[owned T]`, or give them a parent";

/// The methods that only read, and work the same on a borrowed view.
pub(super) fn reads(method: &str) -> bool {
    matches!(
        method,
        "size"
            | "length"
            | "count"
            | "isEmpty"
            | "contains"
            | "indexOf"
            | "lastIndexOf"
            | "startsWith"
            | "endsWith"
            | "mid"
            | "at"
            | "first"
            | "last"
            | "reversed"
            | "value"
            | "keys"
            | "values"
            | "map"
            | "filter"
            | "sorted"
    )
}

/// The calls that change a list or map.
fn changes(method: &str) -> bool {
    removes(method)
        || matches!(
            method,
            "append" | "prepend" | "insert" | "removeAll" | "move" | "swapItemsAt" | "sort" | "reserve"
        )
}

/// The calls that take an element out of an owned list or map.
fn removes(method: &str) -> bool {
    matches!(
        method,
        "takeAt"
            | "takeFirst"
            | "takeLast"
            | "takeAll"
            | "removeFirst"
            | "removeLast"
            | "take"
            | "remove"
            | "removeAt"
            | "removeOne"
            | "removeIf"
            | "removeLater"
            | "replace"
            | "clear"
    )
}

/// Why `method` cannot be called on an owned list or map of type `ty`.
pub(super) fn unknown_change(ty: &Ty, method: &str) -> String {
    match method {
        "removeAll" => "an owned list holds an object once; use `removeOne`".into(),
        _ => format!("`{ty}` has no method `{method}`"),
    }
}

/// How a reference that a removing call may have ended is recorded.
fn stale_by_removal(list: &str, method: &str) -> String {
    format!("\u{1}{list}\u{1}{method}")
}

/// The list and method of `stale_by_removal`.
pub(super) fn removal(stale: &str) -> Option<(&str, &str)> {
    stale.strip_prefix('\u{1}')?.split_once('\u{1}')
}

/// Which argument of a call is which.
struct Call<'e> {
    args: Vec<&'e Expr>,
}

impl<'e> Call<'e> {
    fn new(args: &'e [Arg]) -> Call<'e> {
        Call {
            args: args.iter().map(|a| &a.value).collect(),
        }
    }
}

impl Lowerer<'_> {
    /// `return` from a method whose caller takes the objects: the list gives
    /// them up, to QML or to the Cute caller's new list.
    pub(super) fn release_list(&mut self, code: &str, ty: &Ty) {
        let cpp = self.cpp(ty);
        let mut out = format!("{cpp}({code}).release_all()");
        if self.ctx.raw_ret {
            let view = ty.view_of_owned().unwrap_or(Ty::Error);
            out = self.plain_for_qt(out, &view);
        }
        if self.ctx.gives_ret && self.ctx.raw_ret {
            self.uses_qml_runtime = true;
            out = format!("cute::give_all({out})");
        }
        let word = if self.ctx.is_async { "co_return" } else { "return" };
        self.emit(format!("{word} {out};"));
    }

    /// Notes that the variable `tmp` holds a new value, which goes at the end
    /// of the statement when it is or contains an object.
    pub(super) fn keep(&mut self, tmp: &str, ty: &Ty) {
        let whole = ty.non_null();
        let whole = whole.as_ref().unwrap_or(ty);
        if whole.is_owner() || whole.owns_elements() || matches!(whole, Ty::Class(..) | Ty::Owned(_)) {
            self.temporaries.push(tmp.to_string());
        }
    }

    /// Puts an owned list that nothing names into a variable. What is read
    /// from it may be used by later statements, such as the test of `?.`.
    pub(super) fn keep_temporary(&mut self, mut val: Val) -> Val {
        if !val.lvalue {
            let tmp = self.fresh();
            self.emit(format!("auto {tmp} = {};", val.code));
            self.keep(&tmp, &val.ty);
            val.code = tmp;
            val.atom = true;
            val.borrow.add(&Borrow::temporary());
        }
        val
    }

    /// The arguments of a call are read left to right, which C++ does not
    /// promise. When one of them moves a list or an object away, the others
    /// are read into variables first.
    pub(super) fn read_before_moves(&mut self, params: &[ParamInfo], mut vals: Vec<Val>, slots: &[usize]) -> Vec<Val> {
        let moves = |val: &Val, param: &ParamInfo| {
            val.lvalue && (val.ty.is_owner() && (param.ty.is_unique() || param.transfer))
        };
        let moved: Vec<bool> = vals.iter().zip(slots).map(|(v, s)| moves(v, &params[*s])).collect();
        if moved.contains(&true) && vals.len() > 1 {
            for (val, moved) in vals.iter_mut().zip(moved) {
                if !moved {
                    self.spill(val);
                }
            }
        }
        vals
    }

    /// Reads an owned list or map as the borrowed `[T]` or `[K: T]` that `to`
    /// says, which does not live longer than the owner.
    pub(super) fn borrowed_view(&mut self, val: Val, to: &Ty) -> Val {
        let view = val.ty.view_of_owned().unwrap_or(Ty::Error);
        let mut code = format!("{}.view()", val.op());
        let mut borrow = val.borrow.clone();
        if !val.lvalue {
            borrow.add(&Borrow::temporary());
        }
        if *to != view {
            // `[owned T]` read as `[weak T?]`.
            let cpp = self.cpp(to);
            code = format!("cute::cast<{cpp}>({code})");
        }
        let mut out = Val::new(code, to.clone());
        out.borrow = borrow.clone();
        self.borrow.add(&borrow);
        out
    }

    /// Reports moving what cannot be moved.
    pub(super) fn cannot_move(&mut self, val: &Val, ty: &Ty, span: Span) -> bool {
        if ty.owns_elements() {
            if let Some(field) = &val.field {
                let what = if matches!(ty, Ty::Map(..)) {
                    "move them one by one with `take(key)`"
                } else {
                    "move them with `takeAll()`"
                };
                self.error(
                    format!("`{}` owns its objects and cannot be copied; {what}", field.name),
                    span,
                );
                return true;
            }
        }
        let place = if val.root.is_empty() { &val.code } else { &val.root };
        let vars = self.scopes.iter().flat_map(|s| &s.vars);
        let given = vars
            .into_iter()
            .find(|v| v.cname == *place)
            .and_then(|v| Some((v.name.clone(), v.state.given.clone()?, v.state.kept)));
        if let Some((name, list, always)) = given {
            self.error(already_given(&name, &list, always), span);
            return true;
        }
        false
    }

    /// The field behind `e` when it is a `[child T]` list or map, and whether
    /// it is one of `self`.
    fn child_field(&mut self, e: &Expr) -> Option<(Rc<Field>, bool)> {
        if let Some(field) = self.own_field(e) {
            return field.child_elements.then_some((field, true));
        }
        let ExprKind::Member { obj, name, .. } = &e.kind else {
            return None;
        };
        if self.scope_path(obj).is_some() {
            return None;
        }
        let ty = self.probe(obj);
        let class = self.member_owner(ty.non_null().as_ref().unwrap_or(&ty)).0?;
        let field = self.sym.field_of(&class, &name.text)?;
        field.child_elements.then_some((field, false))
    }

    /// A call that changes an owned or child collection. `None` for every other
    /// call, which the usual rules cover.
    pub(super) fn collection_change(&mut self, obj: &Expr, name: &Name, args: &[Arg], span: Span) -> Option<Val> {
        // What a call returns is a new value, which nothing else sees change.
        // Looking at its type lowers it, which for a chain of calls would take
        // time that doubles with every link.
        if !changes(&name.text) || matches!(obj.kind, ExprKind::Call(..)) || self.scope_path(obj).is_some() {
            return None;
        }
        let child = self.child_field(obj);
        let ty = self.probe(obj);
        if ty.owns_elements() {
            return Some(self.owned_change(obj, &ty, name, args, span));
        }
        let (field, own) = child?;
        match name.text.as_str() {
            "append" | "prepend" | "insert" | "replace" => {
                Some(self.add_child(obj, &field, own, &ty, name, args, span))
            }
            "removeLater" => Some(self.remove_child_later(obj, name, args, span)),
            "takeAll" => Some(self.fail(
                "`takeAll` moves objects to a new owner; the objects of a `child` list belong to their parent",
                name.span,
            )),
            _ => None,
        }
    }

    /// Changing a list that was moved away is a use of it like any other.
    pub(super) fn moved_away(&mut self, obj: &Expr) -> bool {
        let ExprKind::Ident(name, _) = &obj.kind else {
            return false;
        };
        let moved = self.var_mut(name).is_some_and(|v| v.state.moved);
        if moved {
            self.lookup(name, obj.span);
        }
        moved
    }

    /// The list or map that `obj` names, to be changed in place.
    fn changed_place(&mut self, obj: &Expr) -> Option<String> {
        if self.moved_away(obj) {
            return None;
        }
        let (code, _, after) = self.place(obj)?;
        debug_assert!(after.is_empty(), "an owned list is not a property");
        Some(code)
    }

    fn arguments_of<'e>(&mut self, what: &str, args: &'e [Arg], wanted: usize, span: Span) -> Option<Call<'e>> {
        if args.len() != wanted || args.iter().any(|a| a.name.is_some()) {
            let plural = if wanted == 1 { "" } else { "s" };
            self.error(format!("`{what}` takes {wanted} argument{plural}"), span);
            return None;
        }
        Some(Call::new(args))
    }

    /// Lowers arguments left to right. One that runs code is stored before the
    /// receiver is read, which C++ would do first.
    fn values_of(&mut self, items: &[&Expr], mut lower: impl FnMut(&mut Self, usize, &Expr) -> Val) -> Vec<Val> {
        let at = items.first().map_or_else(
            || Span {
                file: 0,
                start: 0,
                end: 0,
            },
            |e| e.span,
        );
        let effects = self.effects;
        let mut vals = self.sequence(items, at, |s, i, e| lower(s, i, e));
        if self.effects != effects {
            for val in &mut vals {
                self.spill(val);
            }
        }
        vals
    }

    fn owned_change(&mut self, obj: &Expr, ty: &Ty, name: &Name, args: &[Arg], span: Span) -> Val {
        let class = ty.owned_class().unwrap_or_default().to_string();
        let element = Ty::Owned(Box::new(Ty::Object(class.clone())));
        let nullable = Ty::Owned(Box::new(Ty::Object(class.clone()).optional()));
        let is_map = matches!(ty, Ty::Map(..));
        let list = expr_text(obj).trim_start_matches("self.").to_string();
        let depth = self.anchor(obj).depth();
        let method = name.text.as_str();
        let known = if is_map {
            matches!(method, "insert" | "take" | "remove" | "clear")
        } else {
            matches!(
                method,
                "append"
                    | "prepend"
                    | "insert"
                    | "takeAt"
                    | "takeFirst"
                    | "takeLast"
                    | "takeAll"
                    | "removeFirst"
                    | "removeLast"
                    | "removeAt"
                    | "removeOne"
                    | "removeIf"
                    | "removeLater"
                    | "replace"
                    | "move"
                    | "swapItemsAt"
                    | "sort"
                    | "clear"
                    | "reserve"
            )
        };
        if !known {
            return self.fail(unknown_change(ty, method), name.span);
        }
        if method == "removeLater" && !self.sym.is_qobject(&class) {
            return self.fail(
                format!("`removeLater` needs a QObject, and `{class}` is not one; use `removeAt`"),
                name.span,
            );
        }
        self.effects += 1;
        self.acts.direct = true;
        self.use_type(&class);
        let key = match ty {
            Ty::Map(k, _) => (**k).clone(),
            _ => Ty::Int,
        };
        let done = |code: String, ty: Ty| Val::new(code, ty);
        let val = match method {
            "append" if args.len() == 1 && self.is_owned_list(&args[0].value) => {
                let want = Ty::List(Box::new(element.clone()));
                let vals = self.values_of(&[&args[0].value], |s, _, e| s.expr_as(e, &want));
                let Some(code) = self.changed_place(obj) else {
                    return Val::error();
                };
                done(format!("{code}.append({})", vals[0].code), Ty::Unit)
            }
            "append" | "prepend" => {
                let Some(call) = self.arguments_of(method, args, 1, span) else {
                    return Val::error();
                };
                let vals = self.values_of(&call.args, |s, _, e| s.owned_argument(e, &class, &list, depth));
                let Some(code) = self.changed_place(obj) else {
                    return Val::error();
                };
                done(format!("{code}.{method}({})", vals[0].code), Ty::Unit)
            }
            "insert" | "replace" => {
                let Some(call) = self.arguments_of(method, args, 2, span) else {
                    return Val::error();
                };
                let vals = self.values_of(&call.args, |s, i, e| match i {
                    0 => s.expr_as(e, &key),
                    _ => s.owned_argument(e, &class, &list, depth),
                });
                let Some(code) = self.changed_place(obj) else {
                    return Val::error();
                };
                let call = format!("{code}.{method}({}, {})", vals[0].code, vals[1].code);
                done(call, if method == "replace" { element } else { Ty::Unit })
            }
            "takeFirst" | "takeLast" | "takeAll" | "removeFirst" | "removeLast" | "clear" => {
                if self.arguments_of(method, args, 0, span).is_none() {
                    return Val::error();
                }
                let Some(code) = self.changed_place(obj) else {
                    return Val::error();
                };
                let ret = match method {
                    "takeAll" => ty.clone(),
                    "removeFirst" | "removeLast" | "clear" => Ty::Unit,
                    _ => nullable,
                };
                done(format!("{code}.{method}()"), ret)
            }
            "takeAt" | "removeAt" | "removeLater" | "take" | "remove" | "reserve" => {
                let Some(call) = self.arguments_of(method, args, 1, span) else {
                    return Val::error();
                };
                let vals = self.values_of(&call.args, |s, _, e| s.expr_as(e, &key));
                let Some(code) = self.changed_place(obj) else {
                    return Val::error();
                };
                let ret = match method {
                    "takeAt" => element,
                    "take" => nullable,
                    "remove" => Ty::Bool,
                    _ => Ty::Unit,
                };
                done(format!("{code}.{method}({})", vals[0].code), ret)
            }
            "removeOne" => {
                let Some(call) = self.arguments_of(method, args, 1, span) else {
                    return Val::error();
                };
                let borrowed = Ty::Object(class.clone());
                let vals = self.values_of(&call.args, |s, _, e| s.expr_as(e, &borrowed));
                let Some(code) = self.changed_place(obj) else {
                    return Val::error();
                };
                done(format!("{code}.removeOne({})", vals[0].code), Ty::Bool)
            }
            "move" | "swapItemsAt" => {
                let Some(call) = self.arguments_of(method, args, 2, span) else {
                    return Val::error();
                };
                let vals = self.values_of(&call.args, |s, _, e| s.expr_as(e, &Ty::Int));
                let Some(code) = self.changed_place(obj) else {
                    return Val::error();
                };
                done(format!("{code}.{method}({}, {})", vals[0].code, vals[1].code), Ty::Unit)
            }
            _ => {
                // `sort` and `removeIf`, whose closure is given borrowed elements.
                let elements = vec![Ty::Object(class.clone()); if method == "sort" { 2 } else { 1 }];
                let Some(closure) = self.element_closure(method, &elements, Ty::Bool, args, span) else {
                    return Val::error();
                };
                let Some(code) = self.changed_place(obj) else {
                    return Val::error();
                };
                let ret = if method == "sort" { Ty::Unit } else { Ty::Int };
                done(format!("{code}.{method}({closure})"), ret)
            }
        };
        if removes(method) {
            self.removed_from(obj, &class, &list, method);
        }
        val
    }

    /// A reference that nothing checks at run time ends when its element may
    /// be gone.
    fn removed_from(&mut self, obj: &Expr, class: &str, list: &str, method: &str) {
        if !self.sym.hides_qobjects(class) {
            return;
        }
        if let Some(key) = self.storage_key(obj) {
            self.invalidate(&key, &stale_by_removal(list, method), None);
        }
    }

    fn is_owned_list(&mut self, e: &Expr) -> bool {
        if matches!(e.kind, ExprKind::Array(_)) {
            return true;
        }
        // Looking at the type lowers the expression. With further appends
        // inside, doing that for a whole `if` or `match` doubles the work at
        // every level, so then only what its branches end in is looked at.
        let tail = |block: &Block| match block.stmts.last().map(|s| &s.kind) {
            Some(StmtKind::Expr(e)) => Some(e.clone()),
            _ => None,
        };
        let tails: Vec<Expr> = match &e.kind {
            _ if !appends_inside(e) => Vec::new(),
            ExprKind::If { then, otherwise, .. } => {
                let otherwise = otherwise.as_deref().cloned();
                tail(then).into_iter().chain(otherwise).collect()
            }
            ExprKind::Match(_, arms) => arms.iter().map(|arm| arm.body.clone()).collect(),
            ExprKind::Block(block) => tail(block).into_iter().collect(),
            _ => Vec::new(),
        };
        if tails.is_empty() {
            matches!(self.probe(e), t @ Ty::List(_) if t.owns_elements())
        } else {
            tails.iter().any(|tail| self.is_owned_list(tail))
        }
    }

    /// The closure of `sort` or `removeIf` on a list of objects.
    fn element_closure(&mut self, what: &str, types: &[Ty], ret: Ty, args: &[Arg], span: Span) -> Option<String> {
        let arg = self.single_arg(what, args, span)?;
        let val = match &arg.kind {
            ExprKind::Closure(params, body) if params.len() == types.len() => {
                self.closure(params, body, Some(types), None, None)
            }
            ExprKind::Closure(..) => {
                let message = format!("`{what}` needs a closure with {} parameters", types.len());
                self.error(message, arg.span);
                return None;
            }
            _ => match self.function_value(arg, Want::Elements(types)) {
                Some(val) => val,
                None => self.expr(arg, None),
            },
        };
        match val.ty {
            Ty::Fn(sig) | Ty::LocalFn(sig) if *sig.ret == ret => Some(val.code),
            Ty::Fn(sig) | Ty::LocalFn(sig) => {
                let message = format!("the closure for `{what}` returns `{}`, not `{ret}`", sig.ret);
                self.error(message, arg.span);
                None
            }
            Ty::Error => None,
            t => {
                self.error(format!("`{what}` needs a closure, found `{t}`"), arg.span);
                None
            }
        }
    }

    /// `map` whose closure makes new objects gives a list that owns them.
    pub(super) fn map_owned(&mut self, source: &Val, code: String, object: Ty, at: Span) -> Val {
        let Ty::Object(class) = &object else {
            return self.fail("the elements of an owned list cannot be nullable", at);
        };
        let class = self.use_type(class);
        Val::new(
            format!("cute::map_owned<{class}>({}, {code})", source.code),
            Ty::List(Box::new(Ty::Owned(Box::new(object)))),
        )
    }

    /// The object that an owned list or map takes over, as `cute::Owned`.
    /// `list` names it in messages; it lives in `depth` scopes.
    pub(super) fn owned_argument(&mut self, e: &Expr, class: &str, list: &str, depth: usize) -> Val {
        let want = Ty::Owned(Box::new(Ty::Object(class.to_string())));
        if let ExprKind::Ident(name, _) = &e.kind {
            if let Some(val) = self.give_variable(name, &want, list, depth, e.span) {
                return val;
            }
        }
        let val = self.expr(e, Some(&want));
        match &val.ty {
            Ty::Error | Ty::Never => val,
            Ty::Owned(t) if matches!(**t, Ty::Object(_)) => self.coerce(val, &want, e.span),
            Ty::Owned(_) | Ty::Optional(_) | Ty::Null => {
                let message = format!("`{list}` owns its elements, and `{}` may be null", expr_text(e));
                self.fail(message, e.span)
            }
            Ty::Object(_) => {
                let message = match self.element_of(e) {
                    Some((from, is_map)) => {
                        let take = if is_map { "take(..)" } else { "takeAt(..)" };
                        format!("`{list}` owns its elements; use `{from}.{take}` to move this one out of `{from}`")
                    }
                    None => format!(
                        "`{list}` owns its elements, and `{}` belongs to somebody else",
                        expr_text(e)
                    ),
                };
                self.fail(message, e.span)
            }
            t => {
                let message = format!("expected `{class}`, found `{t}`");
                self.fail(message, e.span)
            }
        }
    }

    /// The owned list or map that `e` reads an element of.
    fn element_of(&mut self, e: &Expr) -> Option<(String, bool)> {
        let from = match &e.kind {
            ExprKind::Index(from, _) => from,
            ExprKind::Force(inner) | ExprKind::Cast(inner, _) => return self.element_of(inner),
            ExprKind::Call(callee, _) => match &callee.kind {
                ExprKind::Member { obj, name, .. } if matches!(&*name.text, "first" | "last" | "value" | "at") => obj,
                _ => return None,
            },
            _ => return None,
        };
        let ty = self.probe(from);
        let text = expr_text(from).trim_start_matches("self.").to_string();
        ty.owns_elements().then_some((text, matches!(ty, Ty::Map(..))))
    }

    /// A list passed to a Qt parameter that takes over its objects: an owned
    /// list is emptied into the call, and a borrowed one of objects that
    /// nothing else would keep track of is rejected.
    pub(super) fn hand_over_list(&mut self, e: &Expr, val: Val, what: &str) -> Val {
        let Ty::List(element) = &val.ty else { return val };
        if val.ty.owns_elements() {
            let view = val.ty.view_of_owned().unwrap_or(Ty::Error);
            let ty = val.ty.clone();
            // Naming a list moves it, which also says why a field cannot be.
            let val = self.coerce(val, &ty, e.span);
            if val.ty == Ty::Error {
                return val;
            }
            return Val::new(format!("{}.release_all()", val.op()), view);
        }
        let shared = element.object().is_some_and(|class| !self.sym.is_qobject(class));
        if shared && !matches!(e.kind, ExprKind::Array(_)) {
            let message = format!("`{what}` takes ownership; pass an `[owned T]` list or new objects");
            return self.fail(message, e.span);
        }
        val
    }

    /// An item written in a literal that a Qt call takes over: nothing that
    /// Cute deletes may be in it twice or stay owned.
    pub(super) fn check_item_given(&mut self, e: &Expr, val: &Val) {
        let inner = match &val.ty {
            Ty::Owned(t) => (**t).clone(),
            t => t.clone(),
        };
        let Some(class) = inner.non_null().as_ref().unwrap_or(&inner).object().map(str::to_string) else {
            return;
        };
        if self.sym.is_qobject(&class) {
            return;
        }
        if let ExprKind::Ident(name, _) = &e.kind {
            let given = self
                .var_mut(name)
                .and_then(|v| Some((v.state.given.clone()?, v.state.kept)));
            if let Some((list, always)) = given {
                self.error(already_given(name, &list, always), e.span);
                return;
            }
        }
        if !matches!(val.ty, Ty::Owned(_)) {
            self.check_still_owned(e, val);
        }
    }

    /// Reports an element of an owned list that is passed to something that
    /// takes it over. A QObject gets a parent, which the list respects; any
    /// other object would be deleted twice.
    pub(super) fn check_still_owned(&mut self, e: &Expr, val: &Val) {
        let Some(class) = val
            .ty
            .non_null()
            .as_ref()
            .unwrap_or(&val.ty)
            .object()
            .map(str::to_string)
        else {
            return;
        };
        if matches!(val.ty, Ty::Owned(_)) || self.sym.is_qobject(&class) {
            return;
        }
        let owns = |owner: &Owner| match owner.code.strip_prefix("field:") {
            Some(name) => self
                .sym
                .types
                .values()
                .any(|t| t.fields.iter().any(|f| f.name == name && f.ty.owns_elements())),
            None => self
                .scopes
                .iter()
                .flat_map(|s| &s.vars)
                .any(|v| v.cname == owner.code && v.ty.owns_elements()),
        };
        let lender = val.borrow.owners.iter().find(|o| owns(o)).map(|o| {
            let name = o.text.trim_matches('`');
            name.to_string()
        });
        let from = self.element_of(e).map(|(from, _)| from).or(lender);
        if let Some(from) = from {
            let message = format!("`{from}` still owns this element; use `{from}.takeAt(..)` to give it away");
            self.error(message, e.span);
        }
    }

    /// `xs.append(n)` with an `owned` local: the list owns the object from here
    /// on, and `n` goes on referring to it. `None` when `name` is not one.
    fn give_variable(&mut self, name: &str, want: &Ty, list: &str, depth: usize, span: Span) -> Option<Val> {
        let (level, index) = (0..self.scopes.len()).rev().find_map(|d| {
            let i = self.scopes[d].vars.iter().rposition(|v| v.name == name)?;
            Some((d, i))
        })?;
        let var = &self.scopes[level].vars[index];
        let Ty::Owned(inner) = &var.ty else { return None };
        if !matches!(**inner, Ty::Object(_)) {
            return None;
        }
        let (given, kept, ty) = (var.state.given.clone(), var.state.kept, var.ty.clone());
        if let Some(other) = given {
            self.error(already_given(name, &other, kept), span);
            return Some(Val::error());
        }
        if kept {
            let message = format!("`{list}` owns its elements, and `{name}` belongs to somebody else");
            return Some(self.fail(message, span));
        }
        self.cost(&ty, want, false)?;
        let val = self.lookup(name, span)?;
        let closure = self.scopes.iter().rposition(|s| s.closure.is_some()).unwrap_or(0);
        if level < closure {
            self.error(format!("a closure cannot give away `{name}`: it may run again"), span);
        }
        self.kept_by_receiver(name, depth);
        let var = &mut self.scopes[level].vars[index];
        var.state.given = Some(list.to_string());
        if let Some(owner) = var.state.borrow.owners.first_mut() {
            owner.text = format!("`{list}`");
        }
        Some(Val::new(format!("{}.give()", val.code), want.clone()))
    }

    /// `[a, b]` where `[owned T]` is expected.
    pub(super) fn owned_literal(&mut self, items: &[Expr], list: &Ty, span: Span) -> Val {
        let class = list.owned_class().unwrap_or_default().to_string();
        let depth = self.scopes.len();
        let refs: Vec<&Expr> = items.iter().collect();
        let _ = span;
        let vals = self.values_of(&refs, |s, _, e| s.owned_argument(e, &class, "this list", depth));
        let cpp = self.use_type(&class);
        let codes: Vec<String> = vals.into_iter().map(|v| v.code).collect();
        Val::new(format!("cute::owned_list<{cpp}>({})", codes.join(", ")), list.clone())
    }

    /// `["a": x]` where `[K: owned T]` is expected.
    pub(super) fn owned_map_literal(&mut self, entries: &[(Expr, Expr)], map: &Ty) -> Val {
        let Ty::Map(key, _) = map else { return Val::error() };
        let class = map.owned_class().unwrap_or_default().to_string();
        let depth = self.scopes.len();
        let flat: Vec<&Expr> = entries.iter().flat_map(|(k, v)| [k, v]).collect();
        let vals = self.values_of(&flat, |s, i, e| match i % 2 {
            0 => s.expr_as(e, key),
            _ => s.owned_argument(e, &class, "this map", depth),
        });
        let tmp = self.fresh();
        let cpp = self.cpp(map);
        self.emit(format!("{cpp} {tmp};"));
        for pair in vals.chunks(2) {
            self.emit(format!("{tmp}.insert({}, {});", pair[0].code, pair[1].code));
        }
        Val::new(format!("std::move({tmp})"), map.clone())
    }

    /// `xs[i] = o` on an owned list or map.
    pub(super) fn assign_element(
        &mut self,
        target: &Expr,
        op: &str,
        value: &Expr,
        (list, index, class, is_map): (&str, &str, &str, bool),
    ) {
        if op != "=" {
            self.error(
                "an element of an owned list or map can only be replaced with `=`",
                target.span,
            );
            return;
        }
        let ExprKind::Index(obj, _) = &target.kind else { return };
        let text = expr_text(obj).trim_start_matches("self.").to_string();
        let depth = self.anchor(obj).depth();
        // The index was read first; the value may change the list.
        let val = self.owned_argument(value, class, &text, depth);
        self.effects += 1;
        let method = if is_map { "insert" } else { "set" };
        self.emit(format!("{list}.{method}({index}, {});", val.code));
        self.removed_from(obj, class, &text, "=");
    }

    /// Checks what goes into a `child` list or map: only objects made with
    /// `parent: self` by the object that holds it.
    fn child_value(&mut self, e: &Expr, element: &Ty) -> Val {
        let val = self.expr(e, Some(element));
        // A `var` may have been given another object since it was made.
        let reassigned = matches!(&e.kind, ExprKind::Ident(name, _) if self.var_mut(name).is_some_and(|v| v.mutable));
        if (!val.child_of_self || reassigned) && val.ty != Ty::Error {
            self.error(
                "a `child` field can only hold an object created with `parent: self`",
                e.span,
            );
        }
        self.coerce(val, element, e.span)
    }

    fn only_self(&mut self, field: &Field, span: Span) {
        let message = format!(
            "only `{0}` itself can add to `{1}`: an element needs that `{0}` as its parent",
            field.owner, field.name
        );
        self.error(message, span);
    }

    #[allow(clippy::too_many_arguments)]
    fn add_child(
        &mut self,
        obj: &Expr,
        field: &Field,
        own: bool,
        ty: &Ty,
        name: &Name,
        args: &[Arg],
        span: Span,
    ) -> Val {
        let method = name.text.as_str();
        let (key, element) = match ty {
            Ty::List(t) => (Ty::Int, (**t).clone()),
            Ty::Map(k, v) => ((**k).clone(), (**v).clone()),
            _ => return Val::error(),
        };
        let is_map = matches!(ty, Ty::Map(..));
        if is_map && method != "insert" {
            return self.fail(format!("`{ty}` has no method `{method}`"), name.span);
        }
        if !own {
            self.only_self(field, name.span);
        }
        let wanted = if matches!(method, "insert" | "replace") { 2 } else { 1 };
        let Some(call) = self.arguments_of(method, args, wanted, span) else {
            return Val::error();
        };
        let vals = self.values_of(&call.args, |s, i, e| {
            if wanted == 2 && i == 0 {
                s.expr_as(e, &key)
            } else {
                s.child_value(e, &element)
            }
        });
        let Some(code) = self.changed_place(obj) else {
            return Val::error();
        };
        self.effects += 1;
        let codes = join_codes(&vals);
        match method {
            "replace" => {
                let call = format!("cute::replace({code}, {codes})");
                let call = self.element(call, &element);
                Val::new(call, element)
            }
            "insert" => Val::new(format!("cute::insert({code}, {codes})"), Ty::Unit),
            _ => Val::new(format!("{code}.{method}({codes})"), Ty::Unit),
        }
    }

    fn remove_child_later(&mut self, obj: &Expr, name: &Name, args: &[Arg], span: Span) -> Val {
        if matches!(self.probe(obj), Ty::Map(..)) {
            return self.fail("a map has no method `removeLater`", name.span);
        }
        let Some(call) = self.arguments_of("removeLater", args, 1, span) else {
            return Val::error();
        };
        let vals = self.values_of(&call.args, |s, _, e| s.expr_as(e, &Ty::Int));
        let Some(code) = self.changed_place(obj) else {
            return Val::error();
        };
        self.effects += 1;
        Val::new(format!("cute::remove_later({code}, {})", vals[0].code), Ty::Unit)
    }

    /// Assignment to a `child` list or map, or to an element of one. `None`
    /// when the target is neither; false when it was not lowered here.
    pub(super) fn assign_children(&mut self, target: &Expr, op: &str, value: &Expr) -> Option<bool> {
        let (list, whole) = match &target.kind {
            ExprKind::Index(obj, _) => (&**obj, false),
            _ => (target, true),
        };
        let (field, own) = self.child_field(list)?;
        if op != "=" {
            return None;
        }
        if !own {
            self.only_self(&field, target.span);
        }
        // What goes in is checked here; the assignment itself is as usual.
        let values: Vec<&Expr> = match &value.kind {
            _ if !whole => vec![value],
            ExprKind::Array(items) => items.iter().collect(),
            ExprKind::Map(entries) => entries.iter().map(|(_, v)| v).collect(),
            _ => {
                let message = format!(
                    "`{}` holds children; assign `[]` or a list written here, or change it with `append` and `removeAt`",
                    field.name
                );
                self.error(message, value.span);
                return Some(true);
            }
        };
        for value in values {
            let before = self.checkpoint();
            let (_, val) = self.capture(|s| s.expr(value, None));
            self.roll_back(before);
            if !val.child_of_self && !matches!(val.ty, Ty::Error) {
                self.error(
                    "a `child` field can only hold an object created with `parent: self`",
                    value.span,
                );
            }
        }
        Some(true)
    }
}

fn already_given(name: &str, list: &str, always: bool) -> String {
    let may = if always { "was already" } else { "may already have been" };
    format!("`{name}` {may} given to `{list}`")
}
