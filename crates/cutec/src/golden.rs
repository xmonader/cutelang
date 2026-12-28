//! Golden tests: `tests/parse/*.cute` against their syntax tree and
//! `tests/emit/*.cute` against the generated C++. `CUTE_BLESS=1 cargo test`
//! rewrites the expected files; review the diff before committing it.

use std::path::{Path, PathBuf};

use crate::diag::SourceFile;
use crate::{analyze, fmt, manifest, modules, parser};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn cute_files(dir: &str) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut dirs = vec![root().join(dir)];
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(&dir).expect("test directory").flatten() {
            let path = entry.path();
            if path.is_dir() {
                dirs.push(path);
            } else if path.extension().is_some_and(|e| e == "cute") {
                out.push(path);
            }
        }
    }
    out.sort();
    assert!(!out.is_empty(), "no .cute files in {dir}");
    out
}

/// Returns what differs, or `None`.
fn compare(expected: &Path, actual: &str) -> Option<String> {
    if std::env::var_os("CUTE_BLESS").is_some() {
        std::fs::write(expected, actual).expect("write golden file");
        return None;
    }
    let want = std::fs::read_to_string(expected).unwrap_or_default();
    if want == actual {
        return None;
    }
    let line = want.lines().zip(actual.lines()).take_while(|(a, b)| a == b).count();
    Some(format!(
        "{}:{}: expected `{}`, got `{}`",
        expected.display(),
        line + 1,
        want.lines().nth(line).unwrap_or("<end>"),
        actual.lines().nth(line).unwrap_or("<end>")
    ))
}

#[test]
fn syntax_trees() {
    let mut wrong = Vec::new();
    for path in cute_files("tests/parse") {
        let text = std::fs::read_to_string(&path).expect("read test");
        let dump = match parser::parse(&text, 0) {
            Ok(program) => {
                let dump = format!("{program:#?}\n");
                let lines = dump.lines().filter(|l| !l.trim_start().starts_with("span: "));
                lines.map(|l| format!("{l}\n")).collect()
            }
            Err(d) => SourceFile::new("input", text).render(&d),
        };
        wrong.extend(compare(&path.with_extension("ast"), &dump));
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn generated_code() {
    let mut wrong = Vec::new();
    for path in cute_files("tests/emit") {
        let text = std::fs::read_to_string(&path).expect("read test");
        let name = path.file_name().expect("file name").to_string_lossy().into_owned();
        let file = SourceFile::new(name, text);
        let (files, checked) = analyze(vec![file], &root().join("bindings/qt6"), false).expect("bindings");
        let errors: Vec<String> = checked.errors.iter().map(|d| files[d.span.file].render(d)).collect();
        assert!(errors.is_empty(), "{}", errors.join("\n"));
        wrong.extend(compare(&path.with_extension("h"), &checked.outputs[0].header));
        wrong.extend(compare(&path.with_extension("cpp"), &checked.outputs[0].source));
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The formatter agrees with how the repository's own Cute code is written.
#[test]
fn formatting_changes_nothing() {
    let files = ["examples", "tests/check", "tests/qml", "tests/run", "tests/testing"]
        .into_iter()
        .flat_map(cute_files);
    for path in files {
        let text = std::fs::read_to_string(&path).expect("read test");
        let formatted = fmt::format(&text).unwrap_or_else(|d| panic!("{}: {}", path.display(), d.message));
        assert!(formatted == text, "`cutec fmt` would change {}", path.display());
    }
}

/// Nothing may differ between a module compiled alone and one that another
/// module is compiled against: the same errors, the same C++.
#[test]
fn a_module_is_the_same_alone_and_imported() {
    let dir = root().join("tests/run/multi");
    let source = |name: &str| dir.join(name).display().to_string();
    let models = format!(
        "module Models\nsource {}\nsource {}",
        source("models/item.cute"),
        source("models/node.cute")
    );
    let store = format!("module Store\nsource {}\nuses models", source("store/shop.cute"));
    let app = format!("source {}\nuses models\nuses store", source("app/main.cute"));
    let read = |p: &Path| {
        let known = [("models", &models), ("store", &store), ("app", &app)];
        let found = known.iter().find(|(name, _)| Path::new(name) == p);
        found
            .map(|(_, text)| text.to_string())
            .ok_or_else(|| "no manifest".into())
    };
    let compile = |manifest: &str| {
        let units = manifest::units(Path::new(manifest), &read).expect("manifests");
        let text = |p: &str| std::fs::read_to_string(p).map_err(|e| e.to_string());
        let (files, ranges) = modules::load(&units, &text).expect("sources");
        let built =
            modules::build(&units, files, &ranges, &root().join("bindings/qt6"), false, false, &[]).expect("bindings");
        let errors: Vec<&String> = built.errors.iter().map(|d| &d.message).collect();
        assert!(errors.is_empty(), "{manifest}: {errors:?}");
        let cpp = |c: &crate::emit::Checked| {
            let outputs = c.outputs.iter();
            let text = outputs.map(|o| format!("{}{}{:?}", o.header, o.source, o.templates));
            text.collect::<String>()
        };
        built.checked.iter().map(cpp).collect::<Vec<String>>()
    };
    let whole = compile("app");
    for (i, alone) in ["models", "store"].into_iter().enumerate() {
        let alone = compile(alone);
        assert!(!alone[i].is_empty());
        assert_eq!(alone[i], whole[i]);
    }
}
