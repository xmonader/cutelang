//! Interfaces: which types declare them and whether they meet them.

use super::*;

/// `count() -> Int`, as messages show a method.
fn shown(m: &Method) -> String {
    let params: Vec<String> = m.params.iter().map(|p| p.ty.to_string()).collect();
    let ret = if m.ret == Ty::Unit {
        String::new()
    } else {
        format!(" -> {}", m.ret)
    };
    format!("{}({}){ret}", m.name, params.join(", "))
}

/// How the signature of `own` differs from the one `interface` requires.
fn difference(own: &Method, required: &Method, ty: &str, interface: &str) -> Option<String> {
    let name = &required.name;
    if own.params.len() != required.params.len() {
        return Some(format!(
            "`{name}` of `{ty}` takes {} arguments, but `{interface}.{name}` takes {}",
            own.params.len(),
            required.params.len()
        ));
    }
    for (have, want) in own.params.iter().zip(&required.params) {
        if have.ty != want.ty {
            // A function parameter differs only in `@stored`.
            let stored = |t: &Ty| match t {
                Ty::Fn(_) => format!("@stored {t}"),
                t => t.to_string(),
            };
            return Some(format!(
                "`{name}` of `{ty}` takes `{}`, but `{interface}.{name}` takes `{}`",
                stored(&have.ty),
                stored(&want.ty)
            ));
        }
    }
    if own.ret != required.ret {
        return Some(format!(
            "`{name}` of `{ty}` returns `{}`, but `{interface}.{name}` returns `{}`",
            own.ret, required.ret
        ));
    }
    if own.is_async != required.is_async {
        return Some(format!(
            "`{name}` of `{ty}` and `{interface}.{name}` must both be `async`, or neither"
        ));
    }
    None
}

impl Symbols {
    pub fn is_interface(&self, name: &str) -> bool {
        self.types.get(name).is_some_and(|t| t.kind == TypeKind::Interface)
    }

    pub fn conforms(&self, ty: &str, interface: &str) -> bool {
        self.ancestors(ty)
            .iter()
            .any(|t| t.interfaces.iter().any(|i| i == interface))
    }

    /// Whether a value of the type holds a value of an interface type, which
    /// may refer to an object that somebody else owns.
    pub fn carries_interface(&self, ty: &Ty) -> bool {
        self.carries_interface_in(ty, &mut Vec::new())
    }

    fn carries_interface_in(&self, ty: &Ty, seen: &mut Vec<String>) -> bool {
        match ty {
            Ty::Interface(_) => true,
            Ty::List(t) | Ty::Set(t) | Ty::Optional(t) | Ty::Owned(t) => self.carries_interface_in(t, seen),
            Ty::Map(a, b) | Ty::Result(a, b) => {
                self.carries_interface_in(a, seen) || self.carries_interface_in(b, seen)
            }
            Ty::Class(_, args) if args.iter().any(|t| self.carries_interface_in(t, seen)) => true,
            Ty::Struct(n) | Ty::Class(n, _) | Ty::Enum(n) if !seen.contains(n) => {
                seen.push(n.clone());
                let info = self.types.get(n).filter(|t| !t.is_extern);
                let fields = info.into_iter().flat_map(|t| t.fields.iter().map(|f| f.ty.clone()));
                let cases = self.enums.get(n).into_iter().flat_map(|e| &e.cases);
                let payload = cases.flat_map(|c| c.fields.iter().map(|f| f.1.clone()));
                let mut inner = fields.chain(payload);
                inner.any(|t| self.carries_interface_in(&t, seen))
            }
            _ => false,
        }
    }

    /// Tells the Qt base of an object from the interfaces after it. A `class`
    /// or `struct` has no base, so every name after `:` is an interface.
    pub(super) fn split_bases(&mut self, programs: &[Program]) {
        for t in programs.iter().flat_map(|p| &p.items) {
            let Item::Type(t) = t else { continue };
            if t.is_extern {
                for name in t.base.iter().chain(&t.more) {
                    if self.is_interface(&name.text) {
                        let message = "an `extern` type cannot conform to an interface";
                        self.errors.push(Diagnostic::new(message, name.span));
                    }
                }
                continue;
            }
            if t.kind == TypeKind::Interface {
                continue;
            }
            let Some(first) = &t.base else { continue };
            let is_object = t.kind == TypeKind::Object;
            let mut names: Vec<&Name> = t.more.iter().collect();
            if !is_object || self.is_interface(&first.text) {
                names.insert(0, first);
            }
            if is_object && self.is_interface(&first.text) {
                let message = format!(
                    "an `object` needs a Qt base first: `object {}: QObject, {}`",
                    t.name.text, first.text
                );
                self.errors.push(Diagnostic::new(message, first.span));
            }
            let mut interfaces: Vec<String> = Vec::new();
            for name in names {
                if !self.is_interface(&name.text) {
                    let qt = self.types.get(&name.text).is_some_and(|t| t.is_extern);
                    let message = if is_object && qt {
                        let both = if name.text == "QGraphicsItem" {
                            " (`QGraphicsObject` is both)"
                        } else {
                            ""
                        };
                        format!("`{}` is not an interface; an object has one Qt base{both}", name.text)
                    } else if is_object {
                        format!("`{}` is not an interface", name.text)
                    } else {
                        format!(
                            "only an `object` can have a base type, and `{}` is not an interface",
                            name.text
                        )
                    };
                    self.errors.push(Diagnostic::new(message, name.span));
                } else if interfaces.contains(&name.text) {
                    let message = format!("`{}` already conforms to `{}`", t.name.text, name.text);
                    self.errors.push(Diagnostic::new(message, name.span));
                } else {
                    interfaces.push(name.text.clone());
                }
            }
            let Some(info) = self.types.get_mut(&t.name.text) else {
                continue;
            };
            if info.def != t.name.span {
                continue;
            }
            if !is_object {
                info.base = None;
            } else if self
                .types
                .get(&first.text)
                .is_some_and(|b| b.kind == TypeKind::Interface)
            {
                if let Some(info) = self.types.get_mut(&t.name.text) {
                    info.base = Some("QObject".to_string());
                }
            }
            if let Some(info) = self.types.get_mut(&t.name.text) {
                info.interfaces = interfaces;
            }
        }
    }

    /// Checks what an interface may declare.
    pub(super) fn check_interface(&mut self, t: &TypeDecl) {
        for m in &t.methods {
            let mut fail = |message: &str| self.errors.push(Diagnostic::new(message, m.name.span));
            if m.params.iter().any(|p| p.default.is_some()) {
                fail("a method of an interface takes no default values");
            } else if m.attrs.iter().any(|a| a.name != "background") {
                fail("a method of an interface takes no attribute but `@background`");
            }
        }
        // The rule of `async fn` for what it borrows, which a type that writes
        // a plain `fn` would otherwise get around.
        let methods = self
            .types
            .get(&t.name.text)
            .map(|i| i.methods.clone())
            .unwrap_or_default();
        for m in t.methods.iter().filter(|m| m.is_async) {
            let Some(info) = methods.get(&m.name.text).and_then(|m| m.first()) else {
                continue;
            };
            for (p, param) in m.params.iter().zip(&info.params) {
                let borrows = !param.ty.is_owner() && param.ty.holds_object();
                if borrows && !param.ty.object().is_some_and(|o| self.is_qobject(o)) {
                    let message = format!(
                        "an `async fn` cannot borrow `{}`: it may be deleted while the function waits",
                        p.name.text
                    );
                    self.errors.push(Diagnostic::new(message, p.name.span));
                }
            }
        }
        for s in &t.signals {
            let info = self.types.get(&t.name.text);
            let params = info
                .and_then(|i| i.signals.get(&s.name.text))
                .and_then(|s| s.first().cloned());
            let contained =
                |ty: &Ty| ty.holds_object() && !matches!(ty.non_null().as_ref().unwrap_or(ty), Ty::Object(_));
            if params.is_some_and(|s| s.params.iter().any(|p| contained(&p.ty))) {
                let message = "a signal of an interface cannot carry objects in a container";
                self.errors.push(Diagnostic::new(message, s.name.span));
            }
        }
        let fields = self.types.get(&t.name.text).map(|i| i.fields.clone());
        for f in fields.into_iter().flatten() {
            if f.ty.holds_object() {
                let message = "a `prop` of an interface cannot hold an object; use a method";
                self.errors.push(Diagnostic::new(message, f.def));
            }
        }
    }

    /// Checks every declared conformance, and gives the conforming type the
    /// default methods that it does not replace.
    pub(super) fn conform(&mut self) {
        let mut declared: Vec<String> = self
            .types
            .values()
            .filter(|t| !t.interfaces.is_empty() && self.is_own(t.def))
            .map(|t| t.name.clone())
            .collect();
        // Bases first, so that what they get is inherited.
        declared.sort_by_key(|n| (self.ancestors(n).len(), self.types[n].def.file, self.types[n].def.start));
        for name in declared {
            self.conform_type(&name);
        }
    }

    fn conform_type(&mut self, name: &str) {
        let info = &self.types[name];
        let (kind, at, own) = (info.kind, info.def, info.interfaces.clone());
        let inherited: Vec<String> = self
            .ancestors(name)
            .iter()
            .skip(1)
            .flat_map(|t| t.interfaces.iter().cloned())
            .collect();
        let mut errors: Vec<String> = Vec::new();
        for (i, interface) in own.iter().enumerate() {
            if inherited.contains(interface) {
                errors.push(format!("`{name}` already conforms to `{interface}`"));
                continue;
            }
            for other in inherited.iter().chain(&own[..i]) {
                self.clashes(other, interface, name, &mut errors);
            }
        }
        for interface in &own {
            let required = &self.types[interface];
            if !required.signals.is_empty() && kind != TypeKind::Object {
                errors.push(format!(
                    "`{interface}` has signals, so only an `object` can conform to it"
                ));
                continue;
            }
            let mut methods: Vec<Rc<Method>> = required.methods.values().flatten().cloned().collect();
            methods.sort_by_key(|m| m.def.start);
            let props = required.fields.clone();
            let signals: Vec<Rc<Signal>> = required.signals.values().flatten().cloned().collect();
            for required in methods {
                if kind == TypeKind::Object {
                    if let Some(message) = self.qt_clash(name, &required) {
                        errors.push(message);
                        continue;
                    }
                }
                let found = self.methods_of(name, &required.name);
                let Some(found) = found.first() else {
                    if self.defaults.contains(&(interface.clone(), required.name.clone())) {
                        if required.is_async && kind == TypeKind::Struct {
                            errors.push(format!(
                                "`{name}` is a struct, which cannot have the `async` default method \
                                 `{interface}.{}`; write a plain `fn` in it",
                                required.name
                            ));
                            continue;
                        }
                        match self.member_in_the_way(name, &required.name) {
                            Some(what) => errors.push(format!(
                                "`{name}` already has a {what} `{}`, so it cannot take the default method of `{interface}`",
                                required.name
                            )),
                            None => self.give_default(name, &required),
                        }
                    } else {
                        errors.push(format!(
                            "`{name}` does not have `{}`, which `{interface}` requires",
                            shown(&required)
                        ));
                    }
                    continue;
                };
                if found.is_private {
                    errors.push(format!(
                        "`{}` of `{name}` is private, so it cannot meet a requirement of `{interface}`",
                        required.name
                    ));
                } else {
                    // A plain `fn` meets an `async` requirement: its result
                    // is there at once.
                    let mut wanted = (*required).clone();
                    wanted.is_async &= found.is_async;
                    errors.extend(difference(found, &wanted, name, interface));
                }
            }
            for required in props {
                match self.field_of(name, &required.name) {
                    None => errors.push(format!(
                        "`{name}` does not have `{}: {}`, which `{interface}` requires",
                        required.name, required.ty
                    )),
                    Some(f) if f.is_private => errors.push(format!(
                        "`{}` of `{name}` is private, so it cannot meet a requirement of `{interface}`",
                        required.name
                    )),
                    // Already reported where it was declared.
                    Some(f) if f.ty == Ty::Error || required.ty == Ty::Error => {}
                    Some(f) if f.ty != required.ty => errors.push(format!(
                        "`{}` of `{name}` is `{}`, but `{interface}.{}` is `{}`",
                        required.name, f.ty, required.name, required.ty
                    )),
                    Some(_) => {}
                }
            }
            for required in signals {
                let types = |s: &Signal| s.params.iter().map(|p| p.ty.clone()).collect::<Vec<_>>();
                let shown: Vec<String> = types(&required).iter().map(Ty::to_string).collect();
                let found = self.signals_of(name, &required.name);
                if !found.iter().any(|s| types(s) == types(&required) && !s.is_private) {
                    errors.push(format!(
                        "`{name}` does not have `signal {}({})`, which `{interface}` requires",
                        required.name,
                        shown.join(", ")
                    ));
                }
            }
        }
        self.errors
            .extend(errors.into_iter().map(|message| Diagnostic::new(message, at)));
    }

    /// The Qt class that already has a member of that name. It may only meet
    /// the requirement with a virtual method of the same signature, which the
    /// object and the interface then share.
    fn qt_clash(&self, ty: &str, required: &Method) -> Option<String> {
        let name = &required.name;
        let chain = self.ancestors(ty);
        let (class, what) = chain.iter().filter(|t| t.is_extern).find_map(|t| {
            let what = if t.methods.contains_key(name) {
                "method"
            } else if t.signals.contains_key(name) {
                "signal"
            } else if t.fields.iter().any(|f| f.name == *name || f.getter == *name) {
                "property"
            } else {
                return None;
            };
            Some((*t, what))
        })?;
        let shared = class.methods.get(name).is_some_and(|overloads| {
            overloads
                .iter()
                .any(|m| m.is_virtual && difference(m, required, ty, "").is_none())
        });
        (!shared).then(|| format!("`{ty}.{name}` is also a {what} of `{}`", class.name))
    }

    /// The Qt class that declares `name` as a `const` virtual method, which a
    /// conforming object shares with an interface.
    pub fn qt_const_virtual(&self, ty: &str, name: &str) -> Option<String> {
        let chain = self.ancestors(ty);
        let found = chain.iter().filter(|t| t.is_extern).find(|t| {
            let overloads = t.methods.get(name);
            overloads.is_some_and(|m| m.iter().any(|m| m.is_virtual && m.is_const))
        });
        found.map(|t| t.name.clone())
    }

    /// Two interfaces of one type cannot ask for different things by one name.
    fn clashes(&self, first: &str, second: &str, ty: &str, errors: &mut Vec<String>) {
        let (a, b) = (&self.types[first], &self.types[second]);
        for f in &a.fields {
            if b.fields.iter().any(|g| g.name == f.name && g.ty != f.ty) {
                errors.push(format!(
                    "`{first}.{}` and `{second}.{}` have different types",
                    f.name, f.name
                ));
            }
        }
        let mut names: Vec<&String> = a.methods.keys().collect();
        names.sort();
        for name in names {
            let (Some(x), Some(y)) = (a.methods[name].first(), b.methods.get(name).and_then(|m| m.first())) else {
                continue;
            };
            let default = |i: &str| self.defaults.contains(&(i.to_string(), name.clone()));
            if difference(x, y, ty, second).is_some() {
                errors.push(format!(
                    "`{first}.{name}` and `{second}.{name}` have different signatures"
                ));
            } else if (default(first) || default(second)) && self.methods_of(ty, name).is_empty() {
                errors.push(format!(
                    "`{first}` and `{second}` both have `{name}`; write it in `{ty}`"
                ));
            }
        }
    }

    /// What a default method called `member` would collide with.
    fn member_in_the_way(&self, ty: &str, member: &str) -> Option<&'static str> {
        if !self.signals_of(ty, member).is_empty() {
            return Some("signal");
        }
        let chain = self.ancestors(ty);
        let field = chain
            .iter()
            .flat_map(|t| &t.fields)
            .any(|f| f.name == member || f.getter == member);
        field.then_some("field or property")
    }

    /// The conforming type has the default method from now on.
    fn give_default(&mut self, ty: &str, required: &Method) {
        let Some(info) = self.types.get_mut(ty) else { return };
        let mut method = required.clone();
        method.owner = ty.to_string();
        // A struct that conforms cannot be changed through the interface.
        method.is_const = info.kind == TypeKind::Struct;
        info.methods.insert(method.name.clone(), vec![Rc::new(method)]);
    }

    /// What can only be checked once it is known how each method is compiled.
    pub fn check_conforming_signatures(&mut self) {
        let mut errors = Vec::new();
        for t in self
            .types
            .values()
            .filter(|t| !t.interfaces.is_empty() && self.is_own(t.def))
        {
            for interface in &t.interfaces {
                for required in self.types[interface].methods.values().flatten() {
                    let found = self.methods_of(&t.name, &required.name);
                    let Some(own) = found.first() else { continue };
                    // A container of objects is the one parameter type that
                    // differs between the two ways of compiling a method.
                    let contained = |ty: &Ty| {
                        ty.holds_object()
                            && !matches!(ty.non_null().as_ref().unwrap_or(ty), Ty::Object(_) | Ty::Owned(_))
                    };
                    let refused = if t.kind == TypeKind::Struct && !own.is_const {
                        "changes `self`, so it cannot meet a requirement"
                    // The result of a plain `fn` that meets an `async`
                    // requirement is converted on the way.
                    } else if !own.is_extern
                        && own.raw_return != required.raw_return
                        && own.is_async == required.is_async
                        && own.ret.holds_object()
                        || own.raw_lists != required.raw_lists && own.params.iter().any(|p| contained(&p.ty))
                        || own.ret_ownership != required.ret_ownership
                    {
                        "is compiled differently for Qt or QML, so it cannot meet a requirement"
                    } else {
                        continue;
                    };
                    let message = format!("`{}` of `{}` {refused} of `{interface}`", required.name, t.name);
                    errors.push(Diagnostic::new(message, own.def));
                }
            }
        }
        errors.sort_by_key(|d| (d.span.file, d.span.start));
        self.errors.extend(errors);
    }
}
