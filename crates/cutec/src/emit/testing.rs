//! A test file becomes one Qt Test class: `setup` and `cleanup` run around each
//! test, and each `test` is one of its slots.

use super::*;

/// Where a test item or `test fn` may not stand.
const NOT_A_TEST_FILE: &str = "belongs in a file listed in `cute_add_test`";

/// Qt Test calls these slots itself.
const RESERVED: &[&str] = &["init", "cleanup", "initTestCase", "cleanupTestCase"];

/// Names a slot cannot have: members of `QObject`, and macros of Qt and C.
const TAKEN: &[&str] = &[
    "CuteTests",
    "NULL",
    "assert",
    "bindableObjectName",
    "blockSignals",
    "childEvent",
    "children",
    "connect",
    "connectNotify",
    "customEvent",
    "deleteLater",
    "destroyed",
    "disconnect",
    "disconnectNotify",
    "dumpObjectInfo",
    "dumpObjectTree",
    "dynamicPropertyNames",
    "emit",
    "errno",
    "event",
    "eventFilter",
    "findChild",
    "findChildren",
    "foreach",
    "forever",
    "inherits",
    "installEventFilter",
    "isQuickItemType",
    "isSignalConnected",
    "isWidgetType",
    "isWindowType",
    "killTimer",
    "metaObject",
    "moveToThread",
    "objectName",
    "objectNameChanged",
    "offsetof",
    "parent",
    "property",
    "qt_metacall",
    "qt_metacast",
    "receivers",
    "removeEventFilter",
    "sender",
    "senderSignalIndex",
    "setObjectName",
    "setParent",
    "setProperty",
    "signals",
    "signalsBlocked",
    "slots",
    "startTimer",
    "staticMetaObject",
    "stderr",
    "stdin",
    "stdout",
    "thread",
    "timerEvent",
    "tr",
];

const DEFAULT_TIMEOUT: u64 = 5000;

/// The C++ and CTest name of a test.
fn slot_name(test: &str) -> String {
    let mut name: String = test
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' })
        .collect();
    if name.starts_with(|c: char| c.is_ascii_digit()) {
        name.insert(0, '_');
    }
    name = cpp_name(&name);
    // Qt Test takes `x_data` for the data of `x` and does not run it.
    if TAKEN.contains(&name.as_str()) || name.ends_with("_data") {
        name.push('_');
    }
    name
}

impl Emitter<'_> {
    /// `test` items and helpers stand in test files only.
    pub(super) fn check_test_file(&mut self, program: &Program, is_test: bool) {
        if is_test {
            return;
        }
        for item in &program.items {
            match item {
                Item::Test(t) => {
                    let word = match t.kind {
                        TestKind::Test => "test",
                        TestKind::Setup => "setup",
                        TestKind::Cleanup => "cleanup",
                    };
                    self.lw.error(format!("`{word}` {NOT_A_TEST_FILE}"), t.span);
                }
                Item::Fn(f) if f.is_test => self.lw.error(format!("`test fn` {NOT_A_TEST_FILE}"), f.name.span),
                _ => {}
            }
        }
    }

    /// A file of `HELPERS`: test code that several test files share.
    pub(super) fn helper_file(&mut self, program: &Program, programs: &[Program]) {
        self.printers(programs);
        for item in &program.items {
            if let Item::Test(t) = item {
                let message = "a helper file has no tests: list this file under `FILES`";
                self.lw.error(message, t.span);
            }
        }
    }

    /// The test class of one test file. `programs` is the whole module, whose
    /// structs and enums get printers for failure messages.
    pub(super) fn test_class(&mut self, program: &Program, programs: &[Program]) {
        self.printers(programs);
        self.defs
            .push("[[maybe_unused]] static const bool cute_prepared = cute::test::prepare();".into());
        self.defs.push(String::new());
        let mut slots: Vec<(String, &str)> = Vec::new();
        let mut setup = None;
        let mut cleanup = None;
        let mut bodies = Vec::new();
        for item in &program.items {
            let Item::Test(t) = item else { continue };
            match t.kind {
                TestKind::Test => {
                    let name = slot_name(&t.name);
                    let message = if t.name.is_empty() {
                        Some("a test needs a name".to_string())
                    } else if RESERVED.contains(&name.as_str()) {
                        Some(format!("a test cannot be called `{name}`"))
                    } else {
                        let same = slots.iter().find(|(n, _)| *n == name);
                        same.map(|(_, other)| {
                            format!("tests \"{other}\" and \"{}\" would both be called `{name}`", t.name)
                        })
                    };
                    if let Some(message) = message {
                        self.lw.error(message, t.span);
                    }
                    let timeout = self.timeout(t);
                    self.test_body(t, &format!("cute_test_{name}"));
                    let location = self.lw.location(t.span);
                    bodies.push(format!("void CuteTests::{name}() {{"));
                    bodies.push(if t.is_async {
                        format!("cute::test::run_async(&cute_test_{name}, {timeout}, {location});")
                    } else {
                        format!("cute::test::run(&cute_test_{name});")
                    });
                    bodies.push("}".into());
                    slots.push((name, &t.name));
                }
                TestKind::Setup | TestKind::Cleanup => {
                    let slot = if t.kind == TestKind::Setup {
                        &mut setup
                    } else {
                        &mut cleanup
                    };
                    if slot.replace(format!("cute_{}", t.name)).is_some() {
                        self.lw.error(format!("only one `{}` per file", t.name), t.span);
                        continue;
                    }
                    if t.is_async {
                        self.lw.error(format!("`{}` cannot be `async`", t.name), t.span);
                        continue;
                    }
                    if !t.attrs.is_empty() {
                        self.lw.error("`@timeout` needs an `async test`", t.span);
                    }
                    self.test_body(t, &format!("cute_{}", t.name));
                }
            }
        }
        self.defs.push("void CuteTests::init() {".into());
        let cleanup = cleanup.map_or("nullptr".to_string(), |f| format!("&{f}"));
        self.defs.push(format!("cute::test::begin({cleanup});"));
        if let Some(setup) = setup {
            self.defs.push(format!("cute::test::run(&{setup});"));
            // When `init` fails, Qt Test skips the test and `cleanup` with it.
            self.defs
                .push("if (QTest::currentTestFailed()) cute::test::end();".into());
        }
        self.defs.push("}".into());
        self.defs.push("void CuteTests::cleanup() {".into());
        self.defs.push("cute::test::end();".into());
        self.defs.push("}".into());
        self.defs.extend(bodies);
        self.defs.push(String::new());
        self.defs.push("QTEST_MAIN(CuteTests)".into());

        self.decls.push("class CuteTests : public QObject {".into());
        self.decls.push("Q_OBJECT".into());
        self.decls.push("private Q_SLOTS:".into());
        self.decls.push("void init();".into());
        self.decls.push("void cleanup();".into());
        self.decls
            .extend(slots.iter().map(|(name, _)| format!("void {name}();")));
        self.decls.push("};".into());
        self.decls.push(String::new());
    }

    fn timeout(&mut self, t: &TestDecl) -> u64 {
        let mut timeout = DEFAULT_TIMEOUT;
        for attr in &t.attrs {
            if attr.name != "timeout" {
                self.lw.error(format!("a test has no `@{}`", attr.name), t.span);
            } else if !t.is_async {
                self.lw.error("`@timeout` needs an `async test`", t.span);
            } else {
                match attr.args.as_slice() {
                    // `QTimer` counts in an `int`.
                    [(label, value)] if label.is_empty() => match value.parse() {
                        Ok(ms @ 1..=2_147_483_647) => timeout = ms,
                        _ => self
                            .lw
                            .error("`@timeout` takes milliseconds, for example `@timeout(2000)`", t.span),
                    },
                    _ => self
                        .lw
                        .error("`@timeout` takes milliseconds, for example `@timeout(2000)`", t.span),
                }
            }
        }
        timeout
    }

    /// The function behind one `test`, `setup` or `cleanup`.
    fn test_body(&mut self, t: &TestDecl, name: &str) {
        self.lw.ctx.in_test = true;
        self.lw.ctx.may_assert = true;
        self.lw.ctx.in_fixture = t.kind != TestKind::Test;
        let is_async = t.is_async && t.kind == TestKind::Test;
        let (lines, _) = self.function_body(&[], &[], &Ty::Unit, is_async, &t.body, t.span);
        self.lw.ctx = Default::default();
        let ret = if is_async { "QCoro::Task<void>" } else { "void" };
        self.defs.push(format!("static {ret} {name}() {{"));
        self.defs.extend(lines);
        self.defs.push(LINE_RESET.into());
        self.defs.push("}".into());
        self.defs.push(String::new());
    }

    /// `cute_repr` for every struct and enum a test can see, found by argument
    /// lookup: those of its own files, and in their namespaces those of the
    /// modules used. The tests of a library are compiled apart from it, so
    /// their module is one of the modules used, private types included.
    fn printers(&mut self, programs: &[Program]) {
        let own: Vec<&Item> = programs.iter().flat_map(|p| &p.items).collect();
        let (heads, bodies) = self.printers_of(&own, true);
        self.defs.extend(heads);
        self.defs.extend(bodies);
        let sym = self.sym;
        let mut all_heads = Vec::new();
        let mut all_bodies = Vec::new();
        for dep in &sym.ctx.deps {
            let tested = sym.ctx.test_of.as_deref() == Some(dep.name.as_str());
            let items: Vec<&Item> = dep.programs.iter().flat_map(|p| &p.items).collect();
            let (heads, bodies) = self.printers_of(&items, tested);
            for (lines, all) in [(heads, &mut all_heads), (bodies, &mut all_bodies)] {
                if !lines.is_empty() {
                    all.push(format!("namespace {} {{", dep.name));
                    all.extend(lines);
                    all.push(format!("}} // namespace {}", dep.name));
                }
            }
        }
        self.foreign = all_heads;
        self.foreign.append(&mut all_bodies);
    }

    /// The declarations and definitions of the printers of the structs and
    /// enums among `items`.
    fn printers_of(&self, items: &[&Item], private: bool) -> (Vec<String>, Vec<String>) {
        let mut heads = Vec::new();
        let mut bodies = Vec::new();
        for item in items {
            let (name, lines) = match item {
                Item::Type(t) if t.kind == TypeKind::Struct && (private || !t.is_private) => {
                    let Some(info) = self.sym.types.get(&t.name.text).filter(|i| !i.is_extern) else {
                        continue;
                    };
                    let fields: Vec<(String, String)> =
                        info.fields.iter().map(|f| (f.name.clone(), f.getter.clone())).collect();
                    let text = record(crate::resolve::local(&t.name.text), "v", &fields);
                    (&t.name.text, vec![format!("return {text};")])
                }
                Item::Enum(e) if private || !e.is_private => {
                    let Some(info) = self.sym.enums.get(&e.name.text).filter(|i| !i.is_extern) else {
                        continue;
                    };
                    let mut lines = Vec::new();
                    for (i, case) in info.cases.iter().enumerate() {
                        if info.is_plain() {
                            let value = format!("{}::{}", self.sym.global_name(&info.name), cpp_name(&case.name));
                            lines.push(format!("if (v == {value}) return QStringLiteral(\"{}\");", case.name));
                        } else {
                            let fields: Vec<(String, String)> =
                                case.fields.iter().map(|(n, _)| (n.clone(), cpp_name(n))).collect();
                            let text = record(&case.name, "c", &fields);
                            lines.push(if fields.is_empty() {
                                format!("if (v.cute_data.index() == {i}) return {text};")
                            } else {
                                format!(
                                    "if (const auto *c = std::get_if<{i}>(&v.cute_data)) return {};",
                                    text.replace("c.", "c->")
                                )
                            });
                        }
                    }
                    lines.push("return QStringLiteral(\"?\");".into());
                    (&e.name.text, lines)
                }
                _ => continue,
            };
            let head = format!(
                "[[maybe_unused]] static QString cute_repr([[maybe_unused]] const {} &v)",
                decl_name(name)
            );
            heads.push(format!("{head};"));
            bodies.push(format!("{head} {{"));
            bodies.extend(lines);
            bodies.push("}".into());
        }
        (heads, bodies)
    }
}

/// C++ for `Name(field: value, ...)`; `fields` holds Cute and C++ names.
fn record(name: &str, value: &str, fields: &[(String, String)]) -> String {
    let parts: Vec<String> = fields
        .iter()
        .map(|(cute, cpp)| format!("{{\"{cute}\", cute::test::repr({value}.{cpp})}}"))
        .collect();
    format!("cute::test::record(\"{name}\", {{{}}})", parts.join(", "))
}

#[cfg(test)]
mod tests {
    use super::slot_name;

    #[test]
    fn slot_names() {
        assert_eq!(slot_name("adds an item"), "adds_an_item");
        assert_eq!(slot_name("2 rows: a-b"), "_2_rows__a_b");
        assert_eq!(slot_name("event"), "event_");
        assert_eq!(slot_name("load data"), "load_data_");
        assert_eq!(slot_name("delete"), cpp_name_of("delete"));
    }

    fn cpp_name_of(name: &str) -> String {
        crate::symbols::cpp_name(name)
    }
}
