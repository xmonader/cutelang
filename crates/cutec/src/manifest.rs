//! The manifest of a module, which CMake writes and `cutec` reads:
//!
//! ```text
//! module Models
//! source /abs/item.cute
//! uses /abs/path/Store.manifest
//! helper /abs/fakes.cute
//! test /abs/item_test.cute
//! ```
//!
//! `module` is left out for an unnamed one. A manifest with `test` lines and a
//! module tests that module; its files see the private declarations.

use std::path::{Path, PathBuf};

use crate::modules::Unit;
use crate::symbols::cpp_name;

#[derive(Default)]
pub struct Manifest {
    pub module: Option<String>,
    pub sources: Vec<String>,
    pub tests: Vec<String>,
    pub helpers: Vec<String>,
    /// Manifests of the modules used.
    pub uses: Vec<PathBuf>,
}

/// Qt and Cute have these.
const TAKEN: &[&str] = &["Qt", "Cute", "Test"];

fn check_name(name: &str) -> Result<(), String> {
    let mut chars = name.chars();
    let shaped = chars.next().is_some_and(|c| c.is_ascii_uppercase()) && chars.all(|c| c.is_ascii_alphanumeric());
    let qt_class = name
        .strip_prefix('Q')
        .is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_uppercase()));
    // C++ has some of these words for itself.
    let reserved = cpp_name(name) != name;
    if !shaped || TAKEN.contains(&name) || qt_class || reserved {
        return Err(format!(
            "`{name}` cannot be the name of a module: use letters and digits, begin with a capital, \
             and avoid `Qt`, `Cute`, `Test` and names like Qt's classes"
        ));
    }
    Ok(())
}

pub fn parse(text: &str, path: &Path) -> Result<Manifest, String> {
    let mut m = Manifest::default();
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let (key, value) = line.split_once(' ').unwrap_or((line, ""));
        match key {
            "module" => {
                check_name(value)?;
                m.module = Some(value.to_string());
            }
            "source" => m.sources.push(value.to_string()),
            "test" => m.tests.push(value.to_string()),
            "helper" => m.helpers.push(value.to_string()),
            "uses" => m.uses.push(value.into()),
            _ => return Err(format!("{}: unknown line `{line}`; re-run cmake", path.display())),
        }
    }
    if m.sources.is_empty() && m.tests.is_empty() {
        return Err(format!("{} lists no files; re-run cmake", path.display()));
    }
    Ok(m)
}

struct Graph<'a> {
    read: &'a dyn Fn(&Path) -> Result<String, String>,
    units: Vec<Unit>,
    /// The manifest of each unit.
    paths: Vec<PathBuf>,
    /// Manifests being read, with their module names, for cycles.
    open: Vec<(PathBuf, String)>,
}

impl Graph<'_> {
    fn manifest(&self, path: &Path) -> Result<Manifest, String> {
        let text = (self.read)(path).map_err(|e| format!("cannot read {}: {e}; re-run cmake", path.display()))?;
        parse(&text, path)
    }

    /// Adds the units that `path` needs and then its own; gives its index.
    fn visit(&mut self, path: &Path) -> Result<usize, String> {
        if let Some(i) = self.paths.iter().position(|p| p == path) {
            return Ok(i);
        }
        let m = self.manifest(path)?;
        let Some(name) = m.module else {
            return Err(format!("{} is used but names no module", path.display()));
        };
        if let Some(start) = self.open.iter().position(|(p, _)| p == path) {
            let mut names: Vec<String> = self.open[start..].iter().map(|(_, n)| format!("`{n}`")).collect();
            names.push(format!("`{name}`"));
            return Err(format!(
                "modules import each other: {}; move what both need into a third module",
                names.join(" -> ")
            ));
        }
        self.open.push((path.to_path_buf(), name.clone()));
        let uses = self.uses(&m.uses)?;
        self.open.pop();
        if let Some(other) = self.units.iter().position(|u| u.module.as_ref() == Some(&name)) {
            return Err(format!(
                "two modules are called `{name}`: {} and {}",
                self.paths[other].display(),
                path.display()
            ));
        }
        self.units.push(Unit {
            module: Some(name),
            sources: m.sources,
            helpers: Vec::new(),
            tests: Vec::new(),
            uses,
            test_of: None,
        });
        self.paths.push(path.to_path_buf());
        Ok(self.units.len() - 1)
    }

    fn uses(&mut self, paths: &[PathBuf]) -> Result<Vec<usize>, String> {
        paths.iter().map(|p| self.visit(p)).collect()
    }
}

/// The units to check for the manifest at `path`, the one it describes last.
pub fn units(path: &Path, read: &dyn Fn(&Path) -> Result<String, String>) -> Result<Vec<Unit>, String> {
    let mut graph = Graph {
        read,
        units: Vec::new(),
        paths: Vec::new(),
        open: Vec::new(),
    };
    let m = graph.manifest(path)?;
    if let Some(name) = &m.module {
        graph.open.push((path.to_path_buf(), name.clone()));
    }
    let mut uses = graph.uses(&m.uses)?;
    graph.open.clear();
    let tests_module = m.module.is_some() && !m.tests.is_empty();
    let mut test_of = None;
    let (mut module, mut sources) = (m.module, m.sources);
    if tests_module {
        // The module as its other users see it, then the test on top.
        test_of = module.take();
        // A library for the tests may use the tested one, which is then a
        // unit already.
        let tested = std::mem::take(&mut sources);
        match graph.units.iter().position(|u| u.module == test_of) {
            Some(i) if !uses.contains(&i) => uses.push(i),
            Some(_) => {}
            None => {
                graph.units.push(Unit {
                    module: test_of.clone(),
                    sources: tested,
                    helpers: Vec::new(),
                    tests: Vec::new(),
                    uses: uses.clone(),
                    test_of: None,
                });
                uses.push(graph.units.len() - 1);
            }
        }
    }
    graph.units.push(Unit {
        module,
        sources,
        helpers: m.helpers,
        tests: m.tests,
        uses,
        test_of,
    });
    Ok(graph.units)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn graph(files: &[(&str, &str)]) -> Result<Vec<Unit>, String> {
        let read = |p: &Path| {
            let found = files.iter().find(|(name, _)| Path::new(name) == p);
            found
                .map(|(_, text)| text.to_string())
                .ok_or_else(|| "not found".into())
        };
        units(Path::new(files[0].0), &read)
    }

    fn message(files: &[(&str, &str)]) -> String {
        graph(files).err().unwrap_or_default()
    }

    #[test]
    fn modules_come_after_what_they_use() {
        let units = graph(&[
            ("app", "source a.cute\nuses s\nuses m"),
            ("s", "module Store\nsource s.cute\nuses m"),
            ("m", "module Models\nsource m.cute"),
        ])
        .unwrap();
        let names: Vec<Option<&str>> = units.iter().map(|u| u.module.as_deref()).collect();
        assert_eq!(names, [Some("Models"), Some("Store"), None]);
        assert_eq!(units[2].uses, [1, 0]);
    }

    #[test]
    fn a_tested_module_that_a_library_of_the_test_uses_is_one_unit() {
        let units = graph(&[
            ("t", "module Models\nsource m.cute\nuses r\ntest t.cute"),
            ("r", "module Rig\nsource r.cute\nuses m"),
            ("m", "module Models\nsource m.cute"),
        ])
        .unwrap();
        let names: Vec<Option<&str>> = units.iter().map(|u| u.module.as_deref()).collect();
        assert_eq!(names, [Some("Models"), Some("Rig"), None]);
        assert_eq!(units[2].uses, [1, 0]);
        assert_eq!(units[2].test_of.as_deref(), Some("Models"));
    }

    #[test]
    fn a_cycle_is_named() {
        let text = message(&[
            ("m", "module Models\nsource m.cute\nuses s"),
            ("s", "module Store\nsource s.cute\nuses m"),
        ]);
        assert!(text.contains("`Models` -> `Store` -> `Models`"), "{text}");
    }

    #[test]
    fn bad_names_and_missing_manifests_are_reported() {
        // `Q` before a small letter is not how Qt names its classes.
        assert!(message(&[("m", "module Queue\nsource m.cute")]).is_empty());
        for bad in ["qt", "Qt", "QList", "My_Lib", "EOF", "NULL"] {
            let text = message(&[("m", &format!("module {bad}\nsource m.cute"))]);
            assert!(text.contains("cannot be the name"), "{bad}: {text}");
        }
        let text = message(&[("app", "source a.cute\nuses gone")]);
        assert!(text.contains("re-run cmake"), "{text}");
    }
}
