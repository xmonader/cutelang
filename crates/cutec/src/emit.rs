//! Declarations: turns each `.cute` file of a module into a header and a
//! source file. Function bodies come from `lower`.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::rc::Rc;

use crate::ast::*;
use crate::deletes::{self, Framed};
use crate::diag::Diagnostic;
use crate::generics::{self, Body, Kind, Need};
use crate::lower::{
    case_name, grows_in_place, held_by_parent, new_object, painted, plain_literal, quote, Cycle, Link, Lowerer,
    CONSTANTS, EMPTY_TEXT, FUNCTIONS, LINE_MARK,
};
use crate::modules::{self, Facts};
use crate::qml::{self, Interface, View};
use crate::resolve;
use crate::symbols::*;
use crate::types::Ty;

mod interfaces;
pub(crate) use interfaces::async_name;
mod testing;

pub struct Output {
    /// The name of the generated files without their endings.
    pub stem: String,
    pub header: String,
    pub source: String,
    /// The template bodies of a named module, `<stem>.cute.tpl.h`.
    pub templates: Option<String>,
}

#[derive(Default)]
pub struct Checked {
    pub outputs: Vec<Output>,
    /// Further files, by name: the export macro of a named module.
    pub support: Vec<(String, String)>,
    pub errors: Vec<Diagnostic>,
    /// Use site to definition site.
    pub refs: Vec<(Span, Span)>,
}

/// Ends a stretch of lines that map to a `.cute` file.
const LINE_RESET: &str = "\u{2}";

/// The mark of code that uses Qt threads, which nothing checks.
const UNCHECKED: &str = "unchecked";
/// In what Qt calls of an item class: the item is not deleted while it runs.
const IN_ITEM: &str = "const cute::InItem cute_in(this);";
const IN_PAINT: &str = "const cute::InItem cute_in(this, true);";

struct Emitter<'a> {
    lw: Lowerer<'a>,
    /// The function or method whose body is lowered next.
    body_name: String,
    sym: &'a Symbols,
    qml: &'a Interface,
    /// User methods that some `override fn` replaces: `(owner, name)`.
    virtuals: HashSet<(String, String)>,
    /// The module has test files, and so no `main`.
    testing: bool,
    decls: Vec<String>,
    /// The interfaces of the file, which its headers need before any other.
    interfaces: Vec<String>,
    templates: Vec<String>,
    defs: Vec<String>,
    /// Printers of types of other modules, for the namespaces of those.
    foreign: Vec<String>,
}

/// A `child var` field that a binding of the module reads through cannot be
/// given another object: the binding would stay with the first one.
fn moved_bound_children(
    sym: &Symbols,
    bound: &[(String, String, Span)],
    moves: Vec<(String, String, Span)>,
) -> impl Iterator<Item = Diagnostic> {
    let mut found = Vec::new();
    for (class, field, at) in moves {
        if let Some((_, _, binding)) = bound.iter().find(|(c, f, _)| *c == class && *f == field) {
            let file = &sym.files[binding.file];
            let message = format!(
                "cannot give `{field}` another object: the binding in {}:{} reads through it \
                 and would stay with the first one",
                file.path,
                file.line(binding.start)
            );
            found.push(Diagnostic::new(message, at));
        }
    }
    found.into_iter()
}

/// The cycles of closures that nothing in the module ends: no field of one is
/// given anything else, `null` included.
fn lasting_cycles(cycles: Vec<Cycle>, assigns: &[(String, String, Span)]) -> Vec<Diagnostic> {
    let closing: HashSet<Span> = cycles
        .iter()
        .flat_map(|Cycle(links)| links.iter().map(|l| l.at))
        .collect();
    let lasting = cycles.into_iter().filter(|Cycle(links)| {
        links.iter().all(|link| {
            let mut to_field = assigns.iter().filter(|(c, f, _)| *c == link.class && *f == link.field);
            to_field.all(|(_, _, at)| closing.contains(at))
        })
    });
    let mut said = HashSet::new();
    lasting
        .filter(|Cycle(links)| said.insert(links[0].at))
        .collect::<Vec<_>>()
        .into_iter()
        .map(|Cycle(links)| {
            let mut written: Vec<&Link> = links.iter().collect();
            written.sort_by_key(|l| (l.at.file, l.at.start));
            let mut places: Vec<String> = written.iter().map(|l| format!("`{}`", l.place)).collect();
            let last = places.pop().unwrap_or_default();
            let what = match places.is_empty() {
                true => format!("{last} would keep its own instance alive forever"),
                false => format!(
                    "{} and {last} would keep each other's instances alive forever",
                    places.join(", ")
                ),
            };
            let message = format!("{what}; capture a `weak` reference, or set the field to `null` when done");
            Diagnostic::new(message, links[0].at)
        })
        .collect()
}

/// Checks and emits the module. `programs[i]` was parsed from the `i`th of its
/// own files.
pub fn emit_module(sym: &Symbols, programs: &[Program], checked: bool) -> (Checked, Facts) {
    let mut out = Checked {
        support: Vec::new(),
        outputs: Vec::new(),
        errors: sym.errors.clone(),
        refs: Vec::new(),
    };
    let virtuals = find_virtuals(sym, programs);
    let base = sym.ctx.own.start;
    let stems: Vec<String> = (0..programs.len()).map(|i| sym.output_stem(base + i)).collect();
    for (i, s) in stems.iter().enumerate() {
        if stems[..i].contains(s) {
            let message = format!(
                "two files are named `{}.cute`; their generated files would collide",
                resolve::local(s)
            );
            out.errors.push(Diagnostic::new(
                message,
                Span {
                    file: base + i,
                    start: 0,
                    end: 0,
                },
            ));
        }
    }
    let (includes, ahead, imports) = header_order(sym, programs, &mut out.errors);
    let referenced: Vec<BTreeSet<usize>> = programs.iter().map(|p| referenced_files(sym, p)).collect();
    let interface = qml::interface(sym, programs);
    out.errors.extend(interface.errors.iter().cloned());
    let mut key_uses = HashSet::new();
    let mut instances = Vec::new();
    let mut needs = Vec::new();
    let mut uses = Vec::new();
    let mut applications = HashSet::new();
    let mut summaries = Vec::new();
    let mut launches = Vec::new();
    let (mut bound_through, mut child_moves) = (Vec::new(), Vec::new());
    let (mut cycles, mut fn_assigns) = (Vec::new(), Vec::new());
    let mut bodies = Vec::new();
    let mut app_bodies = Vec::new();
    let (mut struct_bodies, mut app_struct_bodies) = (Vec::new(), Vec::new());
    let mut units = Vec::new();
    for (i, program) in programs.iter().enumerate() {
        let mut em = Emitter {
            lw: {
                let mut lw = Lowerer::new(sym, checked);
                lw.qml = Some(&interface);
                lw
            },
            sym,
            qml: &interface,
            virtuals: virtuals.clone(),
            testing: sym.testing,
            decls: Vec::new(),
            interfaces: Vec::new(),
            templates: Vec::new(),
            defs: Vec::new(),
            foreign: Vec::new(),
            body_name: String::new(),
        };
        let (mut decl_headers, has_qml) = em.program(program);
        let is_test = sym.files[base + i].is_test;
        em.check_test_file(program, is_test);
        if sym.files[base + i].is_helper {
            em.helper_file(program, programs);
            decl_headers.insert("cute/test.h".into());
        } else if is_test {
            em.test_class(program, programs);
            decl_headers.insert("cute/test.h".into());
            if program.items.iter().any(|i| matches!(i, Item::Test(t) if t.is_async)) {
                decl_headers.insert("cute/test_async.h".into());
            }
        }
        // Printers name every struct and enum the test can see.
        if is_test {
            em.lw.used_files.extend(sym.ctx.deps.iter().flat_map(|d| d.own.clone()));
        }
        out.errors.append(&mut em.lw.errors);
        out.refs.append(&mut em.lw.refs);
        key_uses.extend(em.lw.key_uses.drain());
        // The application of the program does not depend on what tests construct.
        if !is_test || sym.files[sym.ctx.own.clone()].iter().all(|f| f.is_test) {
            applications.extend(em.lw.applications.drain());
        }
        instances.append(&mut em.lw.instances);
        needs.append(&mut em.lw.needs);
        uses.append(&mut em.lw.uses);
        summaries.append(&mut em.lw.summaries);
        launches.append(&mut em.lw.launches);
        bound_through.append(&mut em.lw.bound_through);
        child_moves.append(&mut em.lw.child_moves);
        cycles.append(&mut em.lw.cycles);
        fn_assigns.append(&mut em.lw.fn_assigns);
        if em.lw.uses_jobs {
            decl_headers.insert("cute/background.h".into());
        }
        if !is_test {
            app_bodies.extend(em.lw.bodies.iter().cloned());
        }
        bodies.append(&mut em.lw.bodies);
        if !is_test {
            app_struct_bodies.extend(em.lw.struct_bodies.iter().cloned());
        }
        struct_bodies.append(&mut em.lw.struct_bodies);
        units.push(Unit {
            em,
            decl_headers,
            has_qml,
        });
    }
    out.errors
        .extend(moved_bound_children(sym, &bound_through, child_moves));
    out.errors.extend(lasting_cycles(cycles, &fn_assigns));
    launches.extend(marked_roots(sym, programs));
    let overrides = job_overrides(sym, programs);
    let jobs = crate::background::analyse(&summaries, &launches, &overrides);
    out.errors
        .extend(jobs.into_iter().map(|(at, message)| Diagnostic::new(message, at)));
    let foreign = foreign_calls(sym, programs, &virtuals);
    let deleting = deletes::can_delete(&bodies, foreign.clone());
    // What a struct method does is also told apart by the struct.
    struct_bodies.extend(bodies.iter().cloned());
    app_struct_bodies.extend(app_bodies.iter().cloned());
    let touching = deletes::can_touch(&struct_bodies, foreign.clone());
    let app_touching = deletes::can_touch(&app_struct_bodies, foreign.clone());
    let known: HashSet<&str> = bodies.iter().map(|(name, _)| name.as_str()).collect();
    // A file of the program is compiled without the tests, and comes out the
    // same beside them: what they can do to it is in `foreign`.
    let app_deleting = deletes::can_delete(&app_bodies, foreign);
    let app_known: HashSet<&str> = app_bodies.iter().map(|(name, _)| name.as_str()).collect();
    let is_test_unit = |i: usize| sym.files[base + i].is_test;
    for (i, unit) in units.iter_mut().enumerate() {
        let frames = std::mem::take(&mut unit.em.lw.frames);
        let (deleting, known) = match is_test_unit(i) {
            true => (&deleting, &known),
            false => (&app_deleting, &app_known),
        };
        let checks: Vec<bool> = frames
            .iter()
            .map(|f| deletes::may_delete(&f.acts, deleting, known))
            .collect();
        let (touching, all) = match is_test_unit(i) {
            true => (&touching, &struct_bodies),
            false => (&app_touching, &app_struct_bodies),
        };
        let all: HashSet<&str> = all.iter().map(|(name, _)| name.as_str()).collect();
        deletes::choose(&mut unit.em.defs, touching, &all);
        deletes::choose(&mut unit.em.templates, touching, &all);
        deletes::resolve(&mut unit.em.defs, &frames, &checks);
        deletes::resolve(&mut unit.em.templates, &frames, &checks);
    }
    // Every source of a module can instantiate the templates of any of its
    // files, so what one of them uses all of them include.
    // A file of the program does not include what only a test instantiates.
    let used_by = |tests: bool| -> BTreeSet<String> {
        let seen = units.iter().enumerate().filter(|(i, _)| tests || !is_test_unit(*i));
        seen.flat_map(|(_, u)| u.em.lw.used_templates.clone()).collect()
    };
    let (app_templates, used_templates) = (used_by(false), used_by(true));
    let templated: Vec<bool> = units.iter().map(|u| !u.em.templates.is_empty()).collect();
    for (i, unit) in units.into_iter().enumerate() {
        let module_part = module_includes(i, &includes, &referenced);
        let file = Parts {
            index: i,
            stems: &stems,
            includes: &includes[i],
            imports: &imports[i],
            ahead: &ahead[i],
            module: &module_part,
            used_templates: match is_test_unit(i) {
                true => &used_templates,
                false => &app_templates,
            },
            templated: &templated,
        };
        out.outputs.push(render_file(sym, programs, file, unit));
    }
    if let Some(module) = &sym.ctx.module {
        out.support.push((format!("{module}.export.h"), export_header(module)));
    }
    let deps = &sym.ctx.deps;
    let constructed: HashSet<String> = deps
        .iter()
        .flat_map(|d| d.facts.applications.iter())
        .chain(&applications)
        .cloned()
        .collect();
    set_application(&mut out.outputs, &constructed);
    let own_needs = needs.len();
    let own_uses = uses.len();
    key_uses.extend(deps.iter().flat_map(|d| d.facts.key_uses.iter().cloned()));
    needs.extend(modules::needs(deps).cloned());
    uses.extend(modules::uses(deps).cloned());
    // A class may be created in one file and use its keys in another.
    for (class, args, at) in instances {
        let params = &sym.types[&class].type_params;
        for (param, arg) in params.iter().zip(&args) {
            if key_uses.contains(&(class.clone(), param.clone())) {
                out.errors.extend(sym.check_key(arg, at).err());
            }
        }
    }
    // A generic class that hashes a parameter does so for every instance.
    let mut generated = Vec::new();
    for (class, info) in &sym.types {
        let keys = sym.key_params(class);
        let used = |(i, p): &(usize, &String)| keys.contains(i) || key_uses.contains(&(class.clone(), (*p).clone()));
        for (_, param) in info.type_params.iter().enumerate().filter(used) {
            generated.push(Need {
                owner: Body::member(class, "init"),
                param: param.clone(),
                kind: Kind::Hashable,
                span: info.def,
                what: format!("using `{param}` as a key"),
                why: format!("uses `{param}` as a key"),
            });
        }
    }
    needs.extend(generated);
    out.errors.extend(generics::check(sym, &needs, &uses, &out.errors));
    // What the modules used contributed stays with them.
    needs.truncate(own_needs);
    uses.truncate(own_uses);
    // One mistake can be reported by the symbol table and by a body.
    out.errors.sort_by_key(|d| (d.span.file, d.span.start));
    out.errors.dedup_by(|a, b| a.span == b.span && a.message == b.message);
    let templates = out.outputs.iter().zip(&templated).filter(|(_, t)| **t);
    let templates = templates.map(|(o, _)| o.stem.clone()).collect();
    let facts = Facts {
        templates,
        needs,
        uses,
        key_uses,
        applications,
        virtuals,
        interface,
    };
    (out, facts)
}

/// Stands for the class of the application that `run_async` creates, known
/// once every file is lowered.
const APPLICATION: &str = "CUTE_APPLICATION";

/// The application is the most capable one the program constructs, so that
/// widgets and windows work whichever of the classes a construction names.
/// For each method that types of the module override, the versions that a call
/// of it may run.
/// Every version that a call of a method can run, by the method that the call
/// names: overrides of it, and implementations of one of an interface.
fn job_overrides(
    sym: &Symbols,
    programs: &[Program],
) -> HashMap<crate::background::BodyKey, Vec<crate::background::BodyKey>> {
    use crate::background::BodyKey;
    let key = |owner: &str, name: &str| BodyKey {
        owner: Some(owner.to_string()),
        name: name.to_string(),
    };
    let mut out: HashMap<_, Vec<_>> = HashMap::new();
    let types = programs.iter().flat_map(|p| &p.items).filter_map(|i| match i {
        Item::Type(t) if t.kind != TypeKind::Interface => Some(&**t),
        _ => None,
    });
    for t in types {
        let name = &t.name.text;
        let ancestors = sym.ancestors(name);
        for base in ancestors.iter().filter(|a| !a.is_extern && a.name != *name) {
            for m in t.methods.iter().filter(|m| base.methods.contains_key(&m.name.text)) {
                out.entry(key(&base.name, &m.name.text))
                    .or_default()
                    .push(key(name, &m.name.text));
            }
        }
        for (interface, method, runs) in sym.implementations(name) {
            // A default is what the interface's own key stands for.
            if let Some(runs) = runs {
                out.entry(key(interface, method))
                    .or_default()
                    .push(key(&runs.owner, method));
            }
        }
    }
    out
}

/// What a `@background` mark says has to be checked where it is declared:
/// functions, methods and every version of a marked one.
fn marked_roots(sym: &Symbols, programs: &[Program]) -> Vec<crate::background::Launch> {
    use crate::background::{BodyKey, Launch, MARKED};
    let mut out = Vec::new();
    let files = sym.files[sym.ctx.own.clone()].iter();
    for (program, _) in programs.iter().zip(files) {
        for item in &program.items {
            match item {
                Item::Fn(f) if f.body.is_some() && attr(&f.attrs, "background").is_some() => out.push(Launch {
                    at: f.name.span,
                    target: BodyKey {
                        owner: None,
                        name: f.name.text.clone(),
                    },
                    claim: MARKED,
                }),
                Item::Type(t) => {
                    let marked = t
                        .methods
                        .iter()
                        .filter(|m| sym.marked_background(&t.name.text, &m.name.text));
                    out.extend(marked.map(|m| Launch {
                        at: m.name.span,
                        target: BodyKey {
                            owner: Some(t.name.text.clone()),
                            name: m.name.text.clone(),
                        },
                        claim: MARKED,
                    }));
                    if t.kind != TypeKind::Interface {
                        out.extend(inherited_roots(sym, t));
                    }
                }
                _ => {}
            }
        }
    }
    out
}

/// The methods that `t` only inherits and that meet a `@background`
/// requirement. A used module checked those it marked; its others cannot be.
fn inherited_roots(sym: &Symbols, t: &TypeDecl) -> Vec<crate::background::Launch> {
    use crate::background::{BodyKey, Launch, MARKED};
    let mut out = Vec::new();
    for (interface, name, runs) in sym.implementations(&t.name.text) {
        let Some(runs) = runs else { continue };
        let inherited = runs.owner != t.name.text && sym.marked_background(interface, name);
        let checked = !sym.is_own(runs.def) && sym.marked_background(&runs.owner, name);
        if !inherited || checked {
            continue;
        }
        out.push(Launch {
            at: if sym.is_own(runs.def) { runs.def } else { t.name.span },
            target: BodyKey {
                owner: Some(runs.owner.clone()),
                name: name.to_string(),
            },
            claim: MARKED,
        });
    }
    out
}

fn set_application(outputs: &mut [Output], constructed: &HashSet<String>) {
    let ranked = [("QApplication", "QtWidgets"), ("QGuiApplication", "QtGui")];
    let found = ranked.iter().find(|(class, _)| constructed.contains(*class));
    let (class, module) = found.copied().unwrap_or(("QCoreApplication", "QtCore"));
    let run = format!("cute::run_async<{APPLICATION}>");
    for output in outputs.iter_mut().filter(|o| o.source.contains(&run)) {
        output.source = output.source.replace(&run, &format!("cute::run_async<{class}>"));
        let include = format!("#include <{module}/{class}>\n");
        let at = output.source.find('\n').map_or(0, |i| i + 1);
        output.source.insert_str(at, &include);
    }
}

fn find_virtuals(sym: &Symbols, programs: &[Program]) -> HashSet<(String, String)> {
    let mut out = HashSet::new();
    for (file, item) in programs
        .iter()
        .zip(&sym.files[sym.ctx.own.clone()])
        .flat_map(|(p, f)| p.items.iter().map(move |i| (f, i)))
    {
        let Item::Type(t) = item else { continue };
        // A test may override any method of the program, so a build for tests
        // makes them all virtual.
        if sym.testing && !file.is_test && t.kind == TypeKind::Object && t.type_params.is_empty() {
            let own = t.methods.iter().filter(|m| !m.is_override && m.type_params.is_empty());
            out.extend(own.map(|m| (t.name.text.clone(), m.name.text.clone())));
        }
        for m in t.methods.iter().filter(|m| m.is_override) {
            for ancestor in sym.ancestors(&t.name.text).iter().skip(1).filter(|a| !a.is_extern) {
                if ancestor.methods.contains_key(&m.name.text) {
                    out.insert((ancestor.name.clone(), m.name.text.clone()));
                }
            }
        }
    }
    out
}

/// Types a value of `ty` stores inline, which C++ must see defined first.
fn inline_types(ty: &Ty, out: &mut Vec<String>) {
    match ty {
        Ty::Struct(n) | Ty::Enum(n) => out.push(n.clone()),
        Ty::Optional(t) => inline_types(t, out),
        Ty::Result(t, e) => {
            inline_types(t, out);
            inline_types(e, out);
        }
        _ => {}
    }
}

/// Types mentioned inside containers, which must be defined but may recurse.
fn element_types(ty: &Ty, out: &mut Vec<String>) {
    match ty {
        Ty::List(t) | Ty::Set(t) => {
            inline_types(t, out);
            element_types(t, out);
        }
        Ty::Map(k, v) => {
            for t in [k, v] {
                inline_types(t, out);
                element_types(t, out);
            }
        }
        Ty::Optional(t) => element_types(t, out),
        Ty::Result(t, e) => {
            element_types(t, out);
            element_types(e, out);
        }
        Ty::Class(_, args) => {
            for t in args {
                inline_types(t, out);
                element_types(t, out);
            }
        }
        // A signature only needs the names, but a call needs the types whole.
        Ty::Fn(sig) | Ty::LocalFn(sig) => {
            for t in sig.params.iter().chain([&*sig.ret]) {
                inline_types(t, out);
                element_types(t, out);
            }
        }
        _ => {}
    }
}

/// Objects, classes and interfaces that `ty` refers to, which a header can name
/// before they are defined.
fn referenced_types<'a>(ty: &'a Ty, out: &mut Vec<&'a str>) {
    match ty {
        Ty::Object(n) | Ty::Weak(n) | Ty::Interface(n) => out.push(n),
        Ty::Class(n, args) => {
            out.push(n);
            args.iter().for_each(|t| referenced_types(t, out));
        }
        Ty::Fn(sig) | Ty::LocalFn(sig) => {
            sig.params.iter().for_each(|t| referenced_types(t, out));
            referenced_types(&sig.ret, out);
        }
        Ty::List(t) | Ty::Set(t) | Ty::Optional(t) | Ty::Owned(t) | Ty::WeakClass(t) | Ty::Task(t) => {
            referenced_types(t, out)
        }
        Ty::Job(t) | Ty::Sink(t) => referenced_types(t, out),
        Ty::Map(a, b) | Ty::Result(a, b) | Ty::Stream(a, b) => {
            referenced_types(a, out);
            referenced_types(b, out);
        }
        _ => {}
    }
}

/// The files that define the objects and classes that the members of this
/// file's types refer to.
fn referenced_files(sym: &Symbols, program: &Program) -> BTreeSet<usize> {
    let mut names = Vec::new();
    for item in &program.items {
        let Item::Type(t) = item else { continue };
        let Some(info) = sym.types.get(&t.name.text) else {
            continue;
        };
        info.fields.iter().for_each(|f| referenced_types(&f.ty, &mut names));
        for m in info.methods.values().flatten() {
            m.params.iter().for_each(|p| referenced_types(&p.ty, &mut names));
            referenced_types(&m.ret, &mut names);
        }
        for s in info.signals.values().flatten() {
            s.params.iter().for_each(|p| referenced_types(&p.ty, &mut names));
        }
    }
    names
        .iter()
        .filter_map(|n| sym.types.get(*n))
        // An interface of the module is declared by every header of it.
        .filter(|t| !t.is_extern && t.kind != TypeKind::Interface && sym.is_own(t.def))
        .map(|t| t.def.file - sym.ctx.own.start)
        .collect()
}

/// The other headers that the header of file `index` pulls in before its own
/// types. moc and the QML type registration include a header on its own and
/// need what its members refer to whole. Two files can refer to each other, so
/// this is everything reachable, listed from the outside: each header still
/// includes first what it stores by value. Empty when those includes suffice.
fn module_includes(index: usize, stored: &[BTreeSet<usize>], referenced: &[BTreeSet<usize>]) -> BTreeSet<usize> {
    let mut seen = BTreeSet::from([index]);
    let mut stack = vec![index];
    let mut needed = false;
    while let Some(file) = stack.pop() {
        needed |= referenced[file].iter().any(|f| *f != file && !stored[file].contains(f));
        for next in stored[file].iter().chain(&referenced[file]) {
            if seen.insert(*next) {
                stack.push(*next);
            }
        }
    }
    seen.remove(&index);
    if !needed {
        seen.clear();
    }
    seen
}

fn stored_types(sym: &Symbols, name: &str) -> Vec<Ty> {
    if let Some(t) = sym.types.get(name) {
        return t.fields.iter().map(|f| f.ty.clone()).collect();
    }
    let cases = sym.enums.get(name).map(|e| e.cases.clone()).unwrap_or_default();
    cases.into_iter().flat_map(|c| c.fields).map(|(_, t)| t).collect()
}

/// For each file: the own files its header includes, what it declares ahead,
/// and the files of other modules it includes.
type HeaderOrder = (Vec<BTreeSet<usize>>, Vec<BTreeSet<String>>, Vec<BTreeSet<usize>>);

/// Files each header must include, and an error for value-type cycles. Only
/// what a header stores, or passes where C++ or moc needs the whole type, has to
/// come first. What a signature only names is included too, unless that would
/// be a cycle: then it is declared ahead, as the second list says.
fn header_order(sym: &Symbols, programs: &[Program], errors: &mut Vec<Diagnostic>) -> HeaderOrder {
    let base = sym.ctx.own.start;
    let mut includes: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); programs.len()];
    let mut named: Vec<Vec<(usize, String)>> = vec![Vec::new(); programs.len()];
    // Files of the modules used, which can never include one of these.
    let mut imports: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); programs.len()];
    // By position among the own files.
    let def_of = |name: &str| {
        let def = sym.def_of(name).filter(|d| sym.is_own(*d));
        def.map(|d| Span {
            file: d.file - base,
            ..d
        })
    };
    let imported = |name: &str| sym.def_of(name).filter(|d| !sym.is_own(*d)).map(|d| d.file);
    for (i, program) in programs.iter().enumerate() {
        for item in &program.items {
            let mut needed = Vec::new();
            // Stored types, and those a signature names.
            let mut types: Vec<Ty> = Vec::new();
            let mut passed: Vec<Ty> = Vec::new();
            match item {
                Item::Fn(f) => {
                    if let Some(m) = sym.functions.get(&f.name.text) {
                        for p in &m.params {
                            // A default value is written in the declaration.
                            let list = if p.optional { &mut types } else { &mut passed };
                            list.push(p.ty.clone());
                        }
                        passed.push(m.ret.clone());
                    }
                }
                Item::Test(_) => {}
                Item::Const(c) => passed.extend(sym.consts.get(&c.name.text).map(|c| c.ty.clone())),
                Item::Enum(e) => types.extend(stored_types(sym, &e.name.text)),
                Item::Type(t) => {
                    // An interface only declares what mentions its types.
                    if t.kind != TypeKind::Interface {
                        types.extend(stored_types(sym, &t.name.text));
                    }
                    if let Some(info) = sym.types.get(&t.name.text) {
                        needed.extend(info.base.clone());
                        let inits = info.inits.iter().map(|init| (&init.params, false, None));
                        let methods = info.methods.values().flatten().map(|m| {
                            // moc needs the types of slots and invokables.
                            let moc = t.kind == TypeKind::Object && (m.is_slot || m.is_invokable);
                            (&m.params, moc, Some(&m.ret))
                        });
                        let signals = info.signals.values().flatten().map(|s| (&s.params, true, None));
                        for (params, moc, ret) in inits.chain(methods).chain(signals) {
                            for p in params {
                                let list = if moc || p.optional { &mut types } else { &mut passed };
                                list.push(p.ty.clone());
                            }
                            let list = if moc { &mut types } else { &mut passed };
                            list.extend(ret.cloned());
                        }
                    }
                }
            }
            // The names in a function type are only passed.
            let without_fns = |t: &Ty| t.map(&|t| matches!(t, Ty::Fn(_) | Ty::LocalFn(_)).then_some(Ty::Unit));
            for ty in &types {
                let stored = without_fns(ty);
                inline_types(&stored, &mut needed);
                element_types(&stored, &mut needed);
            }
            let mut mentioned = Vec::new();
            for ty in passed.iter().chain(&types) {
                inline_types(ty, &mut mentioned);
                element_types(ty, &mut mentioned);
            }
            // Those of another module are included whole.
            let mut referred = Vec::new();
            passed
                .iter()
                .chain(&types)
                .for_each(|t| referenced_types(t, &mut referred));
            let interfaces = match item {
                Item::Type(t) => sym.types.get(&t.name.text).map(|t| t.interfaces.clone()),
                _ => None,
            };
            let all = needed.iter().chain(&mentioned).map(String::as_str).chain(referred);
            let all: Vec<&str> = all.chain(interfaces.iter().flatten().map(String::as_str)).collect();
            imports[i].extend(all.into_iter().filter_map(imported));
            includes[i].extend(
                needed
                    .iter()
                    .filter_map(|n| def_of(n))
                    .map(|d| d.file)
                    .filter(|f| *f != i),
            );
            named[i].extend(
                mentioned
                    .into_iter()
                    .filter_map(|n| def_of(&n).map(|d| (d.file, n)))
                    .filter(|(f, _)| *f != i),
            );
        }
    }
    for start in 0..programs.len() {
        let mut stack: Vec<usize> = includes[start].iter().copied().collect();
        let mut seen = HashSet::new();
        while let Some(f) = stack.pop() {
            if f == start {
                let names: Vec<String> = includes[start].iter().map(|f| sym.output_stem(base + *f)).collect();
                errors.push(Diagnostic::new(
                    format!(
                        "this file and `{}` use each other's value types; move the shared types into one file",
                        names.join("`, `")
                    ),
                    Span {
                        file: start,
                        start: 0,
                        end: 0,
                    },
                ));
                break;
            }
            if seen.insert(f) {
                stack.extend(&includes[f]);
            }
        }
    }
    // A conforming type derives from its interface. These cannot make a cycle
    // that matters, because interfaces come before the includes.
    for (i, program) in programs.iter().enumerate() {
        for item in &program.items {
            let Item::Type(t) = item else { continue };
            let interfaces = sym.types.get(&t.name.text).map(|t| t.interfaces.as_slice());
            for interface in interfaces.unwrap_or_default() {
                let file = def_of(interface).map(|d| d.file);
                includes[i].extend(file.filter(|f| *f != i));
            }
        }
    }
    let mut ahead = vec![BTreeSet::new(); programs.len()];
    for (i, names) in named.into_iter().enumerate() {
        for (file, name) in names {
            if reaches(&includes, file, i) {
                ahead[i].insert(name);
            } else {
                includes[i].insert(file);
            }
        }
    }
    (includes, ahead, imports)
}

/// Whether the header of file `from` includes that of `to`, at any depth.
fn reaches(includes: &[BTreeSet<usize>], from: usize, to: usize) -> bool {
    let mut seen = HashSet::new();
    let mut stack = vec![from];
    while let Some(f) = stack.pop() {
        if f == to {
            return true;
        }
        if seen.insert(f) {
            stack.extend(&includes[f]);
        }
    }
    false
}

/// A file whose declarations and bodies are lowered.
struct Unit<'a> {
    em: Emitter<'a>,
    decl_headers: BTreeSet<String>,
    has_qml: bool,
}

/// The methods whose call may run code that this module does not see, by name:
/// those of the modules it uses, in a named module those of an interface and
/// the `@virtual` ones, which an importer can write, and in a program compiled
/// for its tests those of an interface and every virtual one, which a test can.
fn foreign_calls(sym: &Symbols, programs: &[Program], virtuals: &HashSet<(String, String)>) -> HashSet<String> {
    let own = &sym.ctx.own;
    let theirs = sym
        .types
        .values()
        .filter(|t| !t.is_extern && !own.contains(&t.def.file));
    let mut out: HashSet<String> = theirs.flat_map(|t| t.methods.keys().cloned()).collect();
    if sym.ctx.open() {
        for item in programs.iter().flat_map(|p| &p.items) {
            let Item::Type(t) = item else { continue };
            let open = |m: &&FnDecl| {
                t.kind == TypeKind::Interface || m.is_override || m.attrs.iter().any(|a| a.name == "virtual")
            };
            out.extend(t.methods.iter().filter(open).map(|m| m.name.text.clone()));
        }
    }
    if sym.testing {
        out.extend(virtuals.iter().map(|(_, method)| method.clone()));
        let files = &sym.files[own.clone()];
        let interfaces = programs.iter().zip(files).filter(|(_, f)| !f.is_test);
        for item in interfaces.flat_map(|(p, _)| &p.items) {
            let Item::Type(t) = item else { continue };
            if t.kind == TypeKind::Interface {
                out.extend(t.methods.iter().map(|m| m.name.text.clone()));
            }
        }
    }
    out
}

/// What the module as a whole says about one of its files.
struct Parts<'a> {
    index: usize,
    stems: &'a [String],
    includes: &'a BTreeSet<usize>,
    /// Files of other modules that the declarations need.
    imports: &'a BTreeSet<usize>,
    ahead: &'a BTreeSet<String>,
    module: &'a BTreeSet<usize>,
    used_templates: &'a BTreeSet<String>,
    templated: &'a [bool],
}

fn export_header(module: &str) -> String {
    format!(
        "// Generated by cutec. Do not edit.\n#pragma once\n#include <QtCore/qglobal.h>\n\
         #if defined(CUTE_STATIC_{module})\n#  define CUTE_API_{module}\n\
         #elif defined(CUTE_BUILD_{module})\n#  define CUTE_API_{module} Q_DECL_EXPORT\n\
         #else\n#  define CUTE_API_{module} Q_DECL_IMPORT\n#endif\n"
    )
}

/// Stops the compiler with the name of the library to link, for every Qt module
/// that `headers` come from. Without it the program fails in the linker. Qt's
/// targets define `QT_<MODULE>_LIB` for whoever links them.
fn link_checks<'a>(headers: impl Iterator<Item = &'a String>) -> Vec<String> {
    let modules: BTreeSet<&str> = headers
        .filter_map(|h| h.split_once('/')?.0.strip_prefix("Qt"))
        .filter(|m| *m != "Core")
        .collect();
    modules
        .iter()
        .flat_map(|m| {
            [
                format!("#ifndef QT_{}_LIB", m.to_uppercase()),
                format!("#error \"this file uses Qt.{m}: add Qt6::{m} to target_link_libraries\""),
                "#endif".into(),
            ]
        })
        .collect()
}

/// The `#include` of the header of a file of a module that is used.
fn include_of(sym: &Symbols, file: usize) -> String {
    format!("#include \"{}.cute.h\"", sym.output_stem(file))
}

/// Includes of the template bodies of the modules in `used`.
fn template_includes(sym: &Symbols, used: &BTreeSet<String>) -> Vec<String> {
    let deps = sym.ctx.deps.iter().filter(|d| used.contains(&d.name));
    deps.flat_map(|d| d.facts.templates.iter())
        .map(|stem| format!("#include \"{stem}.cute.tpl.h\""))
        .collect()
}

fn render_file(sym: &Symbols, programs: &[Program], parts: Parts, unit: Unit) -> Output {
    let Unit {
        em,
        decl_headers,
        has_qml,
    } = unit;
    let index = parts.index;
    let file = sym.ctx.own.start + index;
    let stems = parts.stems;
    let stem = &stems[index];
    let namespace = sym.ctx.module.as_deref();
    let api = namespace.map(|m| format!("CUTE_API_{m} ")).unwrap_or_default();
    let source_name = std::path::Path::new(&sym.files[file].path)
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    let guard: String = stem
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_uppercase()
            } else {
                '_'
            }
        })
        .collect();
    let note = format!("// Generated by cutec from {source_name}. Do not edit.");
    let mut h = vec![note.clone()];
    if !parts.module.is_empty() {
        // The headers included here skip this part. moc reads the includes of
        // a header for macros, and would take this file's guard as defined.
        let marker = namespace.map_or_else(|| "CUTE_GEN_MODULE".into(), |m| format!("CUTE_GEN_MODULE_{m}"));
        h.push(format!("#if !defined({marker}) && !defined(Q_MOC_RUN)"));
        h.push(format!("#define {marker}"));
        h.extend(
            parts
                .module
                .iter()
                .map(|i| format!("#include \"{}.cute.h\"", stems[*i])),
        );
        h.push(format!("#undef {marker}"));
        h.push("#endif".into());
    }
    h.extend([
        format!("#ifndef CUTE_GEN_{guard}_H"),
        format!("#define CUTE_GEN_{guard}_H"),
        "#include \"cute/runtime.h\"".into(),
    ]);
    h.extend(decl_headers.iter().map(|p| format!("#include <{p}>")));
    if has_qml {
        h.push("#include <QtQml/qqmlregistration.h>".into());
    }
    if em.lw.uses_async {
        h.push("#include \"cute/async.h\"".into());
    }
    if em.lw.uses_qml_runtime {
        h.push("#include \"cute/qml.h\"".into());
    }
    // An application file never names a type of a test or helper file.
    let base = sym.ctx.own.start;
    let seen = |i: usize| !sym.files[base + i].is_test || sym.files[file].is_test;
    let visible = || programs.iter().enumerate().filter(|(i, _)| seen(*i));
    if let Some(module) = namespace {
        h.push(format!("#include \"{module}.export.h\""));
    }
    let constants = header_constants(sym, file, &em);
    let imports = parts.imports.iter().chain(&constants.imports);
    let imports: BTreeSet<usize> = imports.copied().collect();
    h.extend(imports.iter().map(|f| include_of(sym, *f)));
    let own_includes = parts
        .includes
        .iter()
        .map(|i| format!("#include \"{}.cute.h\"", stems[*i]));
    // Pointers and shared pointers only need the names.
    let mut names = Vec::new();
    for (i, program) in visible() {
        // Another header may have defined the type already, and C++ does not
        // take an export mark after that: only this file's own carry it.
        let api = if i == index { api.as_str() } else { "" };
        for item in &program.items {
            let Item::Type(t) = item else { continue };
            let name = decl_name(&t.name.text);
            match t.kind {
                TypeKind::Object => names.push(format!("class {api}{name};")),
                TypeKind::Class if t.type_params.is_empty() => names.push(format!("class {api}{name};")),
                TypeKind::Class => names.push(format!("{} class {name};", template_head(&t.type_params))),
                TypeKind::Interface => names.push(format!("struct {api}{name};")),
                TypeKind::Struct => {}
            }
        }
    }
    let open = namespace.map(|m| format!("namespace {m} {{"));
    let close = namespace.map(|m| format!("}} // namespace {m}"));
    if em.interfaces.is_empty() {
        h.extend(own_includes);
        h.push(String::new());
        h.extend(open.clone());
        h.extend(names);
        if !constants.decls.is_empty() {
            // Their types may be defined in a header that does not come first.
            h.extend(value_names(sym, visible(), index));
            h.extend(constants.decls);
        }
        h.push(String::new());
    } else {
        // A conforming type derives from its interface, so the interfaces of a
        // file come before what it includes: two files may refer to each other.
        // What an interface mentions is only declared by them.
        h.push(String::new());
        h.extend(open.clone());
        h.extend(names);
        h.extend(value_names(sym, visible(), index));
        h.extend(constants.decls);
        h.push(String::new());
        h.extend(em.interfaces);
        h.extend(close.clone());
        h.extend(own_includes);
        h.push(String::new());
        h.extend(open.clone());
    }
    for name in parts.ahead {
        let plain = sym.enums.get(name).is_some_and(|e| e.is_plain());
        let own = sym.def_of(name).is_some_and(|d| d.file == file);
        let api = if own { api.as_str() } else { "" };
        if sym.enums.contains_key(name) && plain {
            h.push(format!("enum class {};", decl_name(name)));
        } else if sym.enums.contains_key(name) || sym.types[name].kind == TypeKind::Struct {
            h.push(format!("struct {api}{};", decl_name(name)));
        }
    }
    if !parts.ahead.is_empty() {
        h.push(String::new());
    }
    // moc records types as they are written, and an importer writes them
    // without the leading `::`.
    let modules = sym.ctx.deps.iter().map(|d| d.name.as_str()).chain(namespace);
    let modules: Vec<&str> = modules.collect();
    let decls = em.decls.into_iter().map(|line| {
        modules
            .iter()
            .fold(line, |line, m| line.replace(&format!("::{m}::"), &format!("{m}::")))
    });
    h.extend(decls);
    h.extend(close.clone());
    h.push(format!("#endif // CUTE_GEN_{guard}_H"));
    let bodies: Vec<String> = em
        .lw
        .headers
        .iter()
        .filter(|h| !decl_headers.contains(*h))
        .map(|p| format!("#include <{p}>"))
        .collect();
    let mut templates = None;
    // In a named module the bodies are a file of their own, so that a change
    // to one recompiles only what instantiates a template. It is written when
    // there is none too: the build has to know every file it can get.
    if namespace.is_some() {
        let mut t = vec![note.clone(), "#pragma once".into()];
        if !em.templates.is_empty() {
            t.push(format!("#include \"{stem}.cute.h\""));
            let others = stems.iter().enumerate().filter(|(i, _)| *i != index);
            t.extend(others.map(|(_, s)| format!("#include \"{s}.cute.h\"")));
            t.extend(em.lw.used_files.iter().map(|f| include_of(sym, *f)));
            t.extend(template_includes(sym, &em.lw.used_templates));
            t.extend(bodies.clone());
            t.extend(open.clone());
            t.extend(em.templates);
            t.extend(close.clone());
        }
        templates = Some(print_lines(sym, file, &t, &format!("{stem}.cute.tpl.h")));
    } else if !em.templates.is_empty() {
        h.push(format!(
            "#if defined(CUTE_TEMPLATE_BODIES) && !defined(CUTE_GEN_{guard}_BODIES)"
        ));
        h.push(format!("#define CUTE_GEN_{guard}_BODIES"));
        // Other files of the module instantiate these too.
        h.extend(bodies.clone());
        h.extend(em.templates);
        h.push("#endif".into());
    }

    let mut c = vec![note];
    c.extend(link_checks(decl_headers.iter().chain(&em.lw.headers)));
    c.push(format!("#include \"{stem}.cute.h\""));
    // A file of the program is compiled the same with and without tests.
    let others = stems.iter().enumerate().filter(|(i, _)| *i != index && seen(*i));
    c.extend(others.map(|(_, s)| format!("#include \"{s}.cute.h\"")));
    c.extend(em.lw.used_files.iter().map(|f| include_of(sym, *f)));
    c.extend(bodies);
    c.extend(template_includes(sym, parts.used_templates));
    if namespace.is_some() {
        let generic = stems.iter().zip(parts.templated).filter(|(_, t)| **t);
        c.extend(generic.map(|(s, _)| format!("#include \"{s}.cute.tpl.h\"")));
    } else {
        // Template bodies need every class of the module to be complete.
        let generic_files: Vec<&String> = programs
            .iter()
            .zip(stems)
            .enumerate()
            .filter(|(i, _)| seen(*i))
            .map(|(_, pair)| pair)
            .filter(|(p, _)| {
                p.items.iter().any(|i| match i {
                    Item::Type(t) if t.kind == TypeKind::Interface => t.methods.iter().any(|m| m.body.is_some()),
                    Item::Type(t) => !t.type_params.is_empty(),
                    Item::Fn(f) => !f.type_params.is_empty(),
                    _ => false,
                })
            })
            .map(|(_, s)| s)
            .collect();
        if !generic_files.is_empty() {
            c.push("#define CUTE_TEMPLATE_BODIES".into());
            c.extend(generic_files.iter().map(|s| format!("#include \"{s}.cute.h\"")));
        }
    }
    c.push(String::new());
    // The test class is of the module, and Qt Test's `main` is not.
    let runner = em.defs.iter().position(|l| l == "QTEST_MAIN(CuteTests)");
    let mut defs = em.defs;
    let runner = runner.map(|at| defs.remove(at));
    c.extend(em.foreign);
    c.extend(open);
    c.extend(defs);
    c.extend(close);
    if let Some(runner) = runner {
        match namespace {
            Some(m) => c.push(format!("QTEST_MAIN({m}::CuteTests)")),
            None => c.push(runner),
        }
    }
    Output {
        stem: stem.clone(),
        header: print_lines(sym, file, &h, &format!("{stem}.cute.h")),
        source: print_lines(sym, file, &c, &format!("{stem}.cute.cpp")),
        templates,
    }
}

/// What the header of a file needs for the constants.
struct HeaderConstants {
    /// Declarations of the module's own: those of this file, and those that
    /// its declarations name.
    decls: Vec<String>,
    /// Files of other modules that declare a constant, or the type of one.
    imports: BTreeSet<usize>,
}

fn header_constants(sym: &Symbols, file: usize, em: &Emitter) -> HeaderConstants {
    let named = |call: &str| {
        let call = format!("{call}(");
        em.decls.iter().chain(&em.interfaces).any(|line| line.contains(&call))
    };
    let mut decls = Vec::new();
    let mut imports = BTreeSet::new();
    let mut all: Vec<&ConstInfo> = sym.consts.values().map(|c| &**c).collect();
    all.sort_by(|a, b| a.name.cmp(&b.name));
    for c in all {
        let call = sym.constant_ref(&c.name);
        let used = named(&call);
        if !sym.is_own(c.def) {
            if used {
                imports.insert(c.def.file);
            }
            continue;
        }
        if c.def.file != file && !used {
            continue;
        }
        decls.extend(em.lw.constants.get(&call).cloned());
        let mut types = Vec::new();
        referenced_types(&c.ty, &mut types);
        let theirs = types.iter().filter_map(|n| sym.def_of(n));
        imports.extend(theirs.filter(|d| !sym.is_own(*d)).map(|d| d.file));
    }
    HeaderConstants { decls, imports }
}

/// Indents by brace depth and turns source marks into `#line` directives.
fn print_lines(sym: &Symbols, file: usize, lines: &[String], out_name: &str) -> String {
    let file = &sym.files[file];
    let path = quote(&file.path);
    let mut out = String::new();
    let mut physical = 1usize;
    let mut depth = 0usize;
    // Wanted `.cute` line, and the line the compiler would assume.
    let mut wanted: Option<usize> = None;
    let mut assumed = 0usize;
    for line in lines.iter().flat_map(|l| l.split('\n')) {
        if let Some(offset) = line.strip_prefix(LINE_MARK) {
            wanted = offset.parse().ok().map(|o: usize| file.line(o));
            continue;
        }
        if line == LINE_RESET {
            if wanted.take().is_some() {
                out.push_str(&format!("#line {} {}\n", physical + 1, quote(out_name)));
                physical += 1;
            }
            continue;
        }
        if let Some(want) = wanted {
            if assumed != want {
                out.push_str(&format!("#line {want} {path}\n"));
                physical += 1;
                assumed = want;
            }
            assumed += 1;
        } else {
            assumed = 0;
        }
        let (opens, closes, leading) = braces(line);
        let indent = depth.saturating_sub(leading);
        let is_label = line.ends_with(':') && !line.contains(' ') || line.ends_with("Q_SLOTS:");
        if !line.is_empty() && !line.starts_with('#') {
            out.push_str(&"    ".repeat(if is_label { indent.saturating_sub(1) } else { indent }));
        }
        out.push_str(line);
        out.push('\n');
        physical += 1;
        depth = (depth + opens).saturating_sub(closes);
    }
    out
}

/// Counts `{`, `}` and leading `}` outside string literals.
fn braces(line: &str) -> (usize, usize, usize) {
    let (mut opens, mut closes, mut leading) = (0, 0, 0);
    let mut in_string = false;
    let mut chars = line.chars();
    let mut at_start = true;
    while let Some(c) = chars.next() {
        match c {
            '\\' if in_string => {
                chars.next();
            }
            '"' => in_string = !in_string,
            '{' if !in_string => opens += 1,
            '}' if !in_string => {
                closes += 1;
                if at_start {
                    leading += 1;
                }
            }
            _ => {}
        }
        if c != '}' {
            at_start = false;
        }
    }
    (opens, closes, leading)
}

/// The member names of the lists and maps that own objects.
fn owning_fields(fields: &[std::rc::Rc<Field>]) -> Vec<String> {
    fields
        .iter()
        .filter(|f| f.ty.owns_elements())
        .map(|f| f.getter.clone())
        .collect()
}

/// The fields of one class that go before it does.
#[derive(Default)]
struct Dropped {
    lists: Vec<String>,
    owned: Vec<String>,
    others: Vec<String>,
}

impl Dropped {
    fn is_empty(&self) -> bool {
        self.lists.is_empty() && self.owned.is_empty() && self.others.is_empty()
    }
}

/// Whether destroying a value of this type can run a `deinit`. A reference to
/// an object does not own it.
fn runs_code(sym: &Symbols, ty: &Ty, seen: &mut HashSet<String>) -> bool {
    match ty {
        Ty::Class(..) | Ty::Interface(_) | Ty::Fn(_) | Ty::Param(_) | Ty::Owned(_) => true,
        Ty::List(t) | Ty::Set(t) | Ty::Optional(t) => runs_code(sym, t, seen),
        Ty::Map(k, v) | Ty::Result(k, v) => runs_code(sym, k, seen) || runs_code(sym, v, seen),
        Ty::Struct(name) => {
            let fields = sym.types.get(name).filter(|t| !t.is_extern).map(|t| t.fields.clone());
            seen.insert(name.clone()) && fields.into_iter().flatten().any(|f| runs_code(sym, &f.ty, seen))
        }
        Ty::Enum(name) => {
            let cases = sym.enums.get(name).filter(|e| !e.is_extern).map(|e| e.cases.clone());
            let mut fields = cases.into_iter().flatten().flat_map(|c| c.fields);
            seen.insert(name.clone()) && fields.any(|(_, t)| runs_code(sym, &t, seen))
        }
        _ => false,
    }
}

/// Declares the structs and enums of the module without defining them.
fn value_names<'a>(sym: &Symbols, programs: impl Iterator<Item = (usize, &'a Program)>, index: usize) -> Vec<String> {
    let module = sym.ctx.module.as_deref();
    let exported = module.map(|m| format!("CUTE_API_{m} ")).unwrap_or_default();
    let items = programs.flat_map(|(i, p)| p.items.iter().map(move |item| (i, item)));
    items
        .filter_map(
            |(i, item)| match (item, if i == index { exported.as_str() } else { "" }) {
                (Item::Type(t), api) if t.kind == TypeKind::Struct => {
                    Some(format!("struct {api}{};", decl_name(&t.name.text)))
                }
                (Item::Enum(e), api) => sym.enums.get(&e.name.text).map(|info| {
                    let name = decl_name(&info.name);
                    if info.is_plain() {
                        format!("enum class {name};")
                    } else {
                        format!("struct {api}{name};")
                    }
                }),
                _ => None,
            },
        )
        .collect()
}

fn template_head(params: &[Name]) -> String {
    let params: Vec<String> = params.iter().map(|p| format!("class {}", p.text)).collect();
    format!("template <{}>", params.join(", "))
}

/// Defaults that can sit in the class body: no names, no statements.
/// The member that holds the body of an override of a `const` function of Qt.
fn const_body_name(name: &str) -> String {
    format!("cute_body_{name}")
}

fn is_constant(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Int(_) | ExprKind::Float(_) | ExprKind::Bool(_) | ExprKind::Null => true,
        ExprKind::Str(parts) => matches!(parts.as_slice(), [] | [StringPart::Lit(_)]),
        ExprKind::Neg(e) => is_constant(e),
        ExprKind::Array(items) => items.is_empty(),
        ExprKind::Map(items) => items.is_empty(),
        _ => false,
    }
}

/// A C++ narrow string literal.
fn c_string(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

/// The C++ type QML reads in place of one it cannot.
fn view_type(view: View) -> &'static str {
    match view {
        View::Variant => "QVariant",
        View::Map => "QVariantMap",
    }
}

enum Creation {
    /// The constructor of `init` already takes no arguments, or QML is not
    /// told about the type.
    AsDeclared,
    /// Every parameter has a default, or is a parent that may be null.
    WithDefaults(Vec<ParamInfo>),
    Never,
}

struct Adapted {
    ret: String,
    name: String,
    params: String,
    suffix: &'static str,
    body: Vec<String>,
}

struct Signature {
    ret: String,
    params: Vec<String>,
    suffix: &'static str,
}

impl<'a> Emitter<'a> {
    /// What exports a declaration from a named module's shared library.
    fn api(&self) -> String {
        let module = self.sym.ctx.module.as_deref();
        module.map(|m| format!("CUTE_API_{m} ")).unwrap_or_default()
    }

    /// Returns the Qt headers the declarations need, and whether QML is used.
    fn program(&mut self, program: &Program) -> (BTreeSet<String>, bool) {
        let mut values: Vec<(&str, &Item)> = Vec::new();
        let mut objects: Vec<&TypeDecl> = Vec::new();
        let mut classes: Vec<&TypeDecl> = Vec::new();
        let mut functions: Vec<&FnDecl> = Vec::new();
        let mut interfaces: Vec<&TypeDecl> = Vec::new();
        let mut constants: Vec<&ConstDecl> = Vec::new();
        for item in &program.items {
            match item {
                Item::Fn(f) => functions.push(f),
                Item::Const(c) => constants.push(c),
                Item::Test(_) => {}
                Item::Enum(e) => values.push((&e.name.text, item)),
                Item::Type(t) => match t.kind {
                    TypeKind::Interface => interfaces.push(&**t),
                    TypeKind::Struct => values.push((&t.name.text, item)),
                    TypeKind::Class => classes.push(t),
                    TypeKind::Object => objects.push(t),
                },
            }
        }
        for t in &interfaces {
            self.interface_decl(t);
        }
        for name in self.value_order(&values) {
            match values.iter().find(|(n, _)| *n == name).map(|(_, i)| *i) {
                Some(Item::Enum(e)) => self.enum_decl(e),
                Some(Item::Type(t)) => self.struct_decl(t),
                _ => {}
            }
        }
        for t in &classes {
            self.class_decl(t);
        }
        objects.sort_by_key(|t| (self.sym.ancestors(&t.name.text).len(), t.name.span.start));
        for t in &objects {
            self.object_decl(t);
        }
        for c in &constants {
            self.constant_decl(c);
        }
        let mut main = None;
        for f in &functions {
            if f.name.text == "main" {
                main = Some(*f);
            } else {
                self.free_function(f);
            }
        }
        // Everything so far that declarations mention belongs in the header;
        // bodies are lowered below and only affect the source file.
        let decl_headers = std::mem::take(&mut self.lw.headers);
        for t in &interfaces {
            self.interface_bodies(t);
        }
        for (_, item) in &values {
            if let Item::Type(t) = item {
                self.methods(t);
                self.forward_bodies(t);
            }
        }
        for t in &classes {
            self.class_bodies(t);
            self.forward_bodies(t);
        }
        for t in &objects {
            self.object_bodies(t);
            self.forward_bodies(t);
        }
        for c in &constants {
            self.constant_body(c);
        }
        for f in functions.iter().filter(|f| f.name.text != "main") {
            self.free_function_body(f);
        }
        if let Some(f) = main {
            let kept = self.defs.len();
            self.main_function(f);
            // Checked like any other code, but a test brings its own `main`.
            if self.testing {
                self.defs.truncate(kept);
            }
        }
        let has_qml = objects.iter().any(|t| attr(&t.attrs, "qml").is_some());
        (decl_headers, has_qml)
    }

    /// Definition order for structs and enums that contain each other.
    fn value_order(&mut self, values: &[(&str, &Item)]) -> Vec<String> {
        fn visit(
            em: &mut Emitter,
            name: &str,
            local: &HashSet<&str>,
            state: &mut HashMap<String, bool>,
            path: &mut Vec<String>,
            out: &mut Vec<String>,
        ) {
            match state.get(name) {
                Some(true) => return,
                Some(false) => {
                    let def = em
                        .sym
                        .types
                        .get(name)
                        .map(|t| t.def)
                        .or_else(|| em.sym.enums.get(name).map(|e| e.def));
                    if let Some(def) = def {
                        let message = format!("`{name}` contains itself; use a `class` or a list to break the cycle");
                        em.lw.error(message, def);
                    }
                    return;
                }
                None => {}
            }
            state.insert(name.to_string(), false);
            path.push(name.to_string());
            let (mut inline, mut elements) = (Vec::new(), Vec::new());
            for ty in stored_types(em.sym, name) {
                inline_types(&ty, &mut inline);
                element_types(&ty, &mut elements);
            }
            for dep in inline.iter().filter(|d| local.contains(d.as_str())) {
                visit(em, dep, local, state, path, out);
            }
            for dep in elements.iter().filter(|d| local.contains(d.as_str())) {
                // A list of itself is fine; only visit what is not open yet.
                if !state.contains_key(dep.as_str()) {
                    visit(em, dep, local, state, path, out);
                }
            }
            path.pop();
            state.insert(name.to_string(), true);
            out.push(name.to_string());
        }
        let local: HashSet<&str> = values.iter().map(|(n, _)| *n).collect();
        let mut state = HashMap::new();
        let mut out = Vec::new();
        for (name, _) in values {
            visit(self, name, &local, &mut state, &mut Vec::new(), &mut out);
        }
        // Mutual recursion through lists needs the names up front.
        for name in &out {
            let is_struct = self.sym.types.contains_key(name);
            if is_struct || self.sym.enums.get(name).is_some_and(|e| !e.is_plain()) {
                let api = self.api();
                self.decls.push(format!("struct {api}{};", decl_name(name)));
            }
        }
        out
    }

    fn enum_decl(&mut self, e: &EnumDecl) {
        let Some(info) = self.sym.enums.get(&e.name.text) else {
            return;
        };
        let name = decl_name(&info.name);
        if info.is_plain() {
            let cases: Vec<String> = info.cases.iter().map(|c| cpp_name(&c.name)).collect();
            self.decls
                .push(format!("enum class {name} {{ {} }};", cases.join(", ")));
            if self.sym.uses_qml {
                // How many cases there are, to check the numbers QML passes.
                self.decls.push(format!(
                    "constexpr int cute_cases({name}) {{ return {}; }}",
                    cases.len()
                ));
            }
            self.decls.push(String::new());
            return;
        }
        let api = self.api();
        self.decls.push(format!("struct {api}{name} {{"));
        for case in &info.cases {
            let fields: Vec<(String, Ty)> = case.fields.iter().map(|(n, t)| (cpp_name(n), t.clone())).collect();
            self.value_struct(&case_name(&info.name, &case.name), &fields, &[], &[], "");
        }
        let names: Vec<String> = info.cases.iter().map(|c| case_name(&info.name, &c.name)).collect();
        self.decls
            .push(format!("std::variant<{}> cute_data;", names.join(", ")));
        self.decls.push(format!(
            "friend bool operator==(const {name} &a, const {name} &b) {{ return a.cute_data == b.cute_data; }}"
        ));
        if self.sym.is_hashable(&Ty::Enum(info.name.clone()), &mut HashSet::new()) {
            self.decls
                .push(format!("friend size_t qHash(const {name} &v, size_t seed = 0) {{"));
            self.decls
                .push("const auto one = [seed](const auto &c) { return qHash(c, seed); };".into());
            self.decls
                .push("return qHashMulti(seed, v.cute_data.index(), std::visit(one, v.cute_data));".into());
            self.decls.push("}".into());
        }
        self.decls.push("};".into());
        self.decls.push(String::new());
    }

    /// `zero` is the initialiser of the fields. The case structs of an enum have
    /// none: Clang cannot use it before the end of the enclosing class, and
    /// `std::variant` clears its first alternative anyway.
    fn value_struct(&mut self, name: &str, fields: &[(String, Ty)], head: &[String], methods: &[String], zero: &str) {
        // A case struct of an enum is nested, and shares what its enum has.
        let api = if zero.is_empty() { String::new() } else { self.api() };
        self.decls.push(format!("struct {api}{name} {{"));
        self.decls.extend_from_slice(head);
        for (field, ty) in fields {
            let cpp = self.lw.cpp(ty);
            let empty = !zero.is_empty() && *ty == Ty::String;
            let zero = if empty {
                format!("{{{EMPTY_TEXT}}}")
            } else {
                zero.to_string()
            };
            self.decls.push(format!("{cpp} {field}{zero};"));
        }
        self.decls.extend_from_slice(methods);
        let has_hash = |t: &Ty| self.sym.is_hashable(t, &mut HashSet::new());
        if fields.is_empty() {
            self.decls.push(format!(
                "friend size_t qHash(const {name} &, size_t seed = 0) {{ return seed; }}"
            ));
        } else if fields.iter().all(|(_, t)| has_hash(t)) {
            let list: Vec<String> = fields.iter().map(|(f, _)| format!("v.{f}")).collect();
            self.decls.push(format!(
                "friend size_t qHash(const {name} &v, size_t seed = 0) {{ return qHashMulti(seed, {}); }}",
                list.join(", ")
            ));
        }
        if fields.is_empty() {
            self.decls.push(format!(
                "friend bool operator==(const {name} &, const {name} &) {{ return true; }}"
            ));
        } else {
            let tests: Vec<String> = fields
                .iter()
                .map(|(f, _)| format!("cute::same(a.{f}, b.{f})"))
                .collect();
            self.decls.push(format!(
                "friend bool operator==(const {name} &a, const {name} &b) {{ return {}; }}",
                tests.join(" && ")
            ));
        }
        self.decls.push("};".into());
    }

    fn struct_decl(&mut self, t: &TypeDecl) {
        let Some(info) = self.sym.types.get(&t.name.text) else {
            return;
        };
        let fields: Vec<(String, Ty)> = info.fields.iter().map(|f| (f.getter.clone(), f.ty.clone())).collect();
        let mut methods: Vec<String> = t.methods.iter().map(|m| self.prototype(t, m)).collect();
        methods.extend(self.forward_decls(t));
        let head = if self.qml.structs.contains(&t.name.text) {
            let public = info.fields.iter().filter(|f| !f.is_private);
            let public: Vec<(String, Ty)> = public.map(|f| (f.getter.clone(), f.ty.clone())).collect();
            self.gadget(&t.name.text, &public, &mut methods)
        } else {
            Vec::new()
        };
        self.value_struct(&decl_name(&t.name.text), &fields, &head, &methods, "{}");
        self.decls.push(String::new());
    }

    /// What makes the fields of a struct readable from QML: the lines for the
    /// start of the struct, and accessors added to `methods`.
    fn gadget(&mut self, name: &str, fields: &[(String, Ty)], methods: &mut Vec<String>) -> Vec<String> {
        let mut head = vec!["Q_GADGET".to_string()];
        for (field, ty) in fields {
            let accessor = format!("cute_qml_{field}");
            let mut write = String::new();
            let (qt, body) = match (ty, qml::stored_view(ty)) {
                (Ty::Weak(n), _) => (format!("{}*", self.lw.use_type(n)), format!("{field}.data()")),
                (_, Some(view)) => {
                    // Nullable values and maps stay read-only in a struct.
                    if qml::view(ty).is_none() {
                        let cpp = self.lw.cpp(ty);
                        let what = c_string(&format!("{name}.{field}"));
                        methods.push(format!(
                            "void cute_qml_set_{field}(const QVariant &value) {{ {cpp} out{{}}; if (cute::from_qml(value, out, {what})) {field} = std::move(out); }}"
                        ));
                        write = format!(" WRITE cute_qml_set_{field}");
                    }
                    (view_type(view).to_string(), self.qml_value(field))
                }
                _ => {
                    head.push(format!("Q_PROPERTY({} {field} MEMBER {field})", self.lw.cpp(ty)));
                    continue;
                }
            };
            head.push(format!("Q_PROPERTY({qt} {field} READ {accessor}{write})"));
            methods.push(format!("{qt} {accessor}() const {{ return {body}; }}"));
        }
        // `Q_GADGET` leaves the struct private.
        head.push("public:".into());
        head
    }

    fn qml_value(&mut self, value: &str) -> String {
        self.lw.uses_qml_runtime = true;
        format!("cute::to_qml({value})")
    }

    fn enter(&mut self, t: &TypeDecl) {
        self.lw.ctx.self_ty = Some(t.name.text.clone());
        self.lw.ctx.unchecked = attr(&t.attrs, UNCHECKED).is_some();
        self.lw.ctx.marker = resolve::local(&t.name.text).to_string();
        self.lw.ctx.type_params = t.type_params.iter().map(|p| p.text.clone()).collect();
        let defs = t.type_params.iter().map(|p| (p.text.clone(), p.span));
        self.lw.ctx.param_defs = defs.collect();
    }

    /// Says whose body is lowered next, when it is a generic one.
    fn owned_by(&mut self, t: &TypeDecl, member: &str) {
        let generic = !t.type_params.is_empty();
        self.lw.ctx.owner = generic.then(|| Body::member(&t.name.text, member));
    }

    fn leave(&mut self) {
        self.lw.ctx = Default::default();
        self.lw.bound.clear();
    }

    fn method_info(&self, t: &TypeDecl, m: &FnDecl) -> Option<Method> {
        let own = self.sym.types.get(&t.name.text)?.methods.get(&m.name.text)?;
        own.first().map(|m| (**m).clone())
    }

    /// The C++ type of a parameter or result of the method.
    fn method_type(&mut self, info: &Method, ty: &Ty) -> String {
        if info.raw_lists {
            self.lw.cpp_raw(ty)
        } else {
            self.lw.cpp(ty)
        }
    }

    fn method_return(&mut self, info: &Method, ty: &Ty) -> String {
        // Qt and QML cannot take the result of an `async fn`.
        if info.raw_lists && !info.is_async {
            self.lw.cpp_raw(ty)
        } else {
            self.lw.cpp_return(ty, info.raw_return)
        }
    }

    fn signature(&mut self, info: &Method) -> Signature {
        let ret = self.method_return(info, &info.ret);
        // Also for a requirement of an interface, which has no body to say so.
        self.lw.uses_async |= info.is_async;
        Signature {
            ret: if info.is_async {
                format!("QCoro::Task<{ret}>")
            } else {
                ret
            },
            params: info
                .params
                .iter()
                .map(|p| {
                    let ty = self.method_type(info, &p.ty);
                    // What cannot be copied stays with the caller.
                    if self.sym.is_move_only(&p.ty) {
                        format!("const {ty} &{}", cpp_name(&p.name))
                    } else {
                        format!("{ty} {}", cpp_name(&p.name))
                    }
                })
                .collect(),
            suffix: if info.is_const { " const" } else { "" },
        }
    }

    fn prototype(&mut self, t: &TypeDecl, m: &FnDecl) -> String {
        let Some(info) = self.method_info(t, m) else {
            return String::new();
        };
        if info.is_async {
            self.lw.uses_async = true;
            if attr(&m.attrs, "invokable").is_some() {
                let message = "QML cannot wait for an `async fn`; make it a plain `fn` that reports through a signal";
                self.lw.error(message, m.name.span);
            }
        }
        let adapted = self.adapted(t, &info.name);
        let name = if adapted {
            qml::method_name(&info.name)
        } else {
            cpp_name(&info.name)
        };
        let invokable = if attr(&m.attrs, "invokable").is_some() && !adapted {
            "Q_INVOKABLE "
        } else {
            ""
        };
        if m.is_override {
            if let Some((base, params)) = self.override_target(t, m, &info) {
                let mut ret = self.method_return(&info, &base.ret);
                if info.is_async {
                    ret = format!("QCoro::Task<{ret}>");
                }
                // As the signature names them.
                let args: Vec<String> = params
                    .iter()
                    .map(|p| p.rsplit([' ', '&', '*']).next().unwrap_or_default())
                    .map(|name| format!("std::move({name})"))
                    .collect();
                let params = params.join(", ");
                if !base.is_const {
                    return format!("{invokable}{ret} {name}({params}) override;");
                }
                // A method of a Cute object may change it, so the body is a
                // plain member and the `const` function Qt calls forwards to it.
                let class = decl_name(&t.name.text);
                let body = const_body_name(&name);
                let args = args.join(", ");
                return format!(
                    "{invokable}{ret} {name}({params}) const override {{ return const_cast<{class} *>(this)->{body}({args}); }}\n{ret} {body}({params});"
                );
            }
            return String::new();
        }
        let sig = self.signature(&info);
        let is_virtual = info.is_virtual || self.virtuals.contains(&(t.name.text.clone(), info.name.clone()));
        // An adapted method has another name, which no interface has.
        let mark = if adapted { "" } else { self.override_mark(t, m) };
        format!(
            "{invokable}{}{} {name}({}){}{mark};",
            if is_virtual { "virtual " } else { "" },
            sig.ret,
            sig.params.join(", "),
            sig.suffix
        )
    }

    fn adapted(&self, t: &TypeDecl, method: &str) -> bool {
        let key = (t.name.text.clone(), method.to_string());
        self.qml.methods.contains_key(&key)
    }

    /// The method QML calls for an adapted one that `t` declares: it converts
    /// what it is given and calls the Cute implementation. `None` when there is
    /// none to declare here.
    fn adapter(&mut self, t: &TypeDecl, m: &FnDecl) -> Option<Adapted> {
        let key = (t.name.text.clone(), m.name.text.clone());
        let adapter = self.qml.methods.get(&key)?.clone()?;
        let mut info = self.method_info(t, m)?;
        if m.is_override {
            // Numbers take the width of the method that is overridden.
            let errors = self.lw.errors.len();
            let target = self.override_target(t, m, &info);
            self.lw.errors.truncate(errors);
            let (base, _) = target?;
            for (own, base) in info.params.iter_mut().zip(&base.params) {
                own.ty = base.ty.clone();
            }
            info.ret = base.ret;
            info.is_const = base.is_const;
        }
        self.lw.uses_qml_runtime = true;
        let ret = match qml::view(&info.ret) {
            Some(view) => view_type(view).to_string(),
            None => self.method_type(&info, &info.ret),
        };
        let failed = if info.ret == Ty::Unit { "return;" } else { "return {};" };
        let mut params = Vec::new();
        let mut args = Vec::new();
        let mut body = Vec::new();
        for (p, converted) in info.params.iter().zip(adapter.converted) {
            let name = cpp_name(&p.name);
            let ty = self.method_type(&info, &p.ty);
            if converted {
                params.push(format!("const QVariant &{name}"));
                let what = format!("{}.{}: parameter `{}`", t.name.text, m.name.text, p.name);
                body.extend(self.convert(&p.ty, &name, &what, "this", failed));
                args.push(format!("std::move(cute_in_{name})"));
            } else {
                params.push(format!("{ty} {name}"));
                args.push(name);
            }
        }
        let call = format!("{}({})", qml::method_name(&m.name.text), args.join(", "));
        body.push(match (&info.ret, qml::view(&info.ret)) {
            (Ty::Unit, _) => format!("{call};"),
            (_, Some(_)) => format!("return {};", self.qml_value(&call)),
            _ => format!("return {call};"),
        });
        Some(Adapted {
            ret,
            name: cpp_name(&m.name.text),
            params: params.join(", "),
            suffix: if info.is_const { " const" } else { "" },
            body,
        })
    }

    /// Statements that make `cute_in_<name>` from the `QVariant` of QML, or
    /// report the value to QML and leave.
    fn convert(&mut self, ty: &Ty, name: &str, what: &str, object: &str, leave: &str) -> Vec<String> {
        self.lw.uses_qml_runtime = true;
        // What QML passes holds plain pointers.
        let cpp = self.lw.cpp_raw(ty);
        let nulls = qml::has_nullable_objects(ty);
        vec![
            format!("{cpp} cute_in_{name}{{}};"),
            format!("if (!cute::from_variant({name}, cute_in_{name}, {nulls})) {{"),
            format!("cute::refuse({object}, {}, {name});", c_string(what)),
            leave.to_string(),
            "}".into(),
        ]
    }

    /// The method an `override fn` replaces and its exact C++ parameters.
    /// `None` when there is none, or when the types differ; both are reported.
    /// The module of the method that `ty` would override, when that does not
    /// allow it.
    fn closed_method(&self, ty: &str, method: &str) -> Option<String> {
        let ancestors = self.sym.ancestors(ty);
        let mut found = ancestors.iter().skip(1).filter(|a| a.methods.contains_key(method));
        let nearest = found.find(|a| !a.is_extern)?;
        let module = self.sym.module_of(&nearest.name)?;
        let open = ancestors.iter().skip(1).any(|a| {
            let declared = a.methods.get(method).into_iter().flatten();
            let interfaces = a.interfaces.iter().filter_map(|i| self.sym.types.get(i));
            declared.into_iter().any(|b| b.is_virtual) || interfaces.into_iter().any(|i| i.methods.contains_key(method))
        });
        (!open).then(|| module.to_string())
    }

    fn override_target(&mut self, t: &TypeDecl, m: &FnDecl, info: &Method) -> Option<(Method, Vec<String>)> {
        let bases: Vec<Method> = self
            .sym
            .ancestors(&t.name.text)
            .iter()
            .skip(1)
            .flat_map(|a| a.methods.get(&m.name.text).cloned().unwrap_or_default())
            .map(|m| (*m).clone())
            .filter(|b| b.is_virtual || !b.is_extern)
            .collect();
        // What another module has does not become virtual for an override
        // that it cannot know about.
        if let Some(module) = self.closed_method(&t.name.text, &m.name.text) {
            let message = format!(
                "`{}` of module `{module}` is not `@virtual`, so it cannot be overridden here",
                m.name.text
            );
            self.lw.error(message, m.name.span);
            return None;
        }
        if bases.is_empty() {
            let message = format!("`{}` does not override anything in the base types", m.name.text);
            self.lw.error(message, m.name.span);
            return None;
        }
        let matching = bases.iter().find(|b| {
            b.params.len() == info.params.len()
                && b.params
                    .iter()
                    .zip(&info.params)
                    .all(|(b, own)| same_shape(&b.ty, &own.ty))
        });
        let Some(mut base) = matching.cloned() else {
            let list: Vec<String> = bases[0]
                .params
                .iter()
                .map(|p| match p.ty {
                    Ty::Fn(_) => format!("@stored {}", p.ty),
                    _ => p.ty.to_string(),
                })
                .collect();
            self.lw.error(
                format!(
                    "`{}` must take ({}) to override `{}.{}`",
                    m.name.text,
                    list.join(", "),
                    bases[0].owner,
                    m.name.text
                ),
                m.name.span,
            );
            return None;
        };
        // Qt's `const` and `const &` hold for an override of a Cute override too.
        let same: Vec<&Method> = bases
            .iter()
            .filter(|b| b.params.len() == info.params.len())
            .filter(|b| {
                b.params
                    .iter()
                    .zip(&info.params)
                    .all(|(b, own)| same_shape(&b.ty, &own.ty))
            })
            .collect();
        base.is_const = same.iter().any(|b| b.is_const);
        base.const_cast = same.iter().any(|b| b.const_cast);
        for (i, p) in base.params.iter_mut().enumerate() {
            p.by_ref = same.iter().any(|b| b.params[i].by_ref);
            if same.iter().any(|b| b.params[i].pass == Pass::Pointer) {
                p.pass = Pass::Pointer;
            }
        }
        let gives_away = base.ret_ownership != Ownership::Borrowed;
        if info.is_async && !base.is_async {
            let message = format!(
                "`{}` cannot be `async`: the caller of the method it overrides does not wait",
                m.name.text
            );
            self.lw.error(message, m.name.span);
            return None;
        }
        if !same_shape(&base.ret, &info.ret)
            || base.is_async != info.is_async
            || gives_away != (info.ret_ownership != Ownership::Borrowed)
        {
            self.lw.error(
                format!(
                    "`{}` must return `{}{}` like the method it overrides",
                    m.name.text,
                    if gives_away { "owned " } else { "" },
                    base.ret
                ),
                m.name.span,
            );
            return None;
        }
        let params = base
            .params
            .iter()
            .zip(&info.params)
            .map(|(b, own)| {
                let ty = self.method_type(info, &b.ty);
                if through_const_pointer(b, base.const_cast) {
                    // `ty` is a pointer already when the value is an object.
                    let star = if b.pass == Pass::Pointer { "*" } else { "" };
                    format!("const {ty}{star} {}", const_name(&own.name))
                } else if b.by_ref || self.sym.is_move_only(&b.ty) {
                    format!("const {ty} &{}", cpp_name(&own.name))
                } else {
                    format!("{ty} {}", cpp_name(&own.name))
                }
            })
            .collect();
        Some((base, params))
    }

    // ----- bodies -----

    /// Emits the bodies of a struct's or class's methods.
    fn methods(&mut self, t: &TypeDecl) {
        self.enter(t);
        for m in &t.methods {
            self.method_body(t, m);
        }
        self.leave();
    }

    fn method_body(&mut self, t: &TypeDecl, m: &FnDecl) {
        let Some(info) = self.method_info(t, m) else { return };
        let Some(body) = &m.body else {
            self.lw.error(format!("`{}` needs a body", m.name.text), m.name.span);
            return;
        };
        self.owned_by(t, &m.name.text);
        self.lw.job = Some(Default::default());
        let of_type = self.lw.ctx.unchecked;
        self.lw.ctx.unchecked |= attr(&m.attrs, UNCHECKED).is_some();
        let mut params = info.params.clone();
        let mut ret = info.ret.clone();
        let mut suffix = if info.is_const { " const" } else { "" };
        let mut by_ref = vec![false; params.len()];
        // Parameters that Qt passes as pointers and the body owns.
        let mut adopted = Vec::new();
        let mut forwarded = false;
        // Parameters that Qt passes through a pointer to const.
        let mut consts = Vec::new();
        // Parameters that Qt's method takes over.
        let mut taken_over = Vec::new();
        if m.is_override {
            for (i, (own, written)) in params.iter_mut().zip(&m.params).enumerate() {
                if own.transfer && written.ty.kind == RefKind::Owned {
                    own.ty = Ty::Owned(Box::new(own.ty.clone()));
                    adopted.push(i);
                }
            }
            let errors = self.lw.errors.len();
            let target = self.override_target(t, m, &info);
            // The declaration already reported any mismatch.
            self.lw.errors.truncate(errors);
            if let Some((base, _)) = target {
                taken_over = (0..base.params.len()).filter(|i| base.params[*i].transfer).collect();
                consts = (0..base.params.len())
                    .filter(|i| through_const_pointer(&base.params[*i], base.const_cast))
                    .map(|i| (i, base.params[i].pass == Pass::Pointer))
                    .collect();
                for ((own, base), by_ref) in params.iter_mut().zip(&base.params).zip(&mut by_ref) {
                    if own.ty.is_int() || own.ty.is_float() {
                        own.ty = base.ty.clone();
                    }
                    *by_ref = base.by_ref;
                }
                if ret.is_int() || ret.is_float() {
                    ret = base.ret.clone();
                }
                forwarded = base.is_const;
                suffix = "";
            }
        }
        if m.is_slot && matches!(ret, Ty::Result(..)) {
            let message = "a slot cannot return a `Result`: handle the error inside";
            self.lw.error(message, m.name.span);
        }
        let releases = info.ret_ownership != Ownership::Borrowed;
        let body_ret = if releases {
            ret.clone().owned_result()
        } else {
            ret.clone()
        };
        self.lw.ctx.releases_ret = releases;
        let qml = self.sym.uses_qml && self.sym.qml_callable(&t.name.text, &m.name.text);
        self.lw.ctx.gives_ret = releases && qml;
        self.lw.ctx.keeps_ret =
            !releases && qml && matches!(ret, Ty::Object(_) | Ty::Optional(_) | Ty::List(_) | Ty::Map(..));
        self.lw.ctx.checked_ret = !info.raw_return;
        self.lw.ctx.raw_ret = info.raw_lists && !info.is_async;
        self.body_name = m.name.text.clone();
        let (mut body, mut plist) = self.function_body(&m.params, &params, &body_ret, info.is_async, body, m.name.span);
        if let Some(written) = &m.body {
            let key = crate::background::BodyKey {
                owner: Some(t.name.text.clone()),
                name: m.name.text.clone(),
            };
            self.job_summary(key, m, &info, written);
        }
        self.lw.ctx.raw_ret = false;
        self.lw.ctx.releases_ret = false;
        self.lw.ctx.checked_ret = false;
        self.lw.ctx.keeps_ret = false;
        self.lw.ctx.gives_ret = false;
        if info.raw_lists {
            let types: Vec<Ty> = params.iter().map(|p| p.ty.clone()).collect();
            let converted = self.lw.convert_params(&mut plist, &types);
            body.splice(0..0, converted);
        }
        for ((text, param), by_ref) in plist.iter_mut().zip(&params).zip(by_ref) {
            if by_ref {
                let ty = self.method_type(&info, &param.ty);
                *text = text.replacen(&format!("{ty} "), &format!("const {ty} &"), 1);
            }
        }
        let handovers = self.handovers(&plist, &params, &taken_over);
        body.splice(0..0, handovers);
        let unpacked = self.const_params(&mut plist, &params, &info, &consts);
        body.splice(0..0, unpacked);
        // Slots of a type that QML cannot reach are only called from C++.
        let wrapped = self.adopt_params(&mut plist, &params, &adopted);
        body.splice(0..0, wrapped);
        let from_qml = self.sym.is_invokable(&t.name.text, &m.name.text)
            || self.qml.objects.contains(&t.name.text) && self.sym.qml_callable(&t.name.text, &m.name.text);
        if from_qml {
            let names: Vec<String> = plist
                .iter()
                .map(|p| p.rsplit(' ').next().unwrap_or_default().to_string())
                .collect();
            let checks = self.null_checks(t, &m.name, &params, &names);
            body.splice(0..0, checks);
        }
        let mut cpp_ret = self.method_return(&info, &ret);
        if info.is_async {
            cpp_ret = format!("QCoro::Task<{cpp_ret}>");
        }
        let class = qualified(t);
        let name = if self.adapted(t, &m.name.text) {
            qml::method_name(&m.name.text)
        } else {
            cpp_name(&m.name.text)
        };
        let name = if forwarded { const_body_name(&name) } else { name };
        let head = format!("{cpp_ret} {class}::{name}({}){suffix} {{", plist.join(", "));
        if m.is_override && self.sym.is_item_class(&t.name.text) {
            let item = self
                .sym
                .ancestors(&t.name.text)
                .iter()
                .any(|a| a.name == "QGraphicsItem");
            let line = if item && m.name.text == "paint" {
                IN_PAINT
            } else {
                IN_ITEM
            };
            if item && m.name.text == "sceneEventFilter" {
                let watched = plist.first().and_then(|p| p.rsplit(' ').next());
                let watched = watched.unwrap_or_default();
                body.insert(
                    0,
                    format!("const cute::Filtering<QGraphicsItem> cute_filtering(this, {watched});"),
                );
                body.insert(1, "return cute_filtering.end([&]() -> bool {".into());
                body.push("}());".into());
            }
            body.insert(0, line.into());
        }
        self.define(t, head, body);
        if let Some(a) = self.adapter(t, m) {
            let head = format!("{} {class}::{}({}){} {{", a.ret, a.name, a.params, a.suffix);
            self.define(t, head, a.body);
        }
        self.lw.ctx.unchecked = of_type;
    }

    /// An override of a method that takes a layout item over, borrowing it: the
    /// method passes it on, which must not count as a second owner.
    fn handovers(&mut self, plist: &[String], params: &[ParamInfo], taken_over: &[usize]) -> Vec<String> {
        let mut lines = Vec::new();
        for i in taken_over {
            let (Some(text), Some(param)) = (plist.get(*i), params.get(*i)) else {
                continue;
            };
            let layout_item = param
                .ty
                .non_null()
                .unwrap_or_else(|| param.ty.clone())
                .object()
                .is_some_and(|class| {
                    !self.sym.is_qobject(class) && self.sym.ancestors(class).iter().any(|a| a.name == "QLayoutItem")
                });
            // An `owned` parameter is a new owner, which may give it on.
            if matches!(param.ty, Ty::Owned(_)) || !layout_item {
                continue;
            }
            if let Some((_, name)) = text.rsplit_once(' ') {
                lines.push(format!("const cute::Handover cute_handover{i}({name});"));
            }
        }
        lines
    }

    /// The parameters that arrive as pointers to const: the signature takes
    /// the pointer, and the body begins with what the parameter list declared,
    /// a copy of the value or the object without `const`.
    fn const_params(
        &mut self,
        plist: &mut [String],
        params: &[ParamInfo],
        info: &Method,
        consts: &[(usize, bool)],
    ) -> Vec<String> {
        let mut lines = Vec::new();
        for (i, value) in consts {
            let (Some(text), Some(param)) = (plist.get_mut(*i), params.get(*i)) else {
                continue;
            };
            let Some((_, name)) = text.rsplit_once(' ') else {
                continue;
            };
            let name = name.to_string();
            let ty = self.method_type(info, &param.ty);
            let from = const_name(&name);
            let declared = std::mem::take(text);
            if *value {
                lines.push(format!("{declared} = {from} ? *{from} : {ty}{{}};"));
                *text = format!("const {ty} *{from}");
            } else {
                lines.push(format!("{declared} = const_cast<{ty}>({from});"));
                *text = format!("const {ty} {from}");
            }
        }
        lines
    }

    /// Makes the parameters at `adopted` plain pointers in the signature and
    /// gives each an owner for the body.
    fn adopt_params(&mut self, plist: &mut [String], params: &[ParamInfo], adopted: &[usize]) -> Vec<String> {
        let mut lines = Vec::new();
        for i in adopted {
            let (Some(text), Some(param)) = (plist.get_mut(*i), params.get(*i)) else {
                continue;
            };
            let Ty::Owned(object) = &param.ty else { continue };
            let Some(class) = object
                .non_null()
                .as_ref()
                .unwrap_or(object)
                .object()
                .map(str::to_string)
            else {
                continue;
            };
            let class = self.lw.use_type(&class);
            let name = text.rsplit([' ', '*']).next().unwrap_or_default().to_string();
            *text = format!("{class} *cute_given_{name}");
            if matches!(**object, Ty::Object(_)) {
                lines.push(format!(
                    "if (cute_given_{name} == nullptr) cute::fail(\"null was given for `{}`, which cannot be null\");",
                    param.name
                ));
            }
            lines.push(format!(
                "cute::Owned<{class}> {name} = cute::own<{class}>(cute_given_{name});"
            ));
        }
        lines
    }

    /// QML passes null for any object parameter, whatever Cute declares.
    fn null_checks(&self, t: &TypeDecl, member: &Name, params: &[ParamInfo], cpp: &[String]) -> Vec<String> {
        let file = &self.sym.files[member.span.file];
        let source = std::path::Path::new(&file.path)
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        let at = format!("{source}:{}", file.line(member.span.start));
        params
            .iter()
            .zip(cpp)
            .filter(|(p, _)| matches!(p.ty, Ty::Object(_)))
            .map(|(p, name)| {
                let message = format!(
                    "{}.{}: parameter `{}` cannot be null, but the call passed null ({at})",
                    t.name.text, member.text, p.name
                );
                format!("if ({name} == nullptr) cute::fail({});", c_string(&message))
            })
            .collect()
    }

    fn define(&mut self, t: &TypeDecl, head: String, body: Vec<String>) {
        let generic = !t.type_params.is_empty();
        let out = if generic { &mut self.templates } else { &mut self.defs };
        if generic {
            out.push(template_head(&t.type_params));
        }
        out.push(head);
        out.extend(body);
        out.push(LINE_RESET.into());
        out.push("}".into());
        out.push(String::new());
    }

    fn function_body(
        &mut self,
        params: &[Param],
        infos: &[ParamInfo],
        ret: &Ty,
        is_async: bool,
        body: &Block,
        end: Span,
    ) -> (Vec<String>, Vec<String>) {
        self.lw.ctx.ret = Some(ret.clone());
        self.lw.ctx.is_async = is_async;
        self.lw.push_scope();
        self.lw.declare_params(params, infos);
        let guards = if is_async {
            self.guards(params, infos, end)
        } else {
            Vec::new()
        };
        // A `deinit` cannot delete what it is ending, and nothing has an
        // instance whose `init` runs. An object may have a parent already.
        let kind = self.lw.ctx.self_ty.as_ref().map(|t| self.sym.types[t].kind);
        let building = self.lw.ctx.in_init && kind == Some(TypeKind::Object);
        let in_method = matches!(kind, Some(TypeKind::Object | TypeKind::Class | TypeKind::Interface))
            && !self.lw.ctx.in_init
            && !self.lw.ctx.in_deinit;
        self.lw.ctx.running = in_method;
        // Names `self` through the check, without the rest of what a method does.
        self.lw.ctx.building = building;
        let around = std::mem::take(&mut self.lw.acts);
        let mut lines = self.lw.body(body, end);
        self.lw.ctx.running = false;
        let acts = std::mem::replace(&mut self.lw.acts, around);
        let body_name = std::mem::take(&mut self.body_name);
        if let Some(t) = self
            .lw
            .ctx
            .self_ty
            .as_ref()
            .filter(|t| self.sym.types[*t].kind == TypeKind::Struct)
        {
            self.lw.struct_bodies.push((format!("{t}.{body_name}"), acts.clone()));
        }
        self.lw.bodies.push((body_name, acts.clone()));
        self.lw.ctx.building = false;
        if in_method || building {
            let this = if kind == Some(TypeKind::Interface) {
                "cute_this"
            } else {
                "this"
            };
            deletes::wrap(&mut lines, self.lw.frames.len());
            self.lw.frames.push(Framed { acts, this, building });
        }
        self.lw.ctx.guarded = false;
        lines.splice(0..0, guards);
        let pictures = params.iter().zip(infos).filter(|(_, i)| self.sym.is_picture(&i.ty));
        let pictures: Vec<String> = pictures.map(|(p, _)| painted(&cpp_name(&p.name.text))).collect();
        lines.splice(0..0, pictures);
        if std::mem::take(&mut self.lw.ctx.returning) {
            // First, so that it ends after the other locals.
            lines.insert(0, "cute::Returning cute_returning;".into());
        }
        let mut params = self.lw.finish_params();
        for (text, info) in params.iter_mut().zip(infos) {
            // Callers pass a plain pointer; the body checks it when it is used.
            let (local, plain) = (self.lw.cpp_local(&info.ty), self.lw.cpp(&info.ty));
            if local != plain && !self.lw.ctx.in_init && !info.ty.is_local_fn() {
                if let Some((_, name)) = text.rsplit_once(' ') {
                    lines.insert(0, format!("{text}{{cute_arg_{name}}};"));
                    *text = format!("{plain} cute_arg_{name}");
                }
            }
        }
        self.lw.ctx.ret = None;
        self.lw.ctx.is_async = false;
        (lines, params)
    }

    /// First lines of a coroutine: they keep what it works on alive, or stop it
    /// when that is gone.
    fn guards(&mut self, params: &[Param], infos: &[ParamInfo], at: Span) -> Vec<String> {
        let mut lines = Vec::new();
        let mut watched = Vec::new();
        let kind = self.lw.ctx.self_ty.as_ref().map(|t| self.sym.types[t].kind);
        match kind {
            Some(TypeKind::Struct) => {
                let message = "an `async fn` cannot be in a struct, which can move while it waits; use a `class`";
                self.lw.error(message, at);
            }
            Some(TypeKind::Class) => {
                lines.push("[[maybe_unused]] const auto cute_self = cute::self(this);".into());
            }
            Some(TypeKind::Object) => watched.push("this".to_string()),
            // A default method, whose `Self` is a `class` or an `object`.
            Some(TypeKind::Interface) => {
                lines.push("[[maybe_unused]] const auto cute_self = cute::keep_self(cute_this);".into());
                watched.push("cute::watched_self(cute_this)".to_string());
            }
            None => {}
        }
        for (p, info) in params.iter().zip(infos) {
            let is_owned = info.ty.is_owner();
            let param = |t: &Ty| matches!(t, Ty::Param(_));
            let bare = param(&info.ty) || matches!(&info.ty, Ty::Optional(t) if param(t));
            // In a generic function; a call has made sure that `T` is a
            // QObject or holds no object.
            if bare && kind.is_none() {
                watched.push(format!("cute::watched({})", self.lw.use_var(&p.name.text)));
                continue;
            }
            if kind.is_none() && info.ty.has_param() {
                let why = format!("keeps `{}` while it waits", p.name.text);
                self.lw
                    .require(Kind::Plain, &info.ty, p.name.span, "an `async fn`", &why);
            }
            match info.ty.object() {
                _ if is_owned => {}
                Some(object) if self.sym.is_qobject(object) => watched.push(self.lw.use_var(&p.name.text)),
                None if !info.ty.holds_object() => {}
                _ => {
                    let message = format!(
                        "an `async fn` cannot borrow `{}`: it may be deleted while the function waits",
                        p.name.text
                    );
                    self.lw.error(message, p.name.span);
                }
            }
        }
        if !watched.is_empty() {
            self.lw.ctx.guarded = true;
            lines.push(format!("const cute::Guard cute_guard{{{}}};", watched.join(", ")));
        }
        lines
    }

    /// Notes the declaration that every header naming the constant starts with.
    fn constant_decl(&mut self, c: &ConstDecl) {
        let Some(info) = self.sym.consts.get(&c.name.text).cloned() else {
            return;
        };
        self.lw.declare_constant(&info);
    }

    /// A constant is made when it is first read, so no order of initialisation
    /// between files matters. It is never destroyed, so none at exit does.
    fn constant_body(&mut self, c: &ConstDecl) {
        let Some(info) = self.sym.consts.get(&c.name.text).cloned() else {
            return;
        };
        let value = Stmt {
            kind: StmtKind::Expr(c.value.clone()),
            span: c.value.span,
        };
        let body = Block {
            stmts: vec![value],
            span: c.value.span,
        };
        self.lw.job = Some(Default::default());
        let (lines, _) = self.function_body(&[], &[], &info.ty, false, &body, c.name.span);
        let records = self.lw.job.take().unwrap_or_default();
        let key = crate::background::BodyKey::constant(&c.name.text);
        let pieces = [crate::background::Piece::Block(&body)];
        let summary = crate::background::summary(key, &records, &pieces, Vec::new());
        self.lw.summaries.push(summary);
        let ty = self.lw.cpp(&info.ty);
        self.defs.push(format!(
            "const {ty} &{CONSTANTS}::{}() {{",
            cpp_name(resolve::local(&c.name.text))
        ));
        self.defs
            .push(format!("static const {ty} *const value = new {ty}([]() -> {ty} {{"));
        self.defs.extend(lines);
        self.defs.push(LINE_RESET.into());
        self.defs.push("}());".into());
        self.defs.push("return *value;".into());
        self.defs.push("}".into());
        self.defs.push(String::new());
    }

    fn free_function(&mut self, f: &FnDecl) {
        let Some(info) = self.sym.functions.get(&f.name.text).cloned() else {
            return;
        };
        if info.is_async {
            self.lw.uses_async = true;
        }
        self.enter_function(f, &info);
        let sig = self.signature(&info);
        let ret = self.generic_return(&info, sig.ret);
        let name = decl_name(&f.name.text);
        let head = if info.generics.is_empty() {
            self.api()
        } else {
            format!(
                "{} ",
                template_head(&f.type_params.iter().map(|p| p.name.clone()).collect::<Vec<_>>())
            )
        };
        self.decls.push(format!(
            "namespace {FUNCTIONS} {{ {head}{ret} {name}({}); }}",
            sig.params.join(", ")
        ));
        self.leave();
    }

    fn mark_function(&mut self, f: &FnDecl) {
        self.lw.ctx.unchecked = attr(&f.attrs, UNCHECKED).is_some();
        self.lw.ctx.marker = resolve::local(&f.name.text).to_string();
    }

    /// Makes the type parameters of a function visible to what is lowered next.
    fn enter_function(&mut self, f: &FnDecl, info: &Method) {
        self.lw.ctx.type_params = info.generics.iter().map(|g| g.name.clone()).collect();
        self.lw.ctx.param_defs = info.generics.iter().map(|g| (g.name.clone(), g.def)).collect();
        for c in f.type_params.iter().flat_map(|p| &p.constraints) {
            if let Some(t) = self.lw.sym.types.get(&c.text) {
                self.lw.refs.push((c.span, t.def));
            }
        }
        let bounds = info.generics.iter().flat_map(|g| {
            g.constraints.iter().filter_map(|c| match c {
                Kind::Interface(i) => Some((g.name.clone(), i.to_string())),
                _ => None,
            })
        });
        self.lw.ctx.bounds = bounds.collect();
        let generic = !info.generics.is_empty();
        self.lw.ctx.owner = generic.then(|| Body::function(&f.name.text));
    }

    /// The `async` body of a generic function names its result as other code
    /// does: an object as a plain pointer.
    fn generic_return(&mut self, info: &Method, ret: String) -> String {
        let param = |t: &Ty| matches!(t, Ty::Param(_));
        let bare = param(&info.ret) || matches!(&info.ret, Ty::Optional(t) if param(t));
        if !info.is_async || !bare {
            return ret;
        }
        let inner = self.lw.cpp_return(&info.ret, info.raw_return);
        format!("QCoro::Task<cute::plain_t<{inner}>>")
    }

    /// A default is written at every call, but it has to fit the declared
    /// type, whatever that type turns out to be.
    fn check_generic_defaults(&mut self, f: &FnDecl, info: &Method) {
        if info.generics.is_empty() {
            return;
        }
        for (param, p) in f.params.iter().zip(&info.params) {
            self.lw.require_keys(&p.ty, param.name.span);
            self.lw.refer_to_params(&param.ty);
            if let Some(default) = &param.default {
                let _ = self.lw.capture(|s| s.default_value(default, &p.ty));
            }
        }
        self.lw.require_keys(&info.ret, f.name.span);
        if let Some(ret) = &f.ret {
            self.lw.refer_to_params(ret);
        }
    }

    fn free_function_body(&mut self, f: &FnDecl) {
        let Some(info) = self.sym.functions.get(&f.name.text).cloned() else {
            return;
        };
        let Some(body) = &f.body else {
            self.lw.error(format!("`{}` needs a body", f.name.text), f.name.span);
            return;
        };
        self.enter_function(f, &info);
        self.check_generic_defaults(f, &info);
        self.mark_function(f);
        self.body_name = f.name.text.clone();
        self.lw.ctx.checked_ret = !info.raw_return;
        self.lw.ctx.in_test = f.is_test;
        self.lw.ctx.may_assert = f.is_test;
        self.lw.job = Some(Default::default());
        let (lines, params) = self.function_body(&f.params, &info.params, &info.ret, info.is_async, body, f.name.span);
        let key = crate::background::BodyKey {
            owner: None,
            name: f.name.text.clone(),
        };
        self.job_summary(key, f, &info, body);
        self.lw.ctx.checked_ret = false;
        self.lw.ctx.in_test = false;
        self.lw.ctx.may_assert = false;
        self.lw.ctx.unchecked = false;
        let sig = self.signature(&info);
        let ret = self.generic_return(&info, sig.ret);
        let out = if info.generics.is_empty() {
            &mut self.defs
        } else {
            let names: Vec<Name> = f.type_params.iter().map(|p| p.name.clone()).collect();
            self.templates.push(template_head(&names));
            &mut self.templates
        };
        out.push(format!(
            "{ret} {FUNCTIONS}::{}({}) {{",
            decl_name(&f.name.text),
            params.join(", ")
        ));
        out.extend(lines);
        out.push(LINE_RESET.into());
        out.push("}".into());
        out.push(String::new());
        self.leave();
    }

    /// Records what the body just lowered does, for the jobs that may run it.
    fn job_summary(&mut self, key: crate::background::BodyKey, f: &FnDecl, info: &Method, body: &Block) {
        let Some(records) = self.lw.job.take() else {
            return;
        };
        let mut first: Vec<String> = Vec::new();
        if f.is_async {
            first.push("is `async`, and a job has no event loop".to_string());
        }
        if f.is_test {
            first.push("is a test helper, which is not analysed in a job yet".to_string());
        }
        // Of the function, or of the type whose method it is.
        if self.lw.ctx.unchecked {
            first.push("is marked `@unchecked`, which nothing checks".to_string());
        }
        let types = info.params.iter().map(|p| &p.ty).chain(std::iter::once(&info.ret));
        for ty in types {
            if let Some(blocked) = crate::background::blocked(self.sym, ty, crate::background::Where::Inside) {
                first.push(blocked.used());
            }
        }
        let first = first.into_iter().map(crate::background::Step::Direct).collect();
        let pieces = [crate::background::Piece::Block(body)];
        let summary = crate::background::summary(key, &records, &pieces, first);
        self.lw.summaries.push(summary);
    }

    /// Records what creating and destroying `t` runs, from what was lowered
    /// since `job` was set.
    fn job_type_summary(&mut self, t: &TypeDecl) {
        use crate::background::{BodyKey, Piece, Step};
        let Some(records) = self.lw.job.take() else {
            return;
        };
        let Some(info) = self.sym.types.get(&t.name.text) else {
            return;
        };
        let mut first = Vec::new();
        if attr(&t.attrs, UNCHECKED).is_some() {
            first.push(Step::Direct("is marked `@unchecked`, which nothing checks".to_string()));
        }
        if t.tree.is_some() {
            first.push(Step::Direct(
                "builds a tree, which is not analysed in a job yet".to_string(),
            ));
        }
        if attr(&t.attrs, "qml").is_some() {
            first.push(Step::Direct("is a type of QML".to_string()));
        }
        if let Some(base) = info.base.as_deref().filter(|b| *b != "QObject") {
            match self.sym.types.get(base) {
                Some(b) if !b.is_extern && self.sym.is_own(b.def) => first.push(Step::Call(BodyKey::new_of(base))),
                Some(b) if b.background => {}
                _ => first.push(Step::Direct(format!(
                    "derives from `{}`, which is not marked safe there",
                    resolve::local(base)
                ))),
            }
        }
        // Qt calls these by itself.
        for m in t.methods.iter().filter(|m| m.is_override) {
            first.push(Step::Call(BodyKey {
                owner: Some(t.name.text.clone()),
                name: m.name.text.clone(),
            }));
        }
        let mut pieces: Vec<Piece> = t
            .fields
            .iter()
            .filter_map(|f| f.default.as_ref())
            .map(Piece::Expr)
            .collect();
        pieces.extend(t.inits.iter().filter_map(|i| i.body.as_ref()).map(Piece::Block));
        pieces.extend(t.deinit.iter().map(Piece::Block));
        pieces.extend(t.handlers.iter().map(Piece::Handler));
        let summary = crate::background::summary(BodyKey::new_of(&t.name.text), &records, &pieces, first);
        self.lw.summaries.push(summary);
    }

    fn main_function(&mut self, f: &FnDecl) {
        let Some(info) = self.sym.functions.get("main").cloned() else {
            return;
        };
        let takes_args = match info.params.as_slice() {
            [] => false,
            [only] if only.ty == Ty::List(Box::new(Ty::String)) => true,
            _ => {
                self.lw.error("`main` takes nothing or `args: [String]`", f.name.span);
                return;
            }
        };
        if !matches!(info.ret, Ty::Unit | Ty::Int) {
            self.lw.error("`main` returns nothing or `Int`", f.name.span);
            return;
        }
        let Some(body) = &f.body else {
            self.lw.error("`main` needs a body", f.name.span);
            return;
        };
        self.mark_function(f);
        self.lw.ctx.in_main = !info.is_async;
        let (lines, params) = self.function_body(&f.params, &info.params, &info.ret, info.is_async, body, f.name.span);
        self.lw.ctx.in_main = false;
        self.lw.ctx.unchecked = false;
        let mut ret = self.lw.cpp(&info.ret);
        if info.is_async {
            ret = format!("QCoro::Task<{ret}>");
        }
        self.defs
            .push(format!("static {ret} cute_main({}) {{", params.join(", ")));
        self.defs.extend(lines);
        self.defs.push(LINE_RESET.into());
        self.defs.push("}".into());
        self.defs.push(String::new());
        self.defs.push("int main(int argc, char **argv) {".into());
        self.defs.push("cute::init_args(argc, argv);".into());
        if self.lw.checked {
            // Made first, so it looks after the locals of `main` are gone.
            self.defs.push("const cute::LeftOver cute_left_over;".into());
        }
        let call = format!("cute_main({})", if takes_args { "cute::args()" } else { "" });
        match (info.is_async, &info.ret) {
            (true, _) => self.defs.push(format!(
                "return cute::run_async<{APPLICATION}>(+[] {{ return {call}; }});"
            )),
            (false, Ty::Int) => self.defs.push(format!("return static_cast<int>({call});")),
            _ => {
                self.defs.push(format!("{call};"));
                self.defs.push("return 0;".into());
            }
        }
        self.defs.push("}".into());
    }

    // ----- classes and objects -----

    /// `init` parameters as C++, with the parent's default for C++ callers.
    fn init_params(&mut self, t: &TypeDecl) -> Vec<String> {
        let inits = self.lw.inits_of(&t.name.text);
        let Some(init) = inits.first().cloned() else {
            return Vec::new();
        };
        let last = init.params.len();
        // With several parent types `nullptr` has a constructor of its own.
        let only = inits.len() == 1;
        init.params
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let default = if only && p.parent && p.optional && i + 1 == last {
                    " = nullptr"
                } else {
                    ""
                };
                // The parent goes to the base class, and is a plain pointer.
                let ty = match &p.ty {
                    t if p.parent && t.non_null().is_some() => self.lw.cpp(t),
                    t if self.sym.is_move_only(t) => format!("const {} &", self.lw.cpp(t)),
                    t if t.is_local_fn() => self.lw.cpp(t),
                    t => self.lw.cpp_local(t),
                };
                format!("{ty} {}{default}", cpp_name(&p.name))
            })
            .collect()
    }

    /// QML creates a type with its default constructor.
    fn qml_creation(&mut self, t: &TypeDecl) -> Creation {
        let Some(init) = self.lw.inits_of(&t.name.text).first().cloned() else {
            return Creation::AsDeclared;
        };
        // The one C++ default: a last, optional parent.
        if let []
        | [ParamInfo {
            parent: true,
            optional: true,
            ..
        }] = init.params.as_slice()
        {
            return Creation::AsDeclared;
        }
        let nullable_parent = |p: &ParamInfo| p.parent && p.ty.non_null().is_some();
        if init.params.iter().all(|p| p.default.is_some() || nullable_parent(p)) {
            Creation::WithDefaults(init.params.clone())
        } else {
            Creation::Never
        }
    }

    /// The constructor QML uses, which passes every default on.
    fn default_constructor(&mut self, t: &TypeDecl, params: &[ParamInfo]) {
        let args: Vec<String> = params
            .iter()
            .map(|p| {
                let Some(default) = &p.default else {
                    return "nullptr".to_string();
                };
                let (mut lines, val) = self.lw.capture(|lw| lw.default_value(default, &p.ty));
                if lines.is_empty() {
                    return plain_literal(&val.code).to_string();
                }
                lines.push(format!("return {};", val.code));
                format!("[] {{\n{}\n}}()", lines.join("\n"))
            })
            .collect();
        let name = decl_name(&t.name.text);
        let head = format!("{name}::{name}() : {name}({}) {{", args.join(", "));
        self.define(t, head, Vec::new());
    }

    fn field_decl(&mut self, f: &Field) -> String {
        let ty = if f.ref_kind == RefKind::Owned {
            Ty::Owned(Box::new(f.ty.clone()))
        } else {
            f.ty.clone()
        };
        let cpp = match f.ty.object() {
            Some(object) if f.ref_kind == RefKind::Child => format!("cute::Child<{}>", self.lw.use_type(object)),
            _ => self.lw.cpp(&ty),
        };
        let name = if f.kind == FieldKind::Prop {
            format!("m_{}", f.name)
        } else {
            f.getter.clone()
        };
        let init = match &f.default {
            None if ty == Ty::String => EMPTY_TEXT.to_string(),
            Some(e) if is_constant(e) => {
                let errors = self.lw.errors.len();
                let (_, val) = self.lw.capture(|lw| lw.expr_as(e, &ty));
                // Reported again, with context, when the constructor is built.
                self.lw.errors.truncate(errors);
                plain_literal(&val.code).to_string()
            }
            _ => String::new(),
        };
        let painted = if self.sym.is_picture(&ty) {
            format!(" {}", painted(&name))
        } else {
            String::new()
        };
        format!("{cpp} {name}{{{init}}};{painted}")
    }

    /// Statements that give fields their non-constant defaults.
    fn field_defaults(&mut self, t: &TypeDecl) -> Vec<String> {
        let Some(info) = self.sym.types.get(&t.name.text) else {
            return Vec::new();
        };
        let fields = info.fields.clone();
        let (lines, _) = self.lw.capture(|lw| {
            // A default is part of the constructor.
            lw.ctx.self_forbidden = Some("init");
            for f in fields {
                let Some(default) = &f.default else { continue };
                let ty = if f.ref_kind == RefKind::Owned {
                    Ty::Owned(Box::new(f.ty.clone()))
                } else {
                    f.ty.clone()
                };
                lw.emit(format!("{LINE_MARK}{}", default.span.start));
                let val = lw.expr_as(default, &ty);
                let is_null = matches!(default.kind, ExprKind::Null);
                if f.ref_kind == RefKind::Child && !is_null && !val.child_of_self && val.ty != Ty::Error {
                    lw.error(
                        "a `child` field can only hold an object created with `parent: self`",
                        default.span,
                    );
                }
                if !is_constant(default) {
                    let name = if f.kind == FieldKind::Prop {
                        format!("m_{}", f.name)
                    } else {
                        f.getter.clone()
                    };
                    lw.emit(format!("this->{name} = {};", plain_literal(&val.code)));
                }
                lw.field_is_set(&f.name);
            }
            lw.ctx.self_forbidden = None;
        });
        // Marks alone would only add noise.
        if lines.iter().all(|l| l.starts_with(LINE_MARK)) {
            Vec::new()
        } else {
            lines
        }
    }

    fn class_decl(&mut self, t: &TypeDecl) {
        let Some(info) = self.sym.types.get(&t.name.text) else {
            return;
        };
        self.enter(t);
        let name = decl_name(&t.name.text);
        if !t.type_params.is_empty() {
            self.decls.push(template_head(&t.type_params));
        }
        let mut bases = self.interface_bases(info);
        bases.push(format!("public std::enable_shared_from_this<{}>", qualified(t)));
        let api = if t.type_params.is_empty() {
            self.api()
        } else {
            String::new()
        };
        self.decls.push(format!("class {api}{name} : {} {{", bases.join(", ")));
        self.decls.push("public:".into());
        let params = self.init_params(t).join(", ");
        self.decls.push(format!("explicit {name}({params});"));
        if t.deinit.is_some() || !owning_fields(&info.fields).is_empty() {
            self.decls.push(format!("~{name}();"));
        }
        for f in &info.fields {
            let decl = self.field_decl(f);
            self.decls.push(decl);
        }
        for m in &t.methods {
            let line = self.prototype(t, m);
            self.decls.push(line);
        }
        let forwards = self.forward_decls(t);
        self.decls.extend(forwards);
        if self.lw.checked {
            let name = resolve::local(&t.name.text);
            self.decls.push(format!("cute::Counted cute_counted{{\"{name}\"}};"));
        }
        // Says to running methods that the instance is gone.
        self.decls.push("cute::Selves cute_selves;".into());
        self.decls.push("};".into());
        self.decls.push(String::new());
        self.leave();
    }

    fn init_body(&mut self, t: &TypeDecl) -> (Vec<String>, Vec<String>) {
        let Some(init) = self.lw.inits_of(&t.name.text).first().cloned() else {
            return (Vec::new(), Vec::new());
        };
        self.lw.ctx.in_init = true;
        self.lw.base_args = None;
        self.lw.super_init_at = t.inits.first().and_then(super_init);
        let result = match t.inits.first() {
            Some(decl) => {
                let empty = Block {
                    stmts: Vec::new(),
                    span: decl.span,
                };
                let body = decl.body.as_ref().unwrap_or(&empty);
                self.function_body(&decl.params, &init.params, &Ty::Unit, false, body, decl.span)
            }
            None => (Vec::new(), self.init_params(t)),
        };
        self.lw.ctx.in_init = false;
        self.lw.super_init_at = None;
        self.lw.finish_fields();
        result
    }

    fn class_bodies(&mut self, t: &TypeDecl) {
        self.enter(t);
        let fields = self.sym.types[&t.name.text].fields.clone();
        self.lw.track_fields(&fields);
        self.owned_by(t, "init");
        self.lw.job = Some(Default::default());
        let mut lines = self.field_defaults(t);
        let (body, params) = self.init_body(t);
        lines.extend(body);
        let class = qualified(t);
        let name = decl_name(&t.name.text);
        self.define(t, format!("{class}::{name}({}) {{", params.join(", ")), lines);
        self.deinit(t);
        self.job_type_summary(t);
        self.leave();
        self.methods(t);
    }

    /// What goes with an object when it does, and may run a `deinit`: its
    /// lists and maps that own objects, its `owned` fields, and the fields
    /// that hold anything else with code in it. All by C++ name.
    fn dropped(&self, class: &str) -> Dropped {
        let mut out = Dropped::default();
        let Some(info) = self.sym.types.get(class) else {
            return out;
        };
        for f in &info.fields {
            let name = if f.kind == FieldKind::Prop {
                format!("m_{}", f.name)
            } else {
                f.getter.clone()
            };
            match f.ref_kind {
                _ if f.ty.owns_elements() => out.lists.push(name),
                RefKind::Owned => out.owned.push(name),
                RefKind::Plain if runs_code(self.sym, &f.ty, &mut HashSet::new()) => out.others.push(name),
                _ => {}
            }
        }
        out
    }

    /// An object that drops something, itself or in a base class, does so in
    /// `cute_end`: a member of a derived class is destroyed before the base
    /// destructor runs, and a `deinit` may reach it through a `weak` reference.
    fn ends_early(&self, class: &str) -> bool {
        let chain = self.sym.ancestors(class);
        let mut objects = chain.iter().filter(|a| !a.is_extern && a.kind == TypeKind::Object);
        objects.any(|a| !self.dropped(&a.name).is_empty())
    }

    /// The destructor: `deinit`, then what the fields own, last declared first.
    /// It goes while every field is still there, for a `deinit` that reaches
    /// back: first the lists and `owned` fields, until all are empty.
    fn deinit(&mut self, t: &TypeDecl) {
        let object = t.kind == TypeKind::Object;
        // A `class` has no base and cannot be reached while it goes, so only
        // its lists need the fields to be there.
        let drops = if object {
            self.dropped(&t.name.text)
        } else {
            Dropped {
                lists: self.dropped(&t.name.text).lists,
                ..Dropped::default()
            }
        };
        let ends_early = object && self.ends_early(&t.name.text);
        let mut lines = Vec::new();
        if let Some(block) = &t.deinit {
            self.owned_by(t, "deinit");
            self.lw.ctx.in_deinit = true;
            (lines, _) = self.function_body(&[], &[], &Ty::Unit, false, block, block.span);
            self.lw.ctx.in_deinit = false;
        } else if drops.is_empty() && !ends_early && !self.sym.is_item_class(&t.name.text) {
            return;
        }
        let base = self.sym.types.get(&t.name.text).and_then(|i| i.base.clone());
        let base = base.filter(|b| ends_early && self.ends_early(b));
        if !drops.is_empty() || ends_early {
            if !lines.is_empty() {
                // A `return` in `deinit` must not skip what follows.
                lines.insert(0, "[&] {".into());
                lines.push(LINE_RESET.into());
                lines.push("}();".into());
            }
            if object && !self.sym.is_plain(&t.name.text) {
                lines.push("this->cute_links.clear();".into());
            }
            let mut empty: Vec<String> = drops.lists.iter().map(|n| format!("this->{n}.isEmpty()")).collect();
            empty.extend(drops.owned.iter().map(|n| format!("!this->{n}")));
            if !empty.is_empty() {
                lines.push("do {".into());
                lines.extend(drops.lists.iter().rev().map(|n| format!("this->{n}.clear();")));
                lines.extend(drops.owned.iter().rev().map(|n| format!("this->{n} = nullptr;")));
                lines.push(format!("}} while (!({}));", empty.join(" && ")));
            }
            // Moved out, so that what is read meanwhile is empty, not destroyed.
            let gone = |n: &String| format!("{{ [[maybe_unused]] const auto cute_gone = std::move(this->{n}); }}");
            lines.extend(drops.others.iter().rev().map(gone));
            if let Some(base) = &base {
                lines.push(format!("this->{}::cute_end();", self.lw.use_type(base)));
            }
        }
        let name = decl_name(&t.name.text);
        let class = qualified(t);
        // What the `deinit` and the fields do must not reach what deletes this.
        if t.deinit.is_some() {
            lines.insert(0, "const cute::Dying cute_dying(this);".into());
        }
        if ends_early {
            lines.insert(0, "this->cute_ended = true;".into());
            self.define(t, format!("void {class}::cute_end() {{"), lines);
            lines = vec!["if (!this->cute_ended) this->cute_end();".into()];
        }
        if self.sym.is_item_class(&t.name.text) {
            lines.insert(0, "cute::leaving(this);".into());
        }
        self.define(t, format!("{class}::~{name}() {{"), lines);
    }

    fn object_decl(&mut self, t: &TypeDecl) {
        let Some(info) = self.sym.types.get(&t.name.text) else {
            return;
        };
        self.enter(t);
        if info.base.as_deref().is_some_and(|b| self.sym.is_qt_thread(b)) {
            self.lw.refuse_thread(t.name.span);
        }
        let name = decl_name(&t.name.text);
        let base = self.lw.use_type(info.base.as_deref().unwrap_or("QObject"));
        let plain = self.sym.is_plain(&t.name.text);
        let mut bases = vec![format!("public {base}")];
        if plain {
            self.check_plain(t);
            // First, so that the object is recorded before its Qt base is made.
            bases.insert(0, format!("private cute::Enroll<{name}>"));
        }
        bases.extend(self.interface_bases(info));
        let api = self.api();
        let mut lines = vec![format!("class {api}{name} : {} {{", bases.join(", "))];
        if !plain {
            lines.push("Q_OBJECT".into());
            if self.sym.is_item_class(&t.name.text) {
                // Declared first, so it goes last: when the other members are gone.
                lines.push(format!("cute::Listed<{name}> cute_listed_{{this}};"));
            }
        } else if info
            .base
            .as_deref()
            .and_then(|b| self.sym.types.get(b))
            .is_some_and(|b| b.is_extern)
        {
            // Declared first, so it goes last: when the other members are gone.
            lines.push(format!(
                "static_assert(std::has_virtual_destructor_v<{base}>, \"`{}` cannot be a base type: Qt could \
                 delete it without running `deinit`\");",
                info.base.as_deref().unwrap_or_default()
            ));
            lines.push(format!("cute::Retire<{name}> cute_retire_{{this}};"));
        }
        let is_element = attr(&t.attrs, "qml").is_some();
        let creation = if is_element {
            lines.push("QML_ELEMENT".into());
            self.qml_creation(t)
        } else {
            Creation::AsDeclared
        };
        if matches!(creation, Creation::Never) {
            let reason = format!(
                "{} needs arguments: its init(...) cannot be called without them",
                t.name.text
            );
            lines.push(format!("QML_UNCREATABLE({})", c_string(&reason)));
        }
        let props: Vec<_> = info
            .fields
            .iter()
            .filter(|f| f.kind == FieldKind::Prop)
            .cloned()
            .collect();
        let in_qml = self.qml.objects.contains(&t.name.text);
        for p in &props {
            let ty = self.property_type(&p.ty);
            let setter = p.setter.clone().unwrap_or_default();
            let converted = in_qml && !self.qml.hidden.contains(&(t.name.text.clone(), p.name.clone()));
            let (ty, read, write) = match qml::stored_view(&p.ty).filter(|_| converted) {
                Some(view) => (
                    view_type(view).to_string(),
                    format!("cute_qml_{}", p.name),
                    format!("cute_qml_set_{}", p.name),
                ),
                None => (ty, p.getter.clone(), setter),
            };
            lines.push(format!(
                "Q_PROPERTY({ty} {} READ {read} WRITE {write} NOTIFY {})",
                p.name,
                p.notify.clone().unwrap_or_default()
            ));
        }
        lines.push("public:".into());
        let params = self.init_params(t).join(", ");
        lines.push(format!("explicit {name}({params});"));
        let inits = self.lw.inits_of(&t.name.text);
        if inits.len() > 1 {
            for init in &inits[1..] {
                let ty = self.lw.cpp(&init.params[0].ty);
                lines.push(format!("explicit {name}({ty} parent);"));
            }
            lines.push(format!("explicit {name}(std::nullptr_t = nullptr);"));
        }
        if matches!(creation, Creation::WithDefaults(_)) {
            lines.push(format!("{name}();"));
        }
        let ends_early = self.ends_early(&t.name.text);
        if ends_early {
            // What a destructor would do, run while the fields of the derived
            // classes are still there.
            lines.push("protected:".into());
            lines.push("bool cute_ended = false;".into());
            lines.push("void cute_end();".into());
            lines.push("public:".into());
        }
        if t.deinit.is_some() || ends_early || self.sym.is_item_class(&t.name.text) {
            lines.push(format!("~{name}() override;"));
        }
        let mut private = Vec::new();
        for p in &props {
            let ty = self.property_type(&p.ty);
            let setter = p.setter.clone().unwrap_or_default();
            let read = if matches!(p.ty, Ty::Weak(_)) { ".data()" } else { "" };
            let out = if p.is_private { &mut private } else { &mut lines };
            out.push(format!("{ty} {}() const {{ return m_{}{read}; }}", p.getter, p.name));
            out.push(format!("void {setter}({ty} value);"));
            if grows_in_place(&p.ty) {
                out.push(format!("void cute_add_{}(const {ty} &cute_added);", p.name));
            }
            let converted = in_qml && !self.qml.hidden.contains(&(t.name.text.clone(), p.name.clone()));
            if let Some(view) = qml::stored_view(&p.ty).filter(|_| converted) {
                let qt = view_type(view);
                let read = self.qml_value(&format!("m_{}", p.name));
                let what = format!("{}.{}", t.name.text, p.name);
                out.push(format!("{qt} cute_qml_{}() const {{ return {read}; }}", p.name));
                out.push(format!(
                    "void cute_qml_set_{}(const {qt} &value) {{ {ty} out{{}}; if (cute::from_qml(value, out, {})) {setter}(std::move(out)); }}",
                    p.name,
                    c_string(&what)
                ));
            }
        }
        let mut slots = Vec::new();
        for m in &t.methods {
            let line = self.prototype(t, m);
            let adapter = self.adapter(t, m).map(|a| {
                let invokable = if attr(&m.attrs, "invokable").is_some() {
                    "Q_INVOKABLE "
                } else {
                    ""
                };
                format!("{invokable}{} {}({}){};", a.ret, a.name, a.params, a.suffix)
            });
            let (out, facing) = match (m.is_slot, m.is_private) {
                (true, _) if !self.adapted(t, &m.name.text) => (&mut slots, None),
                (true, false) => (&mut lines, adapter.map(|a| (true, a))),
                (true, true) => (&mut private, adapter.map(|a| (true, a))),
                (false, true) => (&mut private, adapter.map(|a| (false, a))),
                (false, false) => (&mut lines, adapter.map(|a| (false, a))),
            };
            out.push(line);
            match facing {
                Some((true, a)) => slots.push(a),
                Some((false, a)) => out.push(a),
                None => {}
            }
        }
        for f in info.fields.iter().filter(|f| f.kind != FieldKind::Prop) {
            let decl = self.field_decl(f);
            if f.is_private {
                private.push(decl);
            } else {
                lines.push(decl);
            }
        }
        lines.extend(self.forward_decls(t));
        if !slots.is_empty() {
            lines.push("public Q_SLOTS:".into());
            lines.extend(slots);
        }
        let mut signals: Vec<_> = info.signals.values().flatten().cloned().collect();
        signals.sort_by_key(|s| s.def.start);
        let mut emitters = Vec::new();
        if !signals.is_empty() {
            lines.push("Q_SIGNALS:".into());
            for s in signals {
                let (typed, facing) = self.signal_params(t, &s);
                let cpp = cpp_name(&s.name);
                if self.adapted_signal(t, &s.name) {
                    // The last argument has a default, so QML emits without it.
                    self.lw.uses_qml_runtime = true;
                    lines.push(format!(
                        "void {cpp}({}, cute::Origin cute_origin = {{}});",
                        facing.join(", ")
                    ));
                    lines.push(format!("void {}({});", qml::signal_name(&s.name), typed.join(", ")));
                    emitters.push(format!("void {}({});", qml::emit_name(&s.name), typed.join(", ")));
                } else {
                    lines.push(format!("void {cpp}({});", typed.join(", ")));
                }
            }
        }
        if !emitters.is_empty() {
            lines.push("public:".into());
            lines.extend(emitters);
        }
        lines.push("private:".into());
        lines.extend(private);
        for p in &props {
            let decl = self.field_decl(p);
            lines.push(decl);
        }
        // Last, so it goes first.
        lines.push("public:".into());
        lines.push("cute::Selves cute_selves;".into());
        if !plain {
            lines.push("cute::Links cute_links;".into());
        }
        lines.push("};".into());
        lines.push(String::new());
        self.decls.extend(lines);
        self.leave();
    }

    /// What needs moc, and what would hide a method of the Qt base.
    fn check_plain(&mut self, t: &TypeDecl) {
        let class = &t.name.text;
        let item = self.sym.ancestors(class).iter().any(|a| a.name == "QGraphicsItem");
        let advice = if item {
            "; derive from `QGraphicsObject` or use a function field"
        } else {
            "; use a function field"
        };
        let mut refused: Vec<(String, Span)> = Vec::new();
        let mut cannot = |what: &str, at: Span| {
            refused.push((
                format!("`{class}` is not a QObject, so it cannot have {what}{advice}"),
                at,
            ));
        };
        t.signals.iter().for_each(|s| cannot("a `signal`", s.name.span));
        t.handlers.iter().for_each(|h| cannot("an `on` handler", h.span));
        for f in t.fields.iter().filter(|f| f.kind == FieldKind::Prop) {
            cannot("a `prop`", f.name.span);
        }
        if let Some(tree) = &t.tree {
            cannot("a tree of children", tree.ty.span);
        }
        for m in &t.methods {
            for (attr_name, what) in [("invokable", "`@invokable`"), ("qml", "`@qml`"), ("slot", "a `slot`")] {
                if attr(&m.attrs, attr_name).is_some() {
                    cannot(what, m.name.span);
                }
            }
            if m.is_slot {
                cannot("a `slot`", m.name.span);
            }
        }
        if attr(&t.attrs, "qml").is_some() {
            cannot("`@qml`", t.name.span);
        }
        for m in t.methods.iter().filter(|m| m.is_async) {
            let message = format!("an `async fn` needs a QObject, and `{class}` is not one");
            refused.push((message, m.name.span));
        }
        // A member with the name of an inherited one would hide it.
        let inherited: Vec<(String, Span)> = t
            .fields
            .iter()
            .map(|f| (f.name.text.clone(), f.name.span))
            .chain(
                t.methods
                    .iter()
                    .filter(|m| !m.is_override)
                    .map(|m| (m.name.text.clone(), m.name.span)),
            )
            .collect();
        for (member, at) in inherited {
            let owner = self.sym.ancestors(class).iter().skip(1).find_map(|a| {
                let has = a.is_extern && (a.methods.contains_key(&member) || a.fields.iter().any(|f| f.name == member));
                has.then(|| a.name.clone())
            });
            if let Some(owner) = owner {
                refused.push((format!("`{member}` is already a method of `{owner}`"), at));
            }
        }
        for (message, at) in refused {
            self.lw.error(message, at);
        }
    }

    fn adapted_signal(&self, t: &TypeDecl, signal: &str) -> bool {
        let key = (t.name.text.clone(), signal.to_string());
        self.qml.signals.contains_key(&key)
    }

    /// Which arguments of an adapted signal the form QML emits takes as a
    /// `QVariant`.
    fn converted_args(&self, t: &TypeDecl, s: &Signal) -> Vec<bool> {
        let key = (t.name.text.clone(), s.name.clone());
        let converted = self.qml.signals.get(&key).cloned();
        converted.unwrap_or_else(|| vec![false; s.params.len()])
    }

    /// The parameters of a signal for Cute code, and as QML reads them.
    fn signal_params(&mut self, t: &TypeDecl, s: &Signal) -> (Vec<String>, Vec<String>) {
        let mut typed = Vec::new();
        let mut facing = Vec::new();
        let raw = self.lw.raw_signal(s);
        for (p, converted) in s.params.iter().zip(self.converted_args(t, s)) {
            let name = cpp_name(&p.name);
            let ty = if raw {
                self.lw.cpp_raw(&p.ty)
            } else {
                self.lw.cpp(&p.ty)
            };
            let ty = format!("{ty} {name}");
            facing.push(if converted {
                format!("QVariant {name}")
            } else {
                ty.clone()
            });
            typed.push(ty);
        }
        (typed, facing)
    }

    /// The connections for the start of the constructor that stand between an
    /// emission by QML and Cute handlers: they pass on what an adapted signal
    /// is given, and stop a null object. Also defines the methods that Cute
    /// code emits adapted signals with.
    fn signal_bodies(&mut self, t: &TypeDecl, info: &TypeInfo) -> Vec<String> {
        let mut signals: Vec<_> = info.signals.values().flatten().cloned().collect();
        signals.sort_by_key(|s| s.def.start);
        let in_qml = self.qml.objects.contains(&t.name.text);
        signals.retain(|s| {
            let takes_object = s.params.iter().any(|p| matches!(p.ty, Ty::Object(_)));
            self.adapted_signal(t, &s.name) || in_qml && takes_object
        });
        let class = decl_name(&t.name.text);
        let mut connections = Vec::new();
        for s in signals {
            let (typed, facing) = self.signal_params(t, &s);
            let names: Vec<String> = s.params.iter().map(|p| cpp_name(&p.name)).collect();
            let member = Name {
                text: s.name.clone(),
                span: s.def,
            };
            let null_checks = self.null_checks(t, &member, &s.params, &names);
            if !self.adapted_signal(t, &s.name) {
                // The unused parameters have no names.
                let params: Vec<String> = s
                    .params
                    .iter()
                    .zip(&names)
                    .map(|(p, name)| {
                        // As `signal_params` declares it: QML is in the program.
                        let ty = self.lw.cpp_raw(&p.ty);
                        match p.ty {
                            Ty::Object(_) => format!("{ty} {name}"),
                            _ => ty,
                        }
                    })
                    .collect();
                let signal = self.lw.signal_ref(&t.name.text, &s.name, &class);
                connections.push(format!(
                    "this->cute_links.add(QObject::connect(this, {signal}, this, []({}) {{",
                    params.join(", ")
                ));
                connections.extend(null_checks);
                connections.push("}, Qt::DirectConnection));".into());
                continue;
            }
            let (cpp, sig) = (cpp_name(&s.name), qml::signal_name(&s.name));
            // What `cute_emit_` emits reaches the typed signal from there.
            let mut body = vec!["if (cute_origin.object == this) return;".to_string()];
            let mut args = Vec::new();
            let mut views = Vec::new();
            for (p, converted) in s.params.iter().zip(self.converted_args(t, &s)) {
                let name = cpp_name(&p.name);
                if converted {
                    let what = format!("{}.{}: parameter `{}`", t.name.text, s.name, p.name);
                    body.extend(self.convert(&p.ty, &name, &what, "this", "return;"));
                    args.push(format!("std::move(cute_in_{name})"));
                    views.push(self.qml_value(&name));
                } else {
                    args.push(name.clone());
                    views.push(name);
                }
            }
            body.extend(null_checks);
            body.push(format!("Q_EMIT {sig}({});", args.join(", ")));
            connections.push(format!(
                "this->cute_links.add(QObject::connect(this, &{class}::{cpp}, this, [this]({}, cute::Origin cute_origin) {{",
                facing.join(", ")
            ));
            connections.extend(body);
            // Direct: Cute handlers run during the emission.
            connections.push("}, Qt::DirectConnection));".into());
            self.define(
                t,
                format!("void {class}::{}({}) {{", qml::emit_name(&s.name), typed.join(", ")),
                vec![
                    // A handler may delete the object.
                    format!("const QPointer<{class}> cute_alive(this);"),
                    // QML first, as when QML emits: what a Cute handler then does
                    // cannot keep the emission from QML. A parameter may have the
                    // signal's name.
                    format!("Q_EMIT this->{cpp}({}, cute::Origin{{this}});", views.join(", ")),
                    "if (!cute_alive) return;".into(),
                    format!("Q_EMIT this->{sig}({});", names.join(", ")),
                ],
            );
        }
        connections
    }

    fn property_type(&mut self, ty: &Ty) -> String {
        match ty {
            Ty::Weak(n) => format!("{}*", self.lw.use_type(n)),
            _ => self.lw.cpp(ty),
        }
    }

    fn object_bodies(&mut self, t: &TypeDecl) {
        let Some(info) = self.sym.types.get(&t.name.text) else {
            return;
        };
        self.enter(t);
        self.check_abstract(t);
        let name = decl_name(&t.name.text);
        let base = self.lw.use_type(info.base.as_deref().unwrap_or("QObject"));

        // Bindings first: methods must know which properties are bound.
        let mut parts = TreeParts::default();
        if let Some(tree) = &t.tree {
            self.tree(tree, &t.name.text, &mut parts);
        }
        self.lw.bound = parts.bound.clone();

        let fields = self.sym.types[&t.name.text].fields.clone();
        self.lw.track_fields(&fields);
        self.lw.job = Some(Default::default());
        let mut lines = self.field_defaults(t);
        lines.extend(parts.build);
        let (init, params) = self.init_body(t);
        lines.extend(init);
        lines.extend(parts.bindings);
        self.lw.ctx.ret = Some(Ty::Unit);
        let (connections, _) = self.lw.capture(|lw| {
            lw.push_scope();
            for (h, child) in &parts.handlers {
                lw.emit(format!("{LINE_MARK}{}", h.span.start));
                let code = match child {
                    Some((var, class)) => lw.child_handler(h, &pointer(var), class),
                    None => lw.handler(h),
                };
                if let Some(code) = code {
                    lw.emit(format!("{code};"));
                }
            }
            for h in &t.handlers {
                lw.emit(format!("{LINE_MARK}{}", h.span.start));
                if let Some(code) = lw.handler(h) {
                    lw.emit(format!("{code};"));
                }
            }
            lw.pop_scope();
        });
        self.lw.ctx.ret = None;
        lines.extend(connections);

        let inits = self.lw.inits_of(&t.name.text);
        let parent = inits.first().and_then(|i| i.params.iter().position(|p| p.parent));
        // The base class takes the parent even when the body ignores it. Its
        // C++ name can differ: `parent` is also a method of QObject.
        let mut base_args = String::new();
        let mut params: Vec<String> = params
            .into_iter()
            .map(|p| p.trim_end_matches(" = nullptr").to_string())
            .collect();
        if let Some(p) = parent.and_then(|at| params.get_mut(at)) {
            base_args = p.rsplit(' ').next().unwrap_or_default().to_string();
            *p = p.trim_start_matches("[[maybe_unused]] ").to_string();
        }
        if let Some(base) = t.base.as_ref() {
            if self.sym.types.get(&base.text).is_some_and(|b| b.is_sealed) {
                let message = format!("nothing can derive from `{}`: only Qt makes one", base.text);
                self.lw.errors.push(Diagnostic::new(message, base.span));
            }
        }
        let base_inits = info.base.as_deref().map(|b| self.lw.inits_of(b)).unwrap_or_default();
        let parent_unused = !base_inits.iter().flat_map(|i| &i.params).any(|p| p.parent);
        let base_is_qt = info
            .base
            .as_deref()
            .is_some_and(|b| self.sym.types.get(b).is_some_and(|b| b.is_extern));
        // Qt may have no constructor that takes this parent alone.
        let parent_type = parent.and_then(|at| inits[0].params[at].ty.object().map(str::to_string));
        let not_taken = base_is_qt
            && parent_type.is_some_and(|ty| {
                !base_inits.iter().any(|i| {
                    i.params.iter().all(|p| p.optional || p.parent)
                        && i.params.first().is_some_and(|p| {
                            let takes = p.parent.then(|| p.ty.object()).flatten();
                            takes.is_some_and(|to| self.sym.upcast_distance(&ty, to).is_some())
                        })
                })
            });
        let plain = self.sym.is_plain(&t.name.text);
        if plain
            && !base_args.is_empty()
            && (parent_unused || not_taken)
            && t.inits.first().and_then(super_init).is_none()
        {
            let message = format!(
                "`{}` cannot pass `{base_args}` on: no constructor of its base takes it alone; start `init` with \
                 `super.init(...)`",
                t.name.text
            );
            self.lw.error(message, t.inits.first().map_or(t.name.span, |i| i.span));
        }
        if !plain && !base_args.is_empty() && (parent_unused || not_taken) {
            lines.insert(0, format!("this->setParent({base_args});"));
        }
        if not_taken || plain && parent_unused {
            base_args = String::new();
        }
        // Implied, not written with `super.init`.
        let held = self.sym.is_command(&t.name.text) && t.inits.first().and_then(super_init).is_none();
        if held && !base_args.is_empty() {
            base_args = held_by_parent(&base_args);
        }
        if let Some(args) = self.base_arguments(t, info, &base_args) {
            base_args = args;
        }
        // Records itself before the Qt base is made.
        let enroll = plain.then(|| format!("cute::Enroll<{name}>(static_cast<void *>(this), sizeof({name})), "));
        let enroll = enroll.unwrap_or_default();
        if self.sym.is_item_class(&t.name.text) {
            lines.insert(0, IN_ITEM.into());
        }
        // Before anything that can emit.
        lines.splice(0..0, self.signal_bodies(t, info));
        // The same constructor for each further type of parent.
        if inits.len() > 1 {
            let first = self.lw.cpp(&inits[0].params[0].ty);
            for init in &inits[1..] {
                let ty = self.lw.cpp(&init.params[0].ty);
                let head = format!("{name}::{name}({ty} parent) : {enroll}{base}({base_args}) {{");
                self.define(t, head, lines.clone());
            }
            let none = format!("{name}::{name}(std::nullptr_t) : {name}(static_cast<{first}>(nullptr)) {{");
            self.define(t, none, Vec::new());
        }
        self.define(
            t,
            format!("{name}::{name}({}) : {enroll}{base}({base_args}) {{", params.join(", ")),
            lines,
        );
        if attr(&t.attrs, "qml").is_some() {
            if let Creation::WithDefaults(params) = self.qml_creation(t) {
                self.default_constructor(t, &params);
            }
        }
        self.deinit(t);
        self.job_type_summary(t);
        for p in info.fields.iter().filter(|f| f.kind == FieldKind::Prop) {
            let ty = self.property_type(&p.ty);
            let value = if matches!(p.ty, Ty::Weak(_)) {
                format!("m_{}.data()", p.name)
            } else {
                format!("m_{}", p.name)
            };
            self.define(
                t,
                format!("void {name}::{}({ty} value) {{", p.setter.clone().unwrap_or_default()),
                vec![
                    format!("if (cute::same({value}, value)) return;"),
                    format!("m_{} = std::move(value);", p.name),
                    format!("Q_EMIT {}();", p.notify.clone().unwrap_or_default()),
                ],
            );
            if grows_in_place(&p.ty) {
                self.define(
                    t,
                    format!("void {name}::cute_add_{}(const {ty} &cute_added) {{", p.name),
                    vec![
                        "if (cute_added.isEmpty()) return;".to_string(),
                        format!("m_{} += cute_added;", p.name),
                        format!("Q_EMIT {}();", p.notify.clone().unwrap_or_default()),
                    ],
                );
            }
        }
        for m in &t.methods {
            self.method_body(t, m);
        }
        self.leave();
    }

    /// What the constructor hands to the base type; `parent` is the C++ name of
    /// its own parent parameter, if it has one.
    fn base_arguments(&mut self, t: &TypeDecl, info: &TypeInfo, parent: &str) -> Option<String> {
        if let Some(args) = self.lw.base_args.take() {
            return Some(args);
        }
        if t.inits.first().and_then(super_init).is_some() {
            return None;
        }
        let base = info.base.as_deref()?;
        let inits = self.lw.inits_of(base);
        if inits.iter().any(|i| i.argv) {
            return Some("cute::argc(), cute::argv()".into());
        }
        let has_parent = !parent.is_empty();
        let fits = |i: &&Rc<Init>| i.params.iter().all(|p| p.optional || p.parent && has_parent);
        let Some(init) = inits.iter().find(fits) else {
            if self
                .sym
                .types
                .get(base)
                .is_some_and(|b| !(b.is_extern && b.inits.is_empty()))
            {
                let at = t.inits.first().map_or(t.name.span, |i| i.span);
                let message = format!("`{base}` needs arguments: start `init` with `super.init(...)`");
                self.lw.error(message, at);
            }
            return None;
        };
        if self.sym.types[base].is_extern {
            return None;
        }
        let mut args: Vec<String> = Vec::new();
        for p in init.params.clone() {
            match &p.default {
                _ if p.parent && !parent.is_empty() => args.push(parent.to_string()),
                Some(e) => args.push(self.lw.default_value(e, &p.ty).code),
                None => return None,
            }
        }
        Some(args.join(", "))
    }

    /// An object must implement what its Qt base leaves pure virtual.
    fn check_abstract(&mut self, t: &TypeDecl) {
        let chain = self.sym.ancestors(&t.name.text);
        let mut missing = BTreeSet::new();
        for (i, ancestor) in chain.iter().enumerate() {
            for m in ancestor.methods.values().flatten().filter(|m| m.is_pure) {
                let implemented = chain[..i].iter().any(|d| {
                    if d.implements.contains(&m.name) {
                        return true;
                    }
                    let own = d.methods.get(&m.name);
                    own.is_some_and(|ms| ms.iter().any(|o| !o.is_pure && o.params.len() == m.params.len()))
                });
                if !implemented {
                    missing.insert(m.name.clone());
                }
            }
        }
        // Look only at the nearest Qt base: a subclass may already implement it.
        let nearest = chain.iter().find(|a| a.is_extern);
        if let Some(base) = nearest.filter(|b| !b.unmapped_pure.is_empty()) {
            let message = format!(
                "`{}` cannot be a base type: its `{}` has no Cute spelling, so it cannot be overridden",
                base.name,
                base.unmapped_pure.join("`, `")
            );
            self.lw.error(message, t.name.span);
        }
        if !missing.is_empty() {
            let list: Vec<String> = missing.iter().map(|m| format!("`{m}`")).collect();
            let message = format!("`{}` must override {}", t.name.text, list.join(", "));
            self.lw.error(message, t.name.span);
        }
    }

    // ----- trees -----

    fn tree<'t>(&mut self, root: &'t TreeNode, object: &str, parts: &mut TreeParts<'t>) {
        self.lw.push_scope();
        let mut nodes: Vec<(&'t TreeNode, String)> = Vec::new();
        let (build, _) = self.lw.capture(|lw| {
            for child in &root.children {
                build_child(lw, child, "this", object, &mut nodes, parts);
            }
        });
        parts.build = build;
        let root_node = (root, "this".to_string());
        for (node, var) in std::iter::once(&root_node).chain(&nodes) {
            let class = if var == "this" { object } else { &node.ty.text };
            for (prop, value) in &node.bindings {
                self.binding(node, var, class, prop, value, parts);
            }
            for h in &node.handlers {
                let child = if var == "this" {
                    None
                } else {
                    Some((var.clone(), class.to_string()))
                };
                parts.handlers.push((h, child));
            }
        }
        self.lw.pop_scope();
    }

    fn binding(&mut self, node: &TreeNode, var: &str, class: &str, prop: &Name, value: &Expr, parts: &mut TreeParts) {
        let Some(field) = self
            .sym
            .field_of(class, &prop.text)
            .filter(|f| f.kind == FieldKind::Prop)
        else {
            let message = format!("`{class}` has no property `{}`", prop.text);
            self.lw.error(message, prop.span);
            return;
        };
        self.lw.refs.push((prop.span, field.def));
        let Some(setter) = field.setter.clone() else {
            let message = format!("property `{}` is read-only", prop.text);
            self.lw.error(message, prop.span);
            return;
        };
        self.lw.deps = Some(Vec::new());
        let (mut lines, val) = self.lw.capture(|lw| lw.expr_as(value, &field.ty));
        let deps = self.lw.deps.take().unwrap_or_default();
        lines.push(format!("{var}->{setter}({});", val.code));
        let context = if var != "this" && self.sym.is_qobject(class) {
            pointer(var)
        } else {
            "this".to_string()
        };
        let mark = format!("{LINE_MARK}{}", value.span.start);
        if deps.is_empty() {
            // Nothing it reads can change: a plain assignment. A constant comes
            // before the `init` body, which may then change it; a value that
            // reads a field has to wait until `init` has set the field.
            let reads_self = lines
                .iter()
                .any(|l| l.replacen(&format!("{var}->"), "", 1).contains("this"));
            let out = if reads_self {
                &mut parts.bindings
            } else {
                &mut parts.build
            };
            out.push(mark);
            out.push("{".into());
            out.extend(lines);
            out.push("}".into());
            return;
        }
        let path = match &node.name {
            Some(name) => Some(format!("{}.{}", name.text, prop.text)),
            None if var == "this" => Some(prop.text.clone()),
            None => None,
        };
        if let Some(path) = path {
            parts.bound.insert(path, prop.span);
        }
        parts.count += 1;
        let name = format!("cute_eval{}", parts.count);
        let is_field = var.starts_with("this->") || var == "this";
        let captures = if is_field {
            "this".to_string()
        } else {
            format!("this, {var}")
        };
        parts.bindings.push(mark);
        parts.bindings.push(format!("const auto {name} = [{captures}]() {{"));
        // `this` is captured even when only the child is touched.
        if !lines.iter().any(|l| l.contains("this->")) {
            parts.bindings.push("(void)this;".into());
        }
        parts.bindings.extend(lines);
        parts.bindings.push("};".into());
        for dep in deps {
            parts.bindings.push(format!(
                "this->cute_links.add(QObject::connect({}, {}, {context}, {name}));",
                dep.sender, dep.signal
            ));
        }
        parts.bindings.push(format!("{name}();"));
    }
}

#[derive(Default)]
struct TreeParts<'t> {
    build: Vec<String>,
    bindings: Vec<String>,
    handlers: Vec<(&'t Handler, Option<(String, String)>)>,
    bound: HashMap<String, Span>,
    count: usize,
}

/// Creates one tree object, its children, and attaches it to its container.
fn build_child<'t>(
    lw: &mut Lowerer,
    node: &'t TreeNode,
    container: &str,
    container_class: &str,
    nodes: &mut Vec<(&'t TreeNode, String)>,
    parts: &mut TreeParts<'t>,
) {
    let class = node.ty.text.clone();
    let sym = lw.sym;
    let Some(info) = sym.types.get(&class).filter(|t| t.kind == TypeKind::Object) else {
        lw.error(format!("unknown object type `{class}`"), node.ty.span);
        return;
    };
    lw.refs.push((node.ty.span, info.def));
    // A node of an own class was marked where it is declared.
    if info.is_extern && sym.is_qt_thread(&class) {
        lw.refuse_thread(node.ty.span);
    }
    let object = Ty::Object(class.clone());
    // The most specific `@tree_child` method of the container wins.
    let attach = sym
        .ancestors(container_class)
        .iter()
        .flat_map(|t| t.methods.values().flatten())
        .filter(|m| m.tree_child && m.params.iter().skip(1).all(|p| p.optional))
        .filter_map(|m| {
            let target = m.params.first()?.ty.object()?.to_string();
            Some((sym.upcast_distance(&class, &target)?, m.name.clone()))
        })
        .min();
    let inits = if info.is_abstract {
        Vec::new()
    } else {
        lw.inits_of(&class)
    };
    let accepts_parent = |parent: Option<&str>| {
        inits.iter().any(|i| {
            i.params.iter().all(|p| p.optional || p.parent && parent.is_some())
                && parent.is_none_or(|c| {
                    let ty = i
                        .params
                        .iter()
                        .find(|p| p.parent)
                        .and_then(|p| p.ty.object().map(str::to_string));
                    ty.is_some_and(|t| sym.upcast_distance(c, &t).is_some())
                        && i.params.iter().take_while(|p| !p.parent).count() == 0
                })
        })
    };
    let argument = match &attach {
        Some(_) if accepts_parent(None) => String::new(),
        None if accepts_parent(Some(container_class)) => pointer(container),
        _ => {
            lw.error(
                format!("`{class}` cannot be placed inside `{container_class}`"),
                node.ty.span,
            );
            return;
        }
    };
    lw.emit(format!("{LINE_MARK}{}", node.ty.span.start));
    let cpp = lw.use_type(&class);
    let var = match &node.name {
        Some(name) => {
            let var = format!("this->{}", cpp_name(&name.text));
            lw.emit(format!("{var} = {};", new_object(sym, &class, &cpp, &argument)));
            var
        }
        None => {
            parts.count += 1;
            let var = format!("cute_node{}", parts.count);
            lw.emit(format!("auto *{var} = {};", new_object(sym, &class, &cpp, &argument)));
            var
        }
    };
    debug_assert!(object.object().is_some());
    nodes.push((node, var.clone()));
    for child in &node.children {
        build_child(lw, child, &var, &class, nodes, parts);
    }
    if let Some((_, method)) = attach {
        lw.emit(format!("{container}->{method}({});", pointer(&var)));
    } else if node.name.is_none() && node.children.is_empty() && node.bindings.is_empty() && node.handlers.is_empty() {
        lw.emit(format!("(void){var};"));
    }
}

/// The object behind a tree variable; named ones are `cute::Child` fields.
fn pointer(var: &str) -> String {
    if var.starts_with("this->") {
        format!("{var}.get()")
    } else {
        var.to_string()
    }
}

/// The `super.init(...)` call that starts this `init`.
fn super_init(init: &InitDecl) -> Option<Span> {
    let StmtKind::Expr(e) = &init.body.as_ref()?.stmts.first()?.kind else {
        return None;
    };
    let ExprKind::Call(callee, _) = &e.kind else {
        return None;
    };
    match &callee.kind {
        ExprKind::Member { obj, name, .. } if matches!(obj.kind, ExprKind::Super) && name.text == "init" => {
            Some(e.span)
        }
        _ => None,
    }
}

fn qualified(t: &TypeDecl) -> String {
    let name = decl_name(&t.name.text);
    if t.type_params.is_empty() {
        name
    } else {
        let params: Vec<&str> = t.type_params.iter().map(|p| p.text.as_str()).collect();
        format!("{name}<{}>", params.join(", "))
    }
}

/// Whether an override may spell `base` as `own`: integer widths and
/// nullability of pointers are not part of the C++ signature's meaning.
fn same_shape(base: &Ty, own: &Ty) -> bool {
    let strip = |t: &Ty| match t {
        Ty::Optional(t) if t.is_pointer() => (**t).clone(),
        t => t.clone(),
    };
    let (base, own) = (strip(base), strip(own));
    base == own || base.is_int() && own.is_int() || base.is_float() && own.is_float()
}

/// Whether an override gets this parameter as a pointer to const.
fn through_const_pointer(param: &ParamInfo, const_cast: bool) -> bool {
    param.pass == Pass::Pointer || const_cast && param.ty.object().is_some()
}

/// The name of the parameter that holds such a pointer.
fn const_name(name: &str) -> String {
    format!("cute_c_{name}")
}
