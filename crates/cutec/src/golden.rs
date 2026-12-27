//! Golden tests: `tests/parse/*.cute` against their syntax tree and
//! `tests/emit/*.cute` against the generated C++. `CUTE_BLESS=1 cargo test`
//! rewrites the expected files; review the diff before committing it.

use std::path::{Path, PathBuf};

use crate::diag::SourceFile;
use crate::{analyze, fmt, parser};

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
        let (files, checked) = analyze(vec![file], &root().join("bindings/qt6"), false, false).expect("bindings");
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
