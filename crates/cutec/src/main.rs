mod ast;
mod background;
mod borrow;
mod callbacks;
mod deletes;
mod diag;
mod emit;
mod fmt;
mod generics;
#[cfg(test)]
mod golden;
mod lexer;
mod lower;
mod lsp;
mod manifest;
mod modules;
mod parser;
mod qml;
mod resolve;
mod symbols;
mod types;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use crate::diag::SourceFile;
use crate::emit::Checked;
use crate::modules::{Built, Context, Unit};

const USAGE: &str = "\
usage: cutec compile <file.cute>... [--test FILE] [--helper FILE] --out-dir DIR [--bindings DIR] [--checked]
                     [--for-tests | --tests-only]
       cutec check <file.cute>... [--bindings DIR]
       cutec compile --manifest FILE --out-dir DIR [--bindings DIR] [--checked]
       cutec check --manifest FILE [--bindings DIR]
       cutec fmt [--check] <file.cute>...
       cutec lsp [--bindings DIR]

All files of one command form one module and see each other's declarations.
`--test FILE` adds a file of tests to it; `fn main` is then left out.
`--helper FILE` adds test code without tests of its own.
`--for-tests` compiles the program as its tests link it, without `fn main`.
`--tests-only` writes only the test files, which use a `--for-tests` build.
`--manifest FILE` names the files and the modules used, as CMake writes them.
fmt rewrites files in place; with --check it only lists files that would change.
  --checked   guard borrowed objects and integer narrowing at run time";

/// A front-end failure that is not a problem in the source text.
type Failure = String;

struct Options {
    files: Vec<String>,
    tests: Vec<String>,
    helpers: Vec<String>,
    for_tests: bool,
    tests_only: bool,
    out_dir: Option<PathBuf>,
    manifest: Option<PathBuf>,
    bindings: PathBuf,
    checked: bool,
}

fn parse_options(args: &[String]) -> Result<Options, Failure> {
    let mut opts = Options {
        files: Vec::new(),
        tests: Vec::new(),
        helpers: Vec::new(),
        for_tests: false,
        tests_only: false,
        out_dir: None,
        manifest: None,
        bindings: default_bindings(),
        checked: false,
    };
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        let mut value = || it.next().ok_or_else(|| format!("{arg} needs a value"));
        match arg.as_str() {
            "--out-dir" => opts.out_dir = Some(value()?.into()),
            "--bindings" => opts.bindings = value()?.into(),
            "--checked" => opts.checked = true,
            "--manifest" => opts.manifest = Some(value()?.into()),
            "--test" => opts.tests.push(value()?.clone()),
            "--helper" => opts.helpers.push(value()?.clone()),
            "--for-tests" => opts.for_tests = true,
            "--tests-only" => opts.tests_only = true,
            flag if flag.starts_with('-') => return Err(format!("unknown option {flag}")),
            file => opts.files.push(file.to_string()),
        }
    }
    let listed = !opts.files.is_empty() || !opts.tests.is_empty() || !opts.helpers.is_empty();
    if opts.manifest.is_some() && listed {
        return Err("--manifest names the files; do not list them too".into());
    }
    if opts.manifest.is_none() && !listed {
        return Err("no input files".into());
    }
    Ok(opts)
}

/// `$CUTE_BINDINGS_DIR`, else the bindings of the install that holds this
/// `bin/cutec` (`share/cute/bindings/qt6`), else those of the source tree that
/// holds `target/<profile>/cutec` (`bindings/qt6`). Only these two places are
/// looked at: a walk up the directories would reach a source tree that
/// contains an install.
fn default_bindings() -> PathBuf {
    if let Some(dir) = std::env::var_os("CUTE_BINDINGS_DIR") {
        return dir.into();
    }
    let exe = std::env::current_exe().unwrap_or_default();
    let bin = exe.parent().unwrap_or(Path::new("."));
    [bin.join("../share/cute/bindings/qt6"), bin.join("../../bindings/qt6")]
        .into_iter()
        .find(|dir| dir.is_dir())
        .unwrap_or_else(|| "bindings/qt6".into())
}

/// Parses and checks a program of one unnamed module.
pub fn analyze(files: Vec<SourceFile>, bindings: &Path, checked: bool) -> Result<(Vec<SourceFile>, Checked), Failure> {
    let ctx = Context {
        own: 0..files.len(),
        ..Context::default()
    };
    let (files, checked, _) = modules::check(&files, ctx, bindings, checked)?;
    Ok((files, checked))
}

/// Rewriting an unchanged file would make the C++ build recompile it.
fn write_if_changed(path: &Path, text: &str) -> Result<(), Failure> {
    if std::fs::read_to_string(path).is_ok_and(|old| old == text) {
        return Ok(());
    }
    std::fs::write(path, text).map_err(|e| format!("cannot write {}: {e}", path.display()))
}

fn build(args: &[String], write: bool) -> Result<ExitCode, Failure> {
    let opts = parse_options(args)?;
    let out_dir = match (&opts.out_dir, write) {
        (Some(dir), true) => Some(dir.clone()),
        (None, true) => return Err("compile needs --out-dir".into()),
        _ => None,
    };
    let mut units = match &opts.manifest {
        Some(path) => {
            let read = |p: &Path| std::fs::read_to_string(p).map_err(|e| e.to_string());
            manifest::units(path, &read)?
        }
        None => vec![Unit {
            module: None,
            sources: opts.files.clone(),
            helpers: opts.helpers.clone(),
            tests: opts.tests.clone(),
            uses: Vec::new(),
            test_of: None,
        }],
    };
    // A manifest is written by CMake, which has to see the change.
    let hint = if opts.manifest.is_some() { "; re-run cmake" } else { "" };
    let read = |path: &str| std::fs::read_to_string(path).map_err(|e| format!("cannot read {path}: {e}{hint}"));
    let (files, ranges) = modules::load(&units, &read)?;
    let mut built = modules::build(
        &units,
        files,
        &ranges,
        &opts.bindings,
        opts.checked,
        opts.for_tests,
        &[],
    )?;
    if opts.tests_only && built.errors.is_empty() {
        // The tests of a library link the library itself; those of a program
        // link one build of it, which these files must not change.
        if let Some(last) = units.last_mut().filter(|u| !u.sources.is_empty()) {
            // The same names are visible, so that only the tests make a difference.
            let also = ranges
                .last()
                .map(|own| modules::test_imports(&built.files, own.clone()));
            last.helpers.clear();
            last.tests.clear();
            let (files, ranges) = modules::load(&units, &read)?;
            let alone = modules::build(
                &units,
                files,
                &ranges,
                &opts.bindings,
                opts.checked,
                true,
                &also.unwrap_or_default(),
            )?;
            drop_app_outputs(&mut built, &alone);
        }
    }
    if !built.errors.is_empty() {
        for d in &built.errors {
            eprint!("{}", built.files[d.span.file].render(d));
        }
        return Ok(ExitCode::FAILURE);
    }
    if let (Some(dir), Some(result)) = (out_dir, built.checked.last()) {
        std::fs::create_dir_all(&dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
        for out in &result.outputs {
            write_if_changed(&dir.join(format!("{}.cute.h", out.stem)), &out.header)?;
            write_if_changed(&dir.join(format!("{}.cute.cpp", out.stem)), &out.source)?;
            if let Some(templates) = &out.templates {
                write_if_changed(&dir.join(format!("{}.cute.tpl.h", out.stem)), templates)?;
            }
        }
        for (name, text) in &result.support {
            write_if_changed(&dir.join(name), text)?;
        }
    }
    Ok(ExitCode::SUCCESS)
}

/// Keeps the outputs of the test files, and reports test files that would need
/// other C++ for the program than `alone`, its build without them.
fn drop_app_outputs(built: &mut Built, alone: &Built) {
    let (Some(with), Some(alone)) = (built.checked.last_mut(), alone.checked.last()) else {
        return;
    };
    let differs = |(a, b): &(&emit::Output, &emit::Output)| {
        a.header != b.header || a.source != b.source || a.templates != b.templates
    };
    let changed = with.outputs.iter().zip(&alone.outputs).find(differs);
    let test = built.files.iter().position(|f| f.is_test && !f.is_helper);
    if let (Some(test), Some((output, _))) = (test, changed) {
        let message = format!(
            "these tests change the C++ of `{}.cute`, which all test files share",
            output.stem
        );
        let span = ast::Span {
            file: test,
            start: 0,
            end: 0,
        };
        built.errors.push(diag::Diagnostic::new(message, span));
    }
    with.outputs.drain(..alone.outputs.len().min(with.outputs.len()));
}

fn format_files(args: &[String]) -> Result<ExitCode, Failure> {
    let (flags, files): (Vec<&String>, Vec<&String>) = args.iter().partition(|a| a.starts_with('-'));
    if let Some(flag) = flags.iter().find(|f| **f != "--check") {
        return Err(format!("unknown option {flag}"));
    }
    if files.is_empty() {
        return Err("no input files".into());
    }
    let mut code = ExitCode::SUCCESS;
    for path in files {
        let text = std::fs::read_to_string(path).map_err(|e| format!("cannot read {path}: {e}"))?;
        match fmt::format(&text) {
            Err(d) => {
                eprint!("{}", SourceFile::new(path.clone(), text).render(&d));
                code = ExitCode::FAILURE;
            }
            Ok(new) if new == text => {}
            Ok(_) if !flags.is_empty() => {
                println!("{path}");
                code = ExitCode::FAILURE;
            }
            Ok(new) => std::fs::write(path, new).map_err(|e| format!("cannot write {path}: {e}"))?,
        }
    }
    Ok(code)
}

fn language_server(args: &[String]) -> Result<ExitCode, Failure> {
    let bindings = match args {
        [] => default_bindings(),
        [flag, dir] if flag == "--bindings" => dir.into(),
        _ => return Err("lsp takes only --bindings DIR".into()),
    };
    lsp::serve(bindings)?;
    Ok(ExitCode::SUCCESS)
}

/// Every pass walks the syntax tree recursively.
const STACK_BYTES: usize = 256 << 20;

fn main() -> ExitCode {
    let worker = std::thread::Builder::new().stack_size(STACK_BYTES).spawn(run);
    match worker.map(std::thread::JoinHandle::join) {
        Ok(Ok(code)) => code,
        // The panic has printed its message.
        Ok(Err(_)) => ExitCode::from(101),
        Err(e) => {
            eprintln!("cutec: cannot start a thread: {e}");
            ExitCode::from(2)
        }
    }
}

fn run() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("compile") => build(&args[1..], true),
        Some("check") => build(&args[1..], false),
        Some("fmt") => format_files(&args[1..]),
        Some("lsp") => language_server(&args[1..]),
        Some("--help" | "-h" | "help") => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    result.unwrap_or_else(|message| {
        eprintln!("cutec: {message}");
        ExitCode::from(2)
    })
}
