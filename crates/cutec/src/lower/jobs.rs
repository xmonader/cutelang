//! `background f(x)`: what may be started as a job, and the C++ that does it.
//! Whether the function is safe to run there is found over the whole module,
//! in `crate::background`.

use super::generics::substitute;
use super::*;
use crate::background::{blocked, BodyKey, Launch, Where};

const NOT_A_CALL: &str = "`background` takes a call of a function or of a method of a struct";
const OBJECT_METHOD: &str = "`background` cannot call a method of an object: `self` would be used by two threads";

/// What a job runs.
struct Target {
    key: BodyKey,
    /// The overloads of the name.
    methods: Vec<Rc<Method>>,
    /// The struct it is a method of, as written; `None` for `self` of the
    /// implicit call.
    receiver: Option<Option<Expr>>,
}

/// A parameter of a built-in method of the job types.
fn param(name: &str, ty: Ty) -> ParamInfo {
    ParamInfo {
        name: name.to_string(),
        ty,
        default: None,
        optional: false,
        transfer: false,
        releases: false,
        parent: false,
        by_ref: false,
        only_called: false,
        uses: false,
        pass: Pass::Value,
    }
}

impl Lowerer<'_> {
    /// `background f(x)` as a value: the handle of the job.
    pub(super) fn handle(&mut self, call: &Expr) -> Val {
        match self.background(call) {
            Some((work, result, None)) => Val::new(format!("cute::background({work})"), Ty::Job(Box::new(result))),
            Some((work, result, Some(piece))) => {
                let code = format!("cute::stream<{}>({work})", self.cpp(&piece));
                Val::new(code, Ty::Stream(Box::new(piece), Box::new(result)))
            }
            None => Val::error(),
        }
    }

    /// `await background f(x)`: what `co_await` is given and the type it gives.
    pub(super) fn background_result(&mut self, call: &Expr) -> Option<(String, Ty)> {
        let (work, result, piece) = self.background(call)?;
        if piece.is_some() {
            let message = "a stream is kept: `let s = background ...`, then `await s.next()` or `await s`";
            self.error(message, call.span);
            return None;
        }
        let guard = if self.ctx.guarded { "cute_guard, " } else { "" };
        Some((format!("cute::run_in_background({guard}{work})"), result))
    }

    /// `await job` and `await stream`: nothing comes when the job was cancelled.
    pub(super) fn await_job(&mut self, job: &str, result: Ty) -> (String, Ty) {
        let guard = if self.ctx.guarded { "cute_guard" } else { "" };
        let code = format!("{job}.result({guard})");
        match result {
            Ty::Unit => (code, Ty::Bool),
            Ty::Optional(_) => (format!("{code}{FLATTEN}"), result),
            other => (code, other.optional()),
        }
    }

    /// The members of `Job`, `Stream` and `Sink`.
    pub(super) fn job_method(&mut self, recv: Val, name: &Name, args: &[Arg], span: Span) -> Val {
        let takes_none = |s: &mut Self| {
            if args.is_empty() {
                return true;
            }
            s.error(format!("`{}` takes no arguments", name.text), span);
            false
        };
        let dot = recv.dot();
        match (&recv.ty, name.text.as_str()) {
            (Ty::Job(_) | Ty::Stream(..), "cancel") => {
                if !takes_none(self) {
                    return Val::error();
                }
                self.effects += 1;
                Val::new(format!("{dot}cancel()"), Ty::Unit)
            }
            (Ty::Sink(piece), "send") => {
                let params = [param("piece", (**piece).clone())];
                let candidates = [params.to_vec()];
                let Some((_, vals)) = self.choose(&candidates, args, "send", false, span) else {
                    return Val::error();
                };
                self.effects += 1;
                self.mark_call(Mark::Safe);
                Val::new(format!("{dot}send({})", vals[0].code), Ty::Bool)
            }
            (Ty::Sink(_), "setLimit") => {
                let candidates = [vec![param("items", Ty::Int)]];
                let Some((_, vals)) = self.choose(&candidates, args, "setLimit", false, span) else {
                    return Val::error();
                };
                self.effects += 1;
                self.mark_call(Mark::Safe);
                Val::new(format!("{dot}setLimit({})", vals[0].code), Ty::Unit)
            }
            (Ty::Stream(piece, _), "next") => {
                let pieces = Ty::List(piece.clone()).optional();
                if !takes_none(self) {
                    return Val::error();
                }
                if self.awaited != Some(span) {
                    return self.fail("`next` is only used as `await stream.next()`", span);
                }
                let guard = if self.ctx.guarded { "cute_guard" } else { "" };
                Val::new(format!("{dot}next({guard})"), Ty::Task(Box::new(pieces)))
            }
            (ty, _) => {
                let message = format!("`{ty}` has no method `{}`", name.text);
                self.fail(message, name.span)
            }
        }
    }

    /// Lowers the call that `background` starts. Gives the function the job
    /// runs and the type it returns.
    fn background(&mut self, call: &Expr) -> Option<(String, Ty, Option<Ty>)> {
        let ExprKind::Call(callee, args) = &call.kind else {
            self.expr(call, None);
            self.error(NOT_A_CALL, call.span);
            return None;
        };
        let target = self.job_target(callee, args)?;
        let name = resolve::local(&target.key.name).to_string();

        let receiver = match &target.receiver {
            None => None,
            Some(written) => {
                let val = match written {
                    Some(e) => self.expr(e, None),
                    None => self.self_value(callee.span),
                };
                if val.ty == Ty::Error {
                    return None;
                }
                Some(val)
            }
        };

        // A last parameter of type `Sink` makes a stream, and the launch leaves
        // it out.
        let mut methods = target.methods.clone();
        let pieces: Vec<Option<(String, Ty)>> = methods
            .iter_mut()
            .map(|m| match m.params.last().map(|p| &p.ty) {
                Some(Ty::Sink(piece)) => {
                    let piece = (**piece).clone();
                    let name = std::rc::Rc::make_mut(m)
                        .params
                        .pop()
                        .map(|p| p.name)
                        .unwrap_or_default();
                    Some((name, piece))
                }
                _ => None,
            })
            .collect();
        let candidates: Vec<Vec<ParamInfo>> = methods.iter().map(|m| m.params.clone()).collect();
        let generic = methods.first().filter(|m| !m.generics.is_empty()).cloned();
        let (index, vals, types) = match generic {
            None => {
                let (index, vals) = self.choose(&candidates, args, &name, false, callee.span)?;
                (index, vals, Vec::new())
            }
            Some(f) => {
                // The parameters as the arguments make them, checked like any.
                let known = self.type_arguments(&name, &f, &[], args, None, callee.span)?;
                let filled = std::rc::Rc::make_mut(&mut methods[0]);
                filled.params = f
                    .params
                    .iter()
                    .take(filled.params.len())
                    .map(|p| map_param(p, &|t| substitute(t, &known)))
                    .collect();
                filled.ret = substitute(&f.ret, &known);
                let vals = self.arguments(&filled.params.clone(), args, &name, false, callee.span)?;
                let types: Vec<Ty> = f.generics.iter().map(|g| known[&g.name].clone()).collect();
                (0, vals, types)
            }
        };
        let method = methods[index].clone();
        let piece = match pieces[index].clone() {
            Some((name, ty)) if !types.is_empty() => {
                let names = method.generics.iter().map(|g| g.name.clone());
                let known = names.zip(types.iter().cloned()).collect();
                Some((name, substitute(&ty, &known)))
            }
            other => other,
        };
        if let Some(val) = &receiver {
            if !method.is_const {
                let message = format!(
                    "`background` cannot call `{name}`: it changes the struct, and the job would change a copy"
                );
                self.error(message, callee.span);
                return None;
            }
            if let Some(found) = blocked(self.sym, &val.ty, Where::Crossing) {
                self.error(found.refusal("self", &val.ty), callee.span);
                return None;
            }
        }
        if !self.may_cross(&method, &vals, args, call.span) {
            return None;
        }
        if let Some(found) = blocked(self.sym, &method.ret, Where::Crossing) {
            self.error(found.result_refusal(&name), call.span);
            return None;
        }
        if let Some((name, piece)) = &piece {
            if let Some(found) = blocked(self.sym, piece, Where::Crossing) {
                let message = found.refusal(name, piece);
                self.error(message, call.span);
                return None;
            }
        }
        // What another module or `@cpp` promises was checked there, or cannot be.
        if method.is_extern || !self.sym.is_own(method.def) {
            self.note_use(&target.key.name);
        } else {
            self.launches.push(Launch {
                at: call.span,
                target: target.key.clone(),
                claim: crate::background::LAUNCHED,
            });
        }

        // Every value is copied into a variable before the job starts, so that
        // the job shares nothing with this function.
        let mut held = Vec::new();
        let mut passed = Vec::new();
        for (val, param) in vals.iter().zip(&method.params) {
            let tmp = self.fresh();
            let ty = self.cpp(&param.ty);
            self.emit(format!("{ty} {tmp} = {};", val.code));
            held.push(format!("{tmp} = std::move({tmp})"));
            passed.push(tmp);
        }
        let piece = piece.map(|(_, ty)| ty);
        let parameter = match &piece {
            Some(piece) => {
                passed.push("cute_out".to_string());
                format!("(cute::Sink<{}> cute_out)", self.cpp(piece))
            }
            None => String::new(),
        };
        let function = match receiver {
            None if types.is_empty() => self.function_ref(&target.key.name),
            None => {
                let raw = std::mem::replace(&mut self.raw_types, false);
                let spelled: Vec<String> = types.iter().map(|t| self.cpp_element(t)).collect();
                self.raw_types = raw;
                self.record_use(Body::function(&target.key.name), types, call.span);
                format!("{}<{}>", self.function_ref(&target.key.name), spelled.join(", "))
            }
            Some(val) => {
                let tmp = self.fresh();
                let ty = self.cpp(&val.ty);
                self.emit(format!("{ty} {tmp} = {};", val.code));
                held.push(format!("{tmp} = std::move({tmp})"));
                format!("{tmp}.{}", member_name(&name, false))
            }
        };
        self.uses_jobs = true;
        let code = format!(
            "[{}]{parameter} {{ return {function}({}); }}",
            held.join(", "),
            passed.join(", ")
        );
        Some((code, method.ret.clone(), piece))
    }

    /// The function or struct method that `callee` names, if a job can be one.
    fn job_target(&mut self, callee: &Expr, args: &[Arg]) -> Option<Target> {
        let refuse = |s: &mut Self, message: String| {
            for a in args {
                s.expr(&a.value, None);
            }
            s.error(message, callee.span);
            None
        };
        let of_struct = |s: &Self, owner: &str, name: &str| {
            let methods = s.sym.methods_of(owner, name);
            let is_struct = s
                .sym
                .types
                .get(owner)
                .is_some_and(|t| t.kind == TypeKind::Struct && !t.is_extern);
            (is_struct, methods)
        };
        let (owner, name, receiver) = match &callee.kind {
            ExprKind::Ident(name, _) if self.is_local(name) => {
                let message = "a function value cannot go to the background: nothing says what it touches";
                return refuse(self, message.into());
            }
            ExprKind::Ident(name, _) => {
                let own = self
                    .ctx
                    .self_ty
                    .clone()
                    .filter(|t| !self.sym.methods_of(t, name).is_empty());
                match own {
                    Some(owner) => (Some(owner), name.clone(), Some(None)),
                    None => (None, name.clone(), None),
                }
            }
            ExprKind::Member {
                obj,
                name,
                optional: false,
            } if self.scope_path(obj).is_none() => {
                let ty = match obj.kind {
                    ExprKind::SelfExpr => self.ctx.self_ty.clone().map(|t| match self.sym.types.get(&t) {
                        Some(info) if info.kind == TypeKind::Struct => Ty::Struct(t),
                        _ => Ty::Object(t),
                    })?,
                    _ => self.probe(obj),
                };
                match &ty {
                    Ty::Struct(n) => (Some(n.clone()), name.text.clone(), Some(Some((**obj).clone()))),
                    Ty::Error => {
                        self.expr(obj, None);
                        return None;
                    }
                    Ty::Object(_) | Ty::Owned(_) | Ty::Class(..) | Ty::Interface(_) => {
                        return refuse(self, object_method(&name.text));
                    }
                    _ => return refuse(self, NOT_A_CALL.into()),
                }
            }
            _ => return refuse(self, NOT_A_CALL.into()),
        };
        match owner {
            Some(owner) => {
                let (is_struct, methods) = of_struct(self, &owner, &name);
                if !is_struct {
                    return refuse(self, object_method(&name));
                }
                if methods.is_empty() {
                    return refuse(self, NOT_A_CALL.into());
                }
                if methods
                    .iter()
                    .any(|m| (m.is_extern || !self.sym.is_own(m.def)) && m.job != Some(true))
                {
                    let message = format!("`{name}` cannot run in the background: it is not analysed in a job yet");
                    return refuse(self, message);
                }
                Some(Target {
                    key: BodyKey {
                        owner: Some(owner),
                        name,
                    },
                    methods,
                    receiver,
                })
            }
            None => {
                let Some(f) = self.sym.functions.get(&name).cloned() else {
                    return refuse(self, NOT_A_CALL.into());
                };
                self.refs.push((callee.span, f.def));
                let why = if f.is_extern && f.job != Some(true) {
                    Some("it is not marked safe there")
                } else if !self.sym.is_own(f.def) && f.job != Some(true) {
                    Some("it is of a used module and not marked `@background`")
                } else if f.is_async {
                    Some("it is `async`, and a job has no event loop")
                } else if f.is_test {
                    Some("a test helper is not analysed in a job yet")
                } else {
                    None
                };
                if let Some(why) = why {
                    let message = format!("`{}` cannot run in the background: {why}", resolve::local(&name));
                    return refuse(self, message);
                }
                Some(Target {
                    key: BodyKey { owner: None, name },
                    methods: vec![f],
                    receiver: None,
                })
            }
        }
    }

    /// Reports the first argument that may not be had by another thread.
    fn may_cross(&mut self, method: &Method, vals: &[Val], args: &[Arg], span: Span) -> bool {
        for (i, (val, param)) in vals.iter().zip(&method.params).enumerate() {
            let written = args
                .iter()
                .enumerate()
                .find(|(at, a)| a.name.as_ref().map_or(*at == i, |n| n.text == param.name));
            let (what, at) = match written {
                Some((_, a)) => (expr_text(&a.value), a.value.span),
                None => (param.name.clone(), span),
            };
            for ty in [&val.ty, &param.ty] {
                if let Some(found) = blocked(self.sym, ty, Where::Crossing) {
                    self.error(found.refusal(&what, ty), at);
                    return false;
                }
            }
        }
        true
    }
}

fn object_method(name: &str) -> String {
    format!("{OBJECT_METHOD}; make `{name}` a function and pass it the values")
}
