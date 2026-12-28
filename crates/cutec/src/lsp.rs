//! `cutec lsp`: a language server on stdin and stdout. It reports
//! diagnostics, finds definitions and formats.

use std::collections::HashMap;
use std::io::{BufRead, Read, Write};
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use crate::ast::Span;
use crate::diag::SourceFile;
use crate::emit::Checked;
use crate::manifest;
use crate::modules;
use crate::{analyze, fmt};

struct Server {
    bindings: PathBuf,
    /// Text of open files, which may differ from the disk.
    open: HashMap<PathBuf, String>,
    /// Files that currently show diagnostics, to clear them when fixed.
    reported: HashMap<PathBuf, Vec<PathBuf>>,
}

pub fn serve(bindings: PathBuf) -> Result<(), String> {
    let mut server = Server {
        bindings,
        open: HashMap::new(),
        reported: HashMap::new(),
    };
    let stdin = std::io::stdin();
    let mut input = stdin.lock();
    let mut shutdown = false;
    while let Some(message) = read_message(&mut input)? {
        if let Some(reason) = message.get("invalid") {
            let error = json!({ "code": -32700, "message": format!("invalid JSON: {reason}") });
            send(&json!({ "jsonrpc": "2.0", "id": null, "error": error }))?;
            continue;
        }
        let id = message.get("id").cloned();
        let method = message["method"].as_str().unwrap_or_default();
        let params = &message["params"];
        let result = match method {
            "initialize" => json!({
                "capabilities": {
                    "textDocumentSync": { "openClose": true, "change": 1 },
                    "definitionProvider": true,
                    "documentFormattingProvider": true,
                },
                "serverInfo": { "name": "cutec" },
            }),
            "textDocument/didOpen" => {
                let doc = &params["textDocument"];
                server.update(&doc["uri"], &doc["text"])?;
                continue;
            }
            "textDocument/didChange" => {
                // Full sync: the last change holds the whole text.
                let last = params["contentChanges"].as_array().and_then(|c| c.last());
                if let Some(change) = last {
                    server.update(&params["textDocument"]["uri"], &change["text"])?;
                }
                continue;
            }
            "textDocument/didClose" => {
                if let Some(path) = to_path(&params["textDocument"]["uri"]) {
                    server.open.remove(&path);
                }
                continue;
            }
            "textDocument/definition" => server.definition(params),
            "textDocument/formatting" => server.formatting(params),
            "shutdown" => {
                shutdown = true;
                Value::Null
            }
            "exit" => {
                return if shutdown {
                    Ok(())
                } else {
                    Err("the client exited without `shutdown`".into())
                };
            }
            _ => {
                if let Some(id) = id {
                    let error = json!({ "code": -32601, "message": format!("unknown method {method}") });
                    send(&json!({ "jsonrpc": "2.0", "id": id, "error": error }))?;
                }
                continue;
            }
        };
        if let Some(id) = id {
            send(&json!({ "jsonrpc": "2.0", "id": id, "result": result }))?;
        }
    }
    Ok(())
}

fn read_message(input: &mut impl BufRead) -> Result<Option<Value>, String> {
    let mut length = None;
    loop {
        let mut line = String::new();
        let n = input
            .read_line(&mut line)
            .map_err(|e| format!("cannot read stdin: {e}"))?;
        if n == 0 {
            return Ok(None);
        }
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            if name.eq_ignore_ascii_case("content-length") {
                length = value.trim().parse::<u64>().ok();
            }
        }
    }
    let length = length.ok_or("message without Content-Length")?;
    let mut body = Vec::new();
    input
        .take(length)
        .read_to_end(&mut body)
        .map_err(|e| format!("cannot read stdin: {e}"))?;
    // The length was right, so the next message can still be read.
    Ok(Some(
        serde_json::from_slice(&body).unwrap_or_else(|e| json!({ "invalid": e.to_string() })),
    ))
}

fn send(message: &Value) -> Result<(), String> {
    let body = message.to_string();
    let mut out = std::io::stdout().lock();
    write!(out, "Content-Length: {}\r\n\r\n{body}", body.len())
        .and_then(|()| out.flush())
        .map_err(|e| format!("cannot write stdout: {e}"))
}

fn to_path(uri: &Value) -> Option<PathBuf> {
    let rest = uri.as_str()?.strip_prefix("file://")?;
    let mut bytes = Vec::new();
    let mut it = rest.bytes();
    while let Some(b) = it.next() {
        if b == b'%' {
            let hex = [it.next()?, it.next()?];
            bytes.push(u8::from_str_radix(std::str::from_utf8(&hex).ok()?, 16).ok()?);
        } else {
            bytes.push(b);
        }
    }
    String::from_utf8(bytes).ok().map(PathBuf::from)
}

fn to_uri(path: &Path) -> String {
    let path = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let mut out = String::from("file://");
    for b in path.to_string_lossy().bytes() {
        if b.is_ascii_alphanumeric() || b"/-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// The protocol counts UTF-16 units; the compiler counts bytes.
fn to_position(file: &SourceFile, offset: usize) -> Value {
    let line = file.line(offset);
    let start = file.line_start(line);
    let column = file.text[start..offset.max(start)].encode_utf16().count();
    json!({ "line": line - 1, "character": column })
}

fn to_offset(file: &SourceFile, position: &Value) -> Option<usize> {
    let line = position["line"].as_u64()? as usize + 1;
    let mut units = position["character"].as_u64()? as usize;
    if line > file.text.matches('\n').count() + 1 {
        return None;
    }
    let mut offset = file.line_start(line);
    for c in file.line_text(line).chars() {
        if units < c.len_utf16() {
            break;
        }
        units -= c.len_utf16();
        offset += c.len_utf8();
    }
    Some(offset)
}

fn to_range(file: &SourceFile, span: Span) -> Value {
    json!({ "start": to_position(file, span.start), "end": to_position(file, span.end) })
}

/// The arguments of every `name(...)` call in a CMakeLists.txt.
fn cmake_calls(cmake: &str, name: &str) -> Vec<Vec<String>> {
    let code: String = cmake
        .lines()
        .map(|l| l.split('#').next().unwrap_or_default())
        .collect::<Vec<_>>()
        .join("\n");
    let open = format!("{name}(");
    let calls = code.split(&open).skip(1);
    calls
        .map(|call| {
            let args = call.split(')').next().unwrap_or_default();
            let clean = |a: &str| {
                let a = a.trim_matches('"');
                a.strip_prefix("${CMAKE_CURRENT_SOURCE_DIR}/").unwrap_or(a).to_string()
            };
            args.split_whitespace().map(clean).collect()
        })
        .collect()
}

fn cmake_lists(dir: &Path) -> Option<String> {
    std::fs::read_to_string(dir.join("CMakeLists.txt")).ok()
}

/// The `.cute` files of the `cute_target_sources` calls for `target`, in the
/// CMakeLists.txt of `dir` or of a directory above it.
fn target_files(dir: &Path, target: &str) -> Vec<PathBuf> {
    for dir in dir.ancestors() {
        let Some(cmake) = cmake_lists(dir) else { continue };
        let files: Vec<PathBuf> = cmake_calls(&cmake, "cute_target_sources")
            .iter()
            .filter(|args| args.first().is_some_and(|t| t == target))
            .flat_map(|args| args[1..].iter().filter(|a| a.ends_with(".cute")))
            .map(|file| dir.join(file))
            .collect();
        if !files.is_empty() {
            return files;
        }
    }
    Vec::new()
}

/// What a file is compiled as, besides its text.
#[derive(Clone, Copy, PartialEq)]
enum Part {
    Program,
    /// Listed under `HELPERS`.
    Helper,
    /// Listed under `FILES`.
    Test,
}

/// For a file of a `cute_add_test`: the sources of the tested target and the
/// helper files of that call, then the file itself. The CMakeLists.txt may be in
/// the file's directory or in one above it.
fn tested_by(path: &Path) -> Option<Vec<(PathBuf, Part)>> {
    let same = |other: &PathBuf| {
        other == path || std::fs::canonicalize(other).is_ok_and(|o| std::fs::canonicalize(path).is_ok_and(|p| o == p))
    };
    for dir in path.ancestors().skip(1) {
        let Some(cmake) = cmake_lists(dir) else { continue };
        for args in cmake_calls(&cmake, "cute_add_test") {
            let target = args.iter().position(|a| a == "TARGET").and_then(|i| args.get(i + 1));
            let of = |keyword: &str| {
                let after = args.iter().skip_while(|a| *a != keyword).skip(1);
                let words = after.take_while(|a| !["TARGET", "FILES", "HELPERS"].contains(&a.as_str()));
                words.map(|f| dir.join(f)).collect::<Vec<_>>()
            };
            let (tests, helpers) = (of("FILES"), of("HELPERS"));
            let part = if tests.iter().any(&same) {
                Part::Test
            } else if helpers.iter().any(&same) {
                Part::Helper
            } else {
                continue;
            };
            let Some(target) = target else { continue };
            let program = target_files(dir, target).into_iter().map(|f| (f, Part::Program));
            let others = helpers.into_iter().filter(|f| !same(f)).map(|f| (f, Part::Helper));
            return Some(program.chain(others).chain([(path.to_path_buf(), part)]).collect());
        }
    }
    None
}

/// The files compiled together with `path`. For a test or helper file they are
/// the sources of the tested target, otherwise those of the same
/// `cute_target_sources` call of the CMakeLists.txt next to it.
fn module_of(path: &Path) -> Vec<(PathBuf, Part)> {
    if let Some(files) = tested_by(path) {
        return files;
    }
    let alone = vec![(path.to_path_buf(), Part::Program)];
    let (Some(dir), Some(name)) = (path.parent(), path.file_name().and_then(|n| n.to_str())) else {
        return alone;
    };
    let Some(cmake) = cmake_lists(dir) else {
        return alone;
    };
    for args in cmake_calls(&cmake, "cute_target_sources") {
        let files: Vec<&String> = args.iter().filter(|a| a.ends_with(".cute")).collect();
        if files.iter().any(|f| *f == name) {
            return files.into_iter().map(|f| (dir.join(f), Part::Program)).collect();
        }
    }
    alone
}

/// Whether two paths name the same file.
fn same_file(a: &Path, b: &Path) -> bool {
    a == b || std::fs::canonicalize(a).is_ok_and(|a| std::fs::canonicalize(b).is_ok_and(|b| a == b))
}

/// The manifest that lists `path`, from the `cute_modules.txt` that CMake
/// wrote into a build directory in or next to a directory above the file.
fn manifest_of(path: &Path) -> Option<PathBuf> {
    path.ancestors().skip(1).find_map(|dir| {
        let mut builds: Vec<PathBuf> = std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with("build"))
            .map(|e| e.path())
            .collect();
        builds.sort();
        builds.insert(0, dir.to_path_buf());
        builds.iter().find_map(|build| listed_in(build, path))
    })
}

fn listed_in(build: &Path, path: &Path) -> Option<PathBuf> {
    let list = std::fs::read_to_string(build.join("cute_modules.txt")).ok()?;
    list.lines().map(PathBuf::from).find(|manifest| {
        let text = std::fs::read_to_string(manifest).unwrap_or_default();
        let Ok(m) = manifest::parse(&text, manifest) else {
            return false;
        };
        // The manifest of a library's test lists the library too, which has
        // one of its own.
        let tests_library = m.module.is_some() && !m.tests.is_empty();
        let sources = m.sources.iter().filter(|_| !tests_library);
        sources.chain(&m.tests).any(|f| same_file(Path::new(f), path))
    })
}

impl Server {
    /// The open text of a file, or what is on disk.
    fn read(&self, file: &Path) -> Result<String, String> {
        let open = self.open.iter().find(|(p, _)| same_file(p, file));
        match open {
            Some((_, text)) => Ok(text.clone()),
            None => std::fs::read_to_string(file).map_err(|e| e.to_string()),
        }
    }

    /// Checks a file of a module build, and every module that it uses.
    fn analyze_modules(&self, manifest: &Path) -> Result<(Vec<SourceFile>, Checked), String> {
        let read = |p: &Path| std::fs::read_to_string(p).map_err(|e| e.to_string());
        let units = manifest::units(manifest, &read)?;
        // A file that is listed but not written yet is an empty one.
        let text = |p: &str| Ok(self.read(Path::new(p)).unwrap_or_default());
        let (files, ranges) = modules::load(&units, &text)?;
        let count = files.len();
        let built = modules::build(&units, files, &ranges, &self.bindings, false, false, &[])?;
        let failed = !built.errors.is_empty();
        let mut result = Checked {
            errors: built.errors,
            ..Checked::default()
        };
        let last = built.checked.len().saturating_sub(1);
        for (i, checked) in built.checked.into_iter().enumerate() {
            // Each check loads the bindings for itself, so only those of the
            // last one are numbered as `built.files` is.
            let known = |def: &Span| def.file < count || i == last && !failed;
            result
                .refs
                .extend(checked.refs.into_iter().filter(|(_, def)| known(def)));
        }
        Ok((built.files, result))
    }

    fn analyze(&self, path: &Path) -> Result<(Vec<SourceFile>, Checked), String> {
        if let Some(manifest) = manifest_of(path) {
            return self.analyze_modules(&manifest);
        }
        let mut files = Vec::new();
        for (file, part) in module_of(path) {
            let text = match self.open.get(&file) {
                Some(text) => text.clone(),
                None => match std::fs::read_to_string(&file) {
                    Ok(text) => text,
                    // Listed in CMakeLists.txt but not written yet.
                    Err(_) => continue,
                },
            };
            let mut source = SourceFile::new(file.display().to_string(), text);
            source.is_test = part != Part::Program;
            source.is_helper = part == Part::Helper;
            files.push(source);
        }
        analyze(files, &self.bindings, false)
    }

    fn update(&mut self, uri: &Value, text: &Value) -> Result<(), String> {
        let (Some(path), Some(text)) = (to_path(uri), text.as_str()) else {
            return Ok(());
        };
        self.open.insert(path.clone(), text.to_string());
        let (files, checked) = self.analyze(&path)?;
        let mut by_file: HashMap<PathBuf, Vec<Value>> = HashMap::new();
        for old in self.reported.remove(&path).unwrap_or_default() {
            by_file.insert(old, Vec::new());
        }
        by_file.entry(path.clone()).or_default();
        for d in &checked.errors {
            let file = &files[d.span.file];
            by_file.entry(PathBuf::from(&file.path)).or_default().push(json!({
                "range": to_range(file, d.span),
                "severity": 1,
                "source": "cutec",
                "message": d.message,
            }));
        }
        let with_errors = by_file.iter().filter(|(_, list)| !list.is_empty());
        self.reported
            .insert(path, with_errors.map(|(p, _)| p.clone()).collect());
        for (file, diagnostics) in by_file {
            let params = json!({ "uri": to_uri(&file), "diagnostics": diagnostics });
            send(&json!({
                "jsonrpc": "2.0",
                "method": "textDocument/publishDiagnostics",
                "params": params,
            }))?;
        }
        Ok(())
    }

    fn definition(&self, params: &Value) -> Value {
        let Some(path) = to_path(&params["textDocument"]["uri"]) else {
            return Value::Null;
        };
        let Ok((files, checked)) = self.analyze(&path) else {
            return Value::Null;
        };
        let Some(index) = files.iter().position(|f| Path::new(&f.path) == path) else {
            return Value::Null;
        };
        let Some(offset) = to_offset(&files[index], &params["position"]) else {
            return Value::Null;
        };
        // The innermost use under the cursor.
        let hit = checked
            .refs
            .iter()
            .filter(|(at, _)| at.file == index && at.start <= offset && offset <= at.end)
            .min_by_key(|(at, _)| at.end - at.start);
        match hit {
            Some((_, def)) if def.file < files.len() => {
                let file = &files[def.file];
                json!({ "uri": to_uri(Path::new(&file.path)), "range": to_range(file, *def) })
            }
            _ => Value::Null,
        }
    }

    fn formatting(&self, params: &Value) -> Value {
        let text = to_path(&params["textDocument"]["uri"]).and_then(|p| self.open.get(&p));
        let Some(text) = text else { return Value::Null };
        match fmt::format(text) {
            Ok(new) if new != *text => {
                let file = SourceFile::new("", text.clone());
                let whole = Span {
                    file: 0,
                    start: 0,
                    end: text.len(),
                };
                json!([{ "range": to_range(&file, whole), "newText": new }])
            }
            // Nothing to change, or a syntax error that is already reported.
            _ => json!([]),
        }
    }
}
