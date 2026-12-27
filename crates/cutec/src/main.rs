mod ast;
mod borrow;
mod callbacks;
mod diag;
mod emit;
mod fmt;
mod generics;
#[cfg(test)]
mod golden;
mod lexer;
mod lower;
mod lsp;
mod parser;
mod qml;
mod symbols;
mod types;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use crate::diag::SourceFile;
use crate::emit::{emit_module, Checked};
use crate::symbols::Symbols;

const USAGE: &str = "\
usage: cutec compile <file.cute>... [--test FILE] --out-dir DIR [--bindings DIR] [--checked]
       cutec check <file.cute>... [--bindings DIR]
       cutec fmt [--check] <file.cute>...
       cutec lsp [--bindings DIR]

All files of one command form one module and see each other's declarations.
`--test FILE` adds a file of tests to it; `fn main` is then left out.
fmt rewrites files in place; with --check it only lists files that would change.
  --checked   guard borrowed objects and integer narrowing at run time";

/// A front-end failure that is not a problem in the source text.
type Failure = String;

struct Options {
    files: Vec<String>,
    tests: Vec<String>,
    out_dir: Option<PathBuf>,
    bindings: PathBuf,
    checked: bool,
}

fn parse_options(args: &[String]) -> Result<Options, Failure> {
    let mut opts = Options {
        files: Vec::new(),
        tests: Vec::new(),
        out_dir: None,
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
            "--test" => opts.tests.push(value()?.clone()),
            flag if flag.starts_with('-') => return Err(format!("unknown option {flag}")),
            file => opts.files.push(file.to_string()),
        }
    }
    if opts.files.is_empty() && opts.tests.is_empty() {
        return Err("no input files".into());
    }
    Ok(opts)
}

/// `$CUTE_BINDINGS_DIR`, or `bindings/qt6` next to the source tree or install.
fn default_bindings() -> PathBuf {
    if let Some(dir) = std::env::var_os("CUTE_BINDINGS_DIR") {
        return dir.into();
    }
    let exe = std::env::current_exe().unwrap_or_default();
    exe.ancestors()
        .map(|dir| dir.join("bindings/qt6"))
        .find(|dir| dir.is_dir())
        .unwrap_or_else(|| "bindings/qt6".into())
}

/// Parses and checks one module. Syntax errors are returned like others.
pub fn analyze(files: Vec<SourceFile>, bindings: &Path, checked: bool) -> Result<(Vec<SourceFile>, Checked), Failure> {
    let mut programs = Vec::new();
    let mut errors = Vec::new();
    // The app's files first: a `fn assert` of theirs decides how the test
    // files are read.
    let mut mode = parser::Mode::Test;
    let mut order: Vec<usize> = (0..files.len()).collect();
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
    let programs: Vec<ast::Program> = programs.into_iter().map(|(_, p)| p).collect();
    if !errors.is_empty() {
        let checked = Checked {
            outputs: Vec::new(),
            errors,
            refs: Vec::new(),
        };
        return Ok((files, checked));
    }
    let mut sym = Symbols::build(files, &programs, bindings)?;
    sym.find_qml(&programs);
    sym.mark_const_methods(&programs);
    sym.adapt_owned_returns();
    sym.adapt_owned_params();
    sym.adapt_raw_returns();
    sym.check_conforming_signatures();
    sym.check_constants(&programs);
    let checked = emit_module(&sym, &programs, checked);
    Ok((sym.files, checked))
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
    let mut files = Vec::new();
    let tests = opts.tests.iter().map(|p| (p, true));
    for (path, is_test) in opts.files.iter().map(|p| (p, false)).chain(tests) {
        let text = std::fs::read_to_string(path).map_err(|e| format!("cannot read {path}: {e}"))?;
        let mut file = SourceFile::new(path.clone(), text);
        file.is_test = is_test;
        files.push(file);
    }
    let (files, result) = analyze(files, &opts.bindings, opts.checked)?;
    if !result.errors.is_empty() {
        for d in &result.errors {
            eprint!("{}", files[d.span.file].render(d));
        }
        return Ok(ExitCode::FAILURE);
    }
    if let Some(dir) = out_dir {
        std::fs::create_dir_all(&dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
        for out in &result.outputs {
            write_if_changed(&dir.join(format!("{}.cute.h", out.stem)), &out.header)?;
            write_if_changed(&dir.join(format!("{}.cute.cpp", out.stem)), &out.source)?;
        }
    }
    Ok(ExitCode::SUCCESS)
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
