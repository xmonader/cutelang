//! Interfaces in C++: a class of pure virtual functions, a template for each
//! default method, and in each conforming type the members that answer for the
//! ones it does not declare itself.

use super::*;
use crate::resolve;

/// The C++ name of the template behind a default method.
fn default_name(interface: &str, method: &str) -> String {
    let interface = resolve::local(interface);
    // The length keeps `A_b.c` and `A.b_c` apart.
    format!("cute_{}{interface}_{}", interface.len(), cpp_name(method))
}

/// The same from the outside of the interface's module.
fn default_ref(interface: &str, method: &str) -> String {
    match interface.split_once('.') {
        Some((module, _)) => format!("::{module}::{}", default_name(interface, method)),
        None => default_name(interface, method),
    }
}

/// The C++ name of the virtual method behind an `async` requirement. It is not
/// the Cute name, because a plain `fn` of that name may meet the requirement.
pub(crate) fn async_name(method: &str) -> String {
    format!("cute_async_{method}")
}

/// A member that a conforming type gets without declaring it.
struct Forward {
    ret: String,
    name: String,
    params: Vec<String>,
    body: String,
    /// The type's own name for a method, which answers for no C++ base.
    own: bool,
}

impl<'a> Emitter<'a> {
    fn requirements(&self, interface: &str) -> (Vec<Method>, Vec<Field>) {
        let info = &self.sym.types[interface];
        let mut methods: Vec<Method> = info.methods.values().flatten().map(|m| (**m).clone()).collect();
        methods.sort_by_key(|m| m.def.start);
        let fields = info.fields.iter().map(|f| (**f).clone()).collect();
        (methods, fields)
    }

    fn required_signals(&self, interface: &str) -> Vec<Signal> {
        let signals = self.sym.types[interface].signals.values().flatten();
        let mut signals: Vec<Signal> = signals.map(|s| (**s).clone()).collect();
        signals.sort_by_key(|s| s.def.start);
        signals
    }

    fn slot_type(&mut self, signal: &Signal) -> String {
        let params: Vec<String> = signal.params.iter().map(|p| self.lw.cpp(&p.ty)).collect();
        format!("std::function<void({})>", params.join(", "))
    }

    pub(super) fn interface_decl(&mut self, t: &TypeDecl) {
        let name = decl_name(&t.name.text);
        let (methods, fields) = self.requirements(&t.name.text);
        let api = self.api();
        let mut lines = vec![
            format!("struct {api}{name} {{"),
            format!("virtual ~{name}() = default;"),
        ];
        for (member, what) in [
            (
                "cute_gone",
                "used a borrowed object that was already deleted, through a",
            ),
            ("cute_unset", "used a value that holds nothing, of type"),
        ] {
            lines.push(format!(
                "static constexpr const char *{member} = \"{what} `{}`\";",
                t.name.text
            ));
        }
        let signals = self.required_signals(&t.name.text);
        if !signals.is_empty() {
            lines.push("virtual QObject *cute_object() = 0;".into());
        }
        for s in &signals {
            let slot = self.slot_type(s);
            lines.push(format!(
                "virtual QMetaObject::Connection cute_on_{}(const QObject *context, {slot} f) = 0;",
                s.name
            ));
            lines.push(format!("virtual QMetaMethod cute_signal_{}() const = 0;", s.name));
        }
        let mut defaults = Vec::new();
        for f in &fields {
            let ty = self.lw.cpp(&f.ty);
            lines.push(format!("virtual {ty} {}() = 0;", f.getter));
        }
        for m in &methods {
            let sig = self.signature(m);
            let method = if m.is_async {
                async_name(&m.name)
            } else {
                cpp_name(&m.name)
            };
            lines.push(format!("virtual {} {method}({}) = 0;", sig.ret, sig.params.join(", ")));
            if self.sym.defaults.contains(&(t.name.text.clone(), m.name.clone())) {
                let params = [vec!["Self *cute_this".to_string()], sig.params].concat();
                defaults.push(format!(
                    "template <class Self> {} {}({});",
                    sig.ret,
                    default_name(&t.name.text, &m.name),
                    params.join(", ")
                ));
            }
        }
        lines.push("};".into());
        lines.extend(defaults);
        lines.push(String::new());
        self.interfaces.extend(lines);
    }

    /// The bodies of the default methods, checked once against the interface.
    pub(super) fn interface_bodies(&mut self, t: &TypeDecl) {
        self.enter(t);
        for m in &t.methods {
            let key = crate::background::BodyKey {
                owner: Some(t.name.text.clone()),
                name: m.name.text.clone(),
            };
            let Some(body) = &m.body else {
                // A call of it is a call of every implementation.
                let empty = crate::background::summary(key, &Default::default(), &[], Vec::new());
                self.lw.summaries.push(empty);
                continue;
            };
            let Some(info) = self.method_info(t, m) else { continue };
            self.lw.job = Some(Default::default());
            let releases = info.ret_ownership != Ownership::Borrowed;
            let ret = if releases {
                Ty::Owned(Box::new(info.ret.clone()))
            } else {
                info.ret.clone()
            };
            self.lw.ctx.releases_ret = releases;
            self.lw.ctx.checked_ret = !info.raw_return;
            self.body_name = m.name.text.clone();
            let (lines, params) = self.function_body(&m.params, &info.params, &ret, info.is_async, body, m.name.span);
            self.job_summary(key, m, &info, body);
            self.lw.ctx.releases_ret = false;
            self.lw.ctx.checked_ret = false;
            let mut ret = self.method_return(&info, &info.ret);
            if info.is_async {
                ret = format!("QCoro::Task<{ret}>");
            }
            let params = [vec!["[[maybe_unused]] Self *cute_this".to_string()], params].concat();
            self.templates.push("template <class Self>".into());
            self.templates.push(format!(
                "{ret} {}({}) {{",
                default_name(&t.name.text, &m.name.text),
                params.join(", ")
            ));
            self.templates.extend(lines);
            self.templates.push(LINE_RESET.into());
            self.templates.push("}".into());
            self.templates.push(String::new());
        }
        self.leave();
    }

    /// The base classes that `t` has for its interfaces. A `struct` has none:
    /// it is only used as a type argument, and stays an aggregate.
    pub(super) fn interface_bases(&self, info: &TypeInfo) -> Vec<String> {
        info.interfaces
            .iter()
            .map(|i| format!("public {}", self.sym.global_name(i)))
            .collect()
    }

    /// The name under which the type declares a method that an interface
    /// requires, when it declares it in its source.
    fn declared_as(&self, t: &TypeDecl, method: &str) -> Option<String> {
        let declared = t.methods.iter().any(|m| m.name.text == method);
        declared.then(|| {
            if self.adapted(t, method) {
                qml::method_name(method)
            } else {
                cpp_name(method)
            }
        })
    }

    fn forwards(&mut self, t: &TypeDecl) -> Vec<Forward> {
        let name = &t.name.text;
        let Some(info) = self.sym.types.get(name) else {
            return Vec::new();
        };
        let mut out: Vec<Forward> = Vec::new();
        for interface in &info.interfaces {
            let (methods, fields) = self.requirements(interface);
            for f in fields {
                let Some(own) = self.sym.field_of(name, &f.name) else {
                    continue;
                };
                if out.iter().any(|o| o.name == f.getter) {
                    continue;
                }
                let read = if own.kind == FieldKind::Prop {
                    format!("{}()", own.getter)
                } else {
                    own.getter.clone()
                };
                out.push(Forward {
                    ret: self.lw.cpp(&f.ty),
                    name: f.getter.clone(),
                    params: Vec::new(),
                    body: format!("return {read};"),
                    own: false,
                });
            }
            for required in self.required_signals(interface) {
                if !out.iter().any(|o| o.name == "cute_object") {
                    out.push(Forward {
                        ret: "QObject *".into(),
                        name: "cute_object".into(),
                        params: Vec::new(),
                        body: "return this;".into(),
                        own: false,
                    });
                }
                let which = format!("cute_signal_{}", required.name);
                if !out.iter().any(|o| o.name == which) {
                    if let Some(own) = self.sym.signals_of(name, &required.name).first().cloned() {
                        let class = self.lw.use_type(&own.owner);
                        let reference = self.lw.signal_ref(&own.owner, &own.name, &class);
                        out.push(Forward {
                            ret: "QMetaMethod".into(),
                            name: which,
                            params: Vec::new(),
                            body: format!("return QMetaMethod::fromSignal({reference});"),
                            own: false,
                        });
                    }
                }
                let method = format!("cute_on_{}", required.name);
                if out.iter().any(|o| o.name == method) {
                    continue;
                }
                let found = self.sym.signals_of(name, &required.name);
                let Some(own) = found.first() else { continue };
                let class = self.lw.use_type(&own.owner);
                let reference = self.lw.signal_ref(&own.owner, &own.name, &class);
                let slot = self.slot_type(&required);
                out.push(Forward {
                    ret: "QMetaObject::Connection".into(),
                    name: method,
                    params: vec!["const QObject *context".into(), format!("{slot} f")],
                    body: format!("return QObject::connect(this, {reference}, context, std::move(f));"),
                    own: false,
                });
            }
            for required in methods {
                let method = cpp_name(&required.name);
                let declared = self.declared_as(t, &required.name);
                // Qt declares it `const`, and an interface method is not: the
                // object has both, and this one calls the other.
                let qt_const = self.sym.qt_const_virtual(name, &required.name);
                let virtual_name = if required.is_async {
                    async_name(&required.name)
                } else {
                    method.clone()
                };
                let is_itself = !required.is_async && declared.as_ref() == Some(&method) && qt_const.is_none();
                if is_itself || out.iter().any(|o| o.name == virtual_name) {
                    continue;
                }
                let found = self.sym.methods_of(name, &required.name);
                let Some(own) = found.first().cloned() else { continue };
                let args: Vec<String> = required
                    .params
                    .iter()
                    .map(|p| format!("std::move({})", cpp_name(&p.name)))
                    .collect();
                let call = match declared.filter(|_| qt_const.is_none()) {
                    // Renamed, because QML calls a method that converts.
                    Some(renamed) => format!("{renamed}({})", args.join(", ")),
                    // The type got the default method.
                    None if own.owner == *name => {
                        let this = [vec!["this".to_string()], args.clone()].concat();
                        self.lw.note_use(interface);
                        if let Some(module) = self.sym.module_of(interface) {
                            self.lw.used_templates.insert(module.to_string());
                        }
                        format!("{}({})", default_ref(interface, &required.name), this.join(", "))
                    }
                    // A base declares it, which C++ does not count.
                    None => {
                        // Where QML gets a method that converts, Cute code
                        // goes by another name.
                        let key = (own.owner.clone(), required.name.clone());
                        let method = if self.qml.methods.contains_key(&key) {
                            qml::method_name(&required.name)
                        } else {
                            method.clone()
                        };
                        let base = self.lw.use_type(&own.owner);
                        format!("{base}::{method}({})", args.join(", "))
                    }
                };
                let call = match &qt_const {
                    Some(class) => {
                        let class = self.lw.use_type(class);
                        format!("static_cast<const {class} *>(this)->{method}({})", args.join(", "))
                    }
                    None => call,
                };
                let sig = self.signature(&required);
                let body = if required.ret == Ty::Unit && !required.is_async {
                    format!("{call};")
                } else {
                    format!("return {call};")
                };
                if !required.is_async {
                    out.push(Forward {
                        ret: sig.ret,
                        name: method,
                        params: sig.params,
                        body,
                        own: false,
                    });
                    continue;
                }
                // `cute_async_x` answers for the requirement by calling `x`,
                // which a default method is under that name too.
                let given = own.owner == *name && self.declared_as(t, &required.name).is_none();
                let call = if given {
                    out.push(Forward {
                        ret: sig.ret.clone(),
                        name: method.clone(),
                        params: sig.params.clone(),
                        body,
                        own: true,
                    });
                    format!("{method}({})", args.join(", "))
                } else {
                    call
                };
                let body = if own.is_async {
                    format!("return {call};")
                } else {
                    let inner = sig
                        .ret
                        .strip_prefix("QCoro::Task<")
                        .and_then(|r| r.strip_suffix('>'))
                        .unwrap_or("void");
                    if required.ret == Ty::Unit {
                        format!("{call};\nreturn cute::ready();")
                    } else {
                        format!("return cute::ready<{inner}>({call});")
                    }
                };
                out.push(Forward {
                    ret: sig.ret,
                    name: virtual_name,
                    params: sig.params,
                    body,
                    own: false,
                });
            }
        }
        out
    }

    /// Declarations of the members that answer for requirements.
    pub(super) fn forward_decls(&mut self, t: &TypeDecl) -> Vec<String> {
        for name in t.base.iter().chain(&t.more) {
            if let Some(info) = self.sym.types.get(&name.text).filter(|i| i.kind == TypeKind::Interface) {
                self.lw.refs.push((name.span, info.def));
            }
        }
        let suffix = if t.kind == TypeKind::Struct {
            " const"
        } else {
            " override"
        };
        let forwards = self.forwards(t);
        let mut out = Vec::new();
        for f in &forwards {
            // Without this the new declaration would hide Qt's.
            if let Some(class) = self.sym.qt_const_virtual(&t.name.text, &f.name) {
                if !t.methods.iter().any(|m| m.name.text == f.name) {
                    out.push(format!("using {}::{};", self.lw.use_type(&class), f.name));
                }
            }
            let (prefix, suffix) = match f.own {
                true => ("virtual ", ""),
                false => ("", suffix),
            };
            let suffix = if f.ret == "QMetaMethod" {
                " const override"
            } else {
                suffix
            };
            out.push(format!(
                "{prefix}{} {}({}){suffix};",
                f.ret,
                f.name,
                f.params.join(", ")
            ));
        }
        out
    }

    pub(super) fn forward_bodies(&mut self, t: &TypeDecl) {
        self.enter(t);
        let class = qualified(t);
        let suffix = if t.kind == TypeKind::Struct { " const" } else { "" };
        for f in self.forwards(t) {
            let suffix = if f.ret == "QMetaMethod" { " const" } else { suffix };
            let head = format!("{} {class}::{}({}){suffix} {{", f.ret, f.name, f.params.join(", "));
            self.define(t, head, vec![f.body]);
        }
        self.leave();
    }

    /// What `prototype` appends to a declared method that an interface
    /// requires. A base type's requirement can only be replaced by `override`.
    pub(super) fn override_mark(&mut self, t: &TypeDecl, m: &FnDecl) -> &'static str {
        if t.kind == TypeKind::Struct || m.is_override {
            return "";
        }
        // An `async` requirement is met under another C++ name, which calls
        // this one, so there is nothing to override.
        let has = |interface: &String| self.sym.types[interface].methods.contains_key(&m.name.text);
        let is_async = |interface: &String| {
            let found = self.sym.types[interface].methods.get(&m.name.text);
            found.is_some_and(|m| m.iter().any(|m| m.is_async))
        };
        let chain = self.sym.ancestors(&t.name.text);
        let inherited = chain.iter().skip(1).find_map(|a| {
            let interface = a.interfaces.iter().find(|i| has(i))?;
            Some((a.name.clone(), interface.clone()))
        });
        let own = chain.first().is_some_and(|a| a.interfaces.iter().any(has));
        if let Some((base, interface)) = inherited {
            let message = format!(
                "`{}` implements `{interface}` for `{base}`; write `override fn` to replace it",
                m.name.text
            );
            self.lw.error(message, m.name.span);
        }
        let renamed = chain.first().is_some_and(|a| a.interfaces.iter().any(is_async));
        if own && !renamed {
            " override"
        } else {
            ""
        }
    }
}
