mod ast;
mod bindings;
mod checker;
mod diag;
mod emitter;
mod lexer;
mod parser;
mod types;

use std::env;
use std::fs;
use std::path::PathBuf;

use crate::bindings::Bindings;
use crate::checker::check_program;
use crate::diag::{render, Diagnostic};
use crate::parser::Parser;

fn usage() -> ! {
    eprintln!("usage: cutec compile <input.cute> --out-dir DIR [--bindings DIR]");
    std::process::exit(2);
}

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.is_empty() {
        usage();
    }
    let mut out_dir: Option<PathBuf> = None;
    let mut bindings_dir: Option<PathBuf> = None;
    let mut input: Option<PathBuf> = None;
    let mut i = 0;
    let cmd = args[0].clone();
    if cmd != "compile" {
        usage();
    }
    i += 1;
    while i < args.len() {
        match args[i].as_str() {
            "--out-dir" => {
                i += 1;
                if i >= args.len() {
                    usage();
                }
                out_dir = Some(PathBuf::from(&args[i]));
            }
            "--bindings" => {
                i += 1;
                if i >= args.len() {
                    usage();
                }
                bindings_dir = Some(PathBuf::from(&args[i]));
            }
            other => {
                if other.starts_with("--") {
                    usage();
                }
                input = Some(PathBuf::from(other));
            }
        }
        i += 1;
    }
    let input = match input {
        Some(p) => p,
        None => usage(),
    };
    let out_dir = match out_dir {
        Some(d) => d,
        None => usage(),
    };
    let bindings_dir = bindings_dir
        .or_else(|| env::var("CUTE_BINDINGS_DIR").ok().map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from("bindings/qt6"));

    let src = match fs::read_to_string(&input) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("cutec: cannot read {}: {}", input.display(), e);
            std::process::exit(1);
        }
    };
    let display_name = input.display().to_string();
    let mut parser = match Parser::new(&src) {
        Ok(p) => p,
        Err((msg, span)) => {
            let d = Diagnostic::new(msg, span);
            eprint!("{}", render(&display_name, &src, &d));
            std::process::exit(1);
        }
    };
    let mut program = match parser.parse_program() {
        Ok(p) => p,
        Err((msg, span)) => {
            let d = Diagnostic::new(msg, span);
            eprint!("{}", render(&display_name, &src, &d));
            std::process::exit(1);
        }
    };
    let bindings = match Bindings::load(&bindings_dir, &program.imports) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("cutec: binding error: {}", e);
            std::process::exit(1);
        }
    };
    let (sym, mut diags) = check_program(&mut program, bindings);
    if !diags.is_empty() {
        diags.sort_by_key(|d| (d.span.line, d.span.col));
        for d in &diags {
            eprint!("{}", render(&display_name, &src, d));
        }
        std::process::exit(1);
    }
    let stem = input.file_stem().and_then(|s| s.to_str()).unwrap_or("main").to_string();
    let (header, cpp) = emitter::emit_program(&program, &sym, &stem);
    if let Err(e) = fs::create_dir_all(&out_dir) {
        eprintln!("cutec: cannot create {}: {}", out_dir.display(), e);
        std::process::exit(1);
    }
    let hpath = out_dir.join(format!("{}.h", stem));
    let cpath = out_dir.join(format!("{}.cpp", stem));
    if let Err(e) = fs::write(&hpath, header) {
        eprintln!("cutec: cannot write {}: {}", hpath.display(), e);
        std::process::exit(1);
    }
    if let Err(e) = fs::write(&cpath, cpp) {
        eprintln!("cutec: cannot write {}: {}", cpath.display(), e);
        std::process::exit(1);
    }
}
