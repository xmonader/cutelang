//! Named modules. Each module is checked on its own, after the modules it
//! uses, in exactly the same way whether it is the one being compiled or one
//! of those; an importer then takes over what the check found.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::Path;
use std::rc::Rc;

use crate::ast::{Name, Program};
use crate::diag::{Diagnostic, SourceFile};
use crate::emit::{emit_module, Checked};
use crate::generics::{Need, Use};
use crate::parser;
use crate::symbols::Symbols;
use crate::{ast, qml};

/// What the compiler has to know about the surroundings of the files it checks.
#[derive(Default, Clone)]
pub struct Context {
    /// The namespace of the declarations; `None` for an unnamed module.
    pub module: Option<String>,
    /// The files that are compiled, among all the files of the build.
    pub own: Range<usize>,
    /// Every module used, directly or not, each after the ones it uses.
    pub deps: Vec<Rc<Export>>,
    /// The modules named in `USES`.
    pub direct: Vec<String>,
    /// The module whose private declarations are visible: a test is part of
    /// the module it tests.
    pub test_of: Option<String>,
    /// The program is compiled as its tests link it.
    pub for_tests: bool,
    /// Qt modules that the test files import, when the program is compiled
    /// without them to see whether they change it.
    pub also: Vec<String>,
}

impl Context {
    /// A named module can be imported by modules that are not known here.
    pub fn open(&self) -> bool {
        self.module.is_some() && self.test_of.is_none()
    }

    /// Whether names are rewritten: only a program without modules is left
    /// as it is.
    pub fn has_modules(&self) -> bool {
        self.module.is_some() || !self.deps.is_empty()
    }
}

/// What lowering the bodies of a module found, which an importer needs.
#[derive(Default)]
pub struct Facts {
    /// What generic code asks of its type arguments, and where it is used.
    pub needs: Vec<Need>,
    pub uses: Vec<Use>,
    /// Type parameters of classes that are used as keys.
    pub key_uses: HashSet<(String, String)>,
    /// The application classes that are constructed.
    pub applications: HashSet<String>,
    #[allow(dead_code)]
    /// Methods that are `virtual` in C++, as `(type, method)`.
    pub virtuals: HashSet<(String, String)>,
    /// What QML can see.
    #[allow(dead_code)]
    pub interface: qml::Interface,
    /// The files with template bodies of their own, as generated names.
    pub templates: Vec<String>,
}

/// A checked module, as its importers see it.
pub struct Export {
    pub name: String,
    pub own: Range<usize>,
    /// With canonical names.
    pub programs: Vec<Program>,
    pub sym: Symbols,
    pub facts: Facts,
}

/// One module of a build, or the files of the program or test that uses them.
pub struct Unit {
    pub module: Option<String>,
    /// Paths of the `.cute` files, without the test files.
    pub sources: Vec<String>,
    /// Test code without tests of its own.
    pub helpers: Vec<String>,
    pub tests: Vec<String>,
    /// The units named in `USES`, all before this one.
    pub uses: Vec<usize>,
    pub test_of: Option<String>,
}

pub struct Built {
    pub files: Vec<SourceFile>,
    /// The result for each unit, up to the first that has errors. The last
    /// one is the unit that was asked for.
    pub checked: Vec<Checked>,
    /// The errors of the first unit that has any.
    pub errors: Vec<Diagnostic>,
}

/// The programs of `files[ctx.own]`, or the syntax errors.
fn parse(files: &[SourceFile], own: Range<usize>) -> Result<Vec<Program>, Vec<Diagnostic>> {
    let mut programs = Vec::new();
    let mut errors = Vec::new();
    // The app's files first: a `fn assert` of theirs decides how the test
    // files are read.
    let mut mode = parser::Mode::Test;
    let mut order: Vec<usize> = own.collect();
    order.sort_by_key(|i| files[*i].is_test);
    for i in order {
        let file = &files[i];
        let file_mode = if file.is_test { mode } else { parser::Mode::Program };
        match parser::parse_in(&file.text, i, file_mode) {
            Ok(p) => {
                let is_assert = |item: &ast::Item| matches!(item, ast::Item::Fn(f) if f.name.text == "assert");
                if p.items.iter().any(is_assert) {
                    mode = parser::Mode::Program;
                }
                programs.push((i, p));
            }
            Err(d) => errors.push(d),
        }
    }
    programs.sort_by_key(|(i, _)| *i);
    if !errors.is_empty() {
        return Err(errors);
    }
    Ok(programs.into_iter().map(|(_, p)| p).collect())
}

/// The Qt modules that the test files among `own` import. A file that does not
/// parse was reported by the build that included it.
pub fn test_imports(files: &[SourceFile], own: Range<usize>) -> Vec<String> {
    let tests: Vec<SourceFile> = files[own].iter().filter(|f| f.is_test).cloned().collect();
    let programs = parse(&tests, 0..tests.len()).unwrap_or_default();
    let imports = programs.iter().flat_map(|p| &p.imports);
    imports
        .filter(|i| i.text.starts_with("Qt."))
        .map(|i| i.text.clone())
        .collect()
}

/// Parses and checks one unit. `files` begins with every source of the build.
pub fn check(
    files: &[SourceFile],
    ctx: Context,
    bindings: &Path,
    checked: bool,
) -> Result<(Vec<SourceFile>, Checked, Option<Export>), String> {
    let mut programs = match parse(files, ctx.own.clone()) {
        Ok(p) => p,
        Err(errors) => {
            let result = Checked {
                errors,
                ..Checked::default()
            };
            return Ok((files.to_vec(), result, None));
        }
    };
    let mut sym = Symbols::build(files.to_vec(), &mut programs, bindings, ctx.clone())?;
    // Only an unnamed module is compiled for its tests: a library is linked to
    // them as it is.
    let tested = ctx.for_tests || files[ctx.own.clone()].iter().any(|f| f.is_test);
    sym.testing = tested && ctx.module.is_none();
    sym.find_qml(&programs);
    sym.mark_const_methods(&programs);
    sym.adapt_owned_returns();
    sym.adapt_owned_params();
    sym.adapt_raw_returns();
    sym.check_conforming_signatures();
    sym.check_constants(&programs);
    let (mut result, facts) = emit_module(&sym, &programs, checked);
    shorten(&mut result.errors, ctx.module.as_deref());
    let files = sym.files.clone();
    let export = ctx.module.clone().filter(|_| ctx.test_of.is_none()).map(|name| Export {
        name,
        own: ctx.own.clone(),
        programs,
        sym,
        facts,
    });
    Ok((files, result, export))
}

/// Inside a module, its own names are shown as they are written there.
fn shorten(errors: &mut [Diagnostic], module: Option<&str>) {
    let Some(module) = module else { return };
    let prefix = format!("{module}.");
    for e in errors {
        let mut out = String::new();
        let mut rest = e.message.as_str();
        while let Some(at) = rest.find(&prefix) {
            let before = &rest[..at];
            let word = before.chars().next_back();
            let inside_word = word.is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '.');
            out.push_str(before);
            if inside_word {
                out.push_str(&prefix);
            }
            rest = &rest[at + prefix.len()..];
        }
        out.push_str(rest);
        e.message = out;
    }
}

/// The units that `index` uses, directly or not, in the order they are listed.
pub fn closure(units: &[Unit], index: usize) -> Vec<usize> {
    let mut seen = HashSet::new();
    let mut stack = units[index].uses.clone();
    while let Some(i) = stack.pop() {
        if seen.insert(i) {
            stack.extend(&units[i].uses);
        }
    }
    let mut out: Vec<usize> = seen.into_iter().collect();
    out.sort_unstable();
    out
}

/// Loads the sources of all units. `read` gives the text of a path.
pub fn load(
    units: &[Unit],
    read: &dyn Fn(&str) -> Result<String, String>,
) -> Result<(Vec<SourceFile>, Vec<Range<usize>>), String> {
    let mut files = Vec::new();
    let mut ranges = Vec::new();
    for unit in units {
        let start = files.len();
        let sources = unit.sources.iter().map(|p| (p, false, false));
        let helpers = unit.helpers.iter().map(|p| (p, true, true));
        let tests = unit.tests.iter().map(|p| (p, true, false));
        for (path, is_test, is_helper) in sources.chain(helpers).chain(tests) {
            let mut file = SourceFile::new(path.clone(), read(path)?);
            file.is_test = is_test;
            file.is_helper = is_helper;
            files.push(file);
        }
        ranges.push(start..files.len());
    }
    Ok((files, ranges))
}

/// Checks the units in order; the last one is the one to compile.
pub fn build(
    units: &[Unit],
    files: Vec<SourceFile>,
    ranges: &[Range<usize>],
    bindings: &Path,
    checked: bool,
    for_tests: bool,
    also: &[String],
) -> Result<Built, String> {
    let mut exports: HashMap<usize, Rc<Export>> = HashMap::new();
    let mut built = Built {
        files: files.clone(),
        checked: Vec::new(),
        errors: Vec::new(),
    };
    for (i, unit) in units.iter().enumerate() {
        let name = |j: &usize| units[*j].module.clone().unwrap_or_default();
        let ctx = Context {
            module: unit.module.clone(),
            own: ranges[i].clone(),
            deps: closure(units, i)
                .iter()
                .filter_map(|j| exports.get(j).cloned())
                .collect(),
            direct: unit.uses.iter().map(name).collect(),
            test_of: unit.test_of.clone(),
            for_tests: for_tests && i + 1 == units.len(),
            also: if i + 1 == units.len() {
                also.to_vec()
            } else {
                Vec::new()
            },
        };
        let (seen, result, export) = check(&files, ctx, bindings, checked)?;
        built.files = seen;
        if !result.errors.is_empty() {
            built.errors = result.errors;
            return Ok(built);
        }
        if let Some(export) = export {
            exports.insert(i, Rc::new(export));
        }
        built.checked.push(result);
    }
    Ok(built)
}

/// The `import` of a Qt module that a used module has, for its importers.
pub fn qt_imports(deps: &[Rc<Export>]) -> Vec<Name> {
    let imports = deps.iter().flat_map(|d| d.programs.iter().flat_map(|p| &p.imports));
    imports.filter(|i| i.text.starts_with("Qt.")).cloned().collect()
}

/// The generic requirements of the modules used.
pub fn needs(deps: &[Rc<Export>]) -> impl Iterator<Item = &Need> {
    deps.iter().flat_map(|d| &d.facts.needs)
}

/// Where the modules used instantiate their generic code.
pub fn uses(deps: &[Rc<Export>]) -> impl Iterator<Item = &Use> {
    deps.iter().flat_map(|d| &d.facts.uses)
}
