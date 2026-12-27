//! Generic functions: choosing their type arguments, calling them, and
//! recording what a generic body needs of its type parameters.

use super::*;
use crate::generics::{reduce, Body, Kind, Need, Use};
use crate::symbols::Method;

/// What the arguments of a call say about each type parameter, and which
/// argument said it.
type Findings = HashMap<String, Vec<(Ty, usize)>>;

/// Collects what `found`, the type of argument `arg`, says about the type
/// parameters in `pattern`.
fn collect(pattern: &Ty, found: &Ty, arg: usize, out: &mut Findings) {
    match (pattern, found) {
        (Ty::Param(p), t) => {
            if !matches!(
                t,
                Ty::Error | Ty::Null | Ty::EmptyList | Ty::EmptyMap | Ty::Never | Ty::Unit
            ) {
                out.entry(p.clone()).or_default().push((as_read(t), arg));
            }
        }
        (Ty::List(a), Ty::List(b)) | (Ty::Set(a), Ty::Set(b)) | (Ty::Optional(a), Ty::Optional(b)) => {
            collect(a, b, arg, out);
        }
        (Ty::Optional(a), b) => collect(a, b, arg, out),
        (Ty::Map(a, b), Ty::Map(c, d)) | (Ty::Result(a, b), Ty::Result(c, d)) => {
            collect(a, c, arg, out);
            collect(b, d, arg, out);
        }
        (Ty::Class(a, xs), Ty::Class(b, ys)) if a == b => {
            for (x, y) in xs.iter().zip(ys) {
                collect(x, y, arg, out);
            }
        }
        (Ty::Fn(a) | Ty::LocalFn(a), Ty::Fn(b) | Ty::LocalFn(b)) if a.params.len() == b.params.len() => {
            for (x, y) in a.params.iter().zip(&b.params) {
                collect(x, y, arg, out);
            }
            collect(&a.ret, &b.ret, arg, out);
        }
        _ => {}
    }
}

/// Replaces the type parameters in `ty`.
pub(super) fn substitute(ty: &Ty, known: &HashMap<String, Ty>) -> Ty {
    ty.map(&|t| match t {
        Ty::Param(p) => known.get(p).cloned(),
        _ => None,
    })
}

impl Lowerer<'_> {
    /// Records that the body being lowered does something with values of `ty`
    /// that not every type can do. `false` when no type argument could make it
    /// work.
    pub fn require(&mut self, kind: Kind, ty: &Ty, span: Span, what: &str, why: &str) -> bool {
        if !ty.has_param() {
            return true;
        }
        let Ok(params) = reduce(self.sym, kind, ty) else {
            return false;
        };
        if let Some(owner) = self.ctx.owner.clone() {
            for (param, kind) in params {
                self.needs.push(Need {
                    owner: owner.clone(),
                    param,
                    kind,
                    span,
                    what: what.to_string(),
                    why: why.to_string(),
                });
            }
        }
        true
    }

    /// The sets and maps in `ty` hash their keys.
    pub fn require_keys(&mut self, ty: &Ty, span: Span) {
        if !ty.has_param() {
            return;
        }
        match ty {
            Ty::Set(key) | Ty::Map(key, _) if key.has_param() => {
                let (what, why) = (format!("using `{key}` as a key"), format!("uses `{key}` as a key"));
                if !self.require(Kind::Hashable, key, span, &what, &why) {
                    self.error(format!("`{key}` cannot be a map key or set element"), span);
                }
            }
            _ => {}
        }
        match ty {
            Ty::List(t) | Ty::Set(t) | Ty::Optional(t) => self.require_keys(t, span),
            Ty::Map(k, v) | Ty::Result(k, v) => {
                self.require_keys(k, span);
                self.require_keys(v, span);
            }
            Ty::Class(_, args) => args.iter().for_each(|t| self.require_keys(t, span)),
            _ => {}
        }
    }

    /// Records a use of a generic declaration with these type arguments.
    pub(super) fn record_use(&mut self, target: Body, args: Vec<Ty>, span: Span) {
        self.uses.push(Use {
            owner: self.ctx.owner.clone(),
            target,
            args,
            span,
        });
    }

    /// For the language server: the names in `tr` that are type parameters.
    pub fn refer_to_params(&mut self, tr: &TypeRef) {
        match &tr.base {
            TypeBase::Named(name, args) => {
                let defined = self.ctx.param_defs.iter().find(|(n, _)| n == name);
                if let Some((_, def)) = defined {
                    self.refs.push((tr.span, *def));
                }
                args.iter().for_each(|t| self.refer_to_params(t));
            }
            TypeBase::List(t) | TypeBase::Optional(t) => self.refer_to_params(t),
            TypeBase::Map(k, v) => {
                self.refer_to_params(k);
                self.refer_to_params(v);
            }
            TypeBase::Fn { params, ret, .. } => params
                .iter()
                .chain(ret.as_deref())
                .for_each(|t| self.refer_to_params(t)),
        }
    }

    /// A call of a generic function of the module.
    pub(super) fn generic_call(
        &mut self,
        name: &str,
        f: &Method,
        type_args: &[TypeRef],
        args: &[Arg],
        expected: Option<&Ty>,
        at: Span,
    ) -> Val {
        let known = if type_args.is_empty() {
            self.infer(name, f, args, expected, at)
        } else {
            self.explicit(name, f, type_args, at)
        };
        let Some(known) = known else { return Val::error() };
        for generic in &f.generics {
            let ty = &known[&generic.name];
            let refused = match ty {
                Ty::Owned(_) => "a type argument cannot own objects".to_string(),
                Ty::Unit => format!("`{}` cannot be `Unit`, which holds nothing", generic.name),
                Ty::Task(_) | Ty::Never => format!("`{}` cannot be `{ty}`", generic.name),
                t if t.holds_closure() => format!("`{}` cannot be a closure", generic.name),
                _ => continue,
            };
            return self.fail(refused, at);
        }
        let params: Vec<ParamInfo> = f
            .params
            .iter()
            .map(|p| map_param(p, &|t| substitute(t, &known)))
            .collect();
        let ret = substitute(&f.ret, &known);
        self.effects += 1;
        let Some(vals) = self.arguments(&params, args, name, false, at) else {
            return Val::error();
        };
        self.after_call(name, at);
        self.returned_from(name, &ret, "");
        let types: Vec<Ty> = f.generics.iter().map(|g| known[&g.name].clone()).collect();
        // The same C++ types that lists and generic classes hold, so objects
        // stay checked inside the function.
        let raw = std::mem::replace(&mut self.raw_types, false);
        let spelled: Vec<String> = types.iter().map(|t| self.cpp_element(t)).collect();
        self.raw_types = raw;
        self.record_use(Body::function(name), types, at);
        let code = format!(
            "{FUNCTIONS}::{}<{}>({})",
            cpp_name(name),
            spelled.join(", "),
            join_codes(&vals)
        );
        if f.is_async {
            return Val::new(code, Ty::Task(Box::new(ret)));
        }
        let code = if f.ret.has_param() {
            // A plain pointer, checked now, as other functions return it.
            self.element(code, &ret)
        } else {
            self.checked_result(code, &f.ret)
        };
        let val = Val::new(code, ret);
        self.read(val)
    }

    /// `name<A, B>(...)`: all type parameters or none.
    fn explicit(&mut self, name: &str, f: &Method, type_args: &[TypeRef], at: Span) -> Option<HashMap<String, Ty>> {
        if type_args.len() != f.generics.len() {
            let n = f.generics.len();
            let plural = if n == 1 { "" } else { "s" };
            let message = format!(
                "`{name}` takes {n} type argument{plural}, but {} were given",
                type_args.len()
            );
            self.error(message, at);
            return None;
        }
        let mut known = HashMap::new();
        for (generic, tr) in f.generics.iter().zip(type_args) {
            self.refer_to_params(tr);
            let ty = match self.sym.resolve(tr, &self.ctx.type_params) {
                Ok(t) => as_read(&t),
                Err(d) => {
                    self.errors.push(d);
                    return None;
                }
            };
            known.insert(generic.name.clone(), ty);
        }
        Some(known)
    }

    fn probe_once(&mut self, expr: &Expr) -> Ty {
        let at = (expr.span.file, expr.span.start, expr.span.end);
        if let Some(ty) = self.probed.get(&at) {
            return ty.clone();
        }
        let ty = self.probe(expr);
        self.probed.insert(at, ty.clone());
        ty
    }

    /// Finds the type arguments from the arguments and, for what they leave
    /// open, from the type the result has to have.
    fn infer(
        &mut self,
        name: &str,
        f: &Method,
        args: &[Arg],
        expected: Option<&Ty>,
        at: Span,
    ) -> Option<HashMap<String, Ty>> {
        let slots = match Self::assign_args(&f.params, args, name, at) {
            Ok(slots) => slots,
            Err(diag) => {
                self.errors.push(diag);
                return None;
            }
        };
        let mut found = Findings::new();
        let mut unreadable = Vec::new();
        for (i, (arg, slot)) in args.iter().zip(&slots).enumerate() {
            let pattern = &f.params[*slot].ty;
            // A closure needs the types of its parameters first, so it says
            // nothing in this pass.
            if !pattern.has_param() || matches!(arg.value.kind, ExprKind::Closure(..)) {
                continue;
            }
            let ty = match self.probe_once(&arg.value).widened() {
                // A type parameter borrows objects, it never owns them.
                Ty::Owned(t) => *t,
                t => t,
            };
            if ty == Ty::Error {
                unreadable.push(&arg.value);
            }
            collect(pattern, &ty, i, &mut found);
        }
        let mut known = HashMap::new();
        for generic in &f.generics {
            let Some(list) = found.get(&generic.name) else {
                continue;
            };
            // The answer that every other one converts to without changing
            // its value: itself, `T` to `T?`, or a class to its base.
            let fits = |from: &Ty, to: &Ty| {
                from == to
                    || *to == from.clone().optional()
                    || from.object().is_some() && self.cost(from, to, false).is_some()
            };
            let best = list.iter().find(|(c, _)| list.iter().all(|(d, _)| fits(d, c)));
            match best {
                Some((ty, _)) => {
                    known.insert(generic.name.clone(), ty.clone());
                }
                None => {
                    let (first, i) = &list[0];
                    let other = list.iter().find(|(t, _)| !fits(t, first) && !fits(first, t));
                    let (second, j) = other.unwrap_or(&list[list.len() - 1]);
                    let message = format!(
                        "`{}` is `{first}` from argument {} and `{second}` from argument {}",
                        generic.name,
                        i + 1,
                        j + 1
                    );
                    self.error(message, args[*j].value.span);
                    return None;
                }
            }
        }
        if let Some(expected) = expected.filter(|t| **t != Ty::Error) {
            let mut from_result = Findings::new();
            collect(&f.ret, expected, 0, &mut from_result);
            for (param, list) in from_result {
                if let Some((ty, _)) = list.into_iter().next() {
                    known.entry(param).or_insert(ty);
                }
            }
        }
        let Some(open) = f.generics.iter().find(|g| !known.contains_key(&g.name)) else {
            return Some(known);
        };
        // An argument that is wrong on its own is the better message.
        let before = self.errors.len();
        for arg in unreadable {
            let checkpoint = self.checkpoint();
            let _ = self.capture(|s| s.expr(arg, None));
            let errors = self.errors.split_off(before);
            self.roll_back(checkpoint);
            self.errors.extend(errors);
        }
        if self.errors.len() == before {
            let message = format!("cannot infer `{}`; write `{name}<...>()` with the type", open.name);
            self.error(message, at);
        }
        None
    }
}

/// What the types of a function value say the type parameters are; the first
/// one that mentions a parameter decides.
pub(super) fn type_arguments(params: &[Ty], ret: &Ty, given: &[Ty], result: Option<&Ty>) -> HashMap<String, Ty> {
    let mut found = Findings::new();
    for (i, (pattern, ty)) in params.iter().zip(given).enumerate() {
        collect(pattern, ty, i, &mut found);
    }
    if let Some(result) = result {
        collect(ret, result, params.len(), &mut found);
    }
    let first = |(name, list): (String, Vec<(Ty, usize)>)| Some((name, list.into_iter().next()?.0));
    found.into_iter().filter_map(first).collect()
}
