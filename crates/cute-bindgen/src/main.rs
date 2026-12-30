//! Generates Cute's Qt bindings from the installed Qt 6 headers and moc's
//! metatypes JSON. The output is committed, so only people who update the
//! bindings need libclang and this tool.

// libclang's constants keep their C names.
#![allow(non_upper_case_globals)]

mod clang;
mod extract;
mod math;
mod model;
mod overrides;
mod render;

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use crate::extract::{Config, Properties};

const USAGE: &str = "\
usage: cute-bindgen --out-dir DIR [--overrides DIR] [--qt-headers DIR] [--metatypes DIR] [--report FILE]

`--report` writes each public function, class and enum left without a binding,
one per line: module, reason and signature (or `class X`, `enum Y`), separated
by tabs. Private and deprecated functions are not listed.

Paths default to what `qmake6` reports.";

/// Every module with bindings. All but Qt Core may be missing on a machine;
/// their committed bindings are then left as they are.
const MODULES: &[&str] = &[
    "QtCore",
    "QtGui",
    "QtWidgets",
    "QtNetwork",
    "QtQml",
    "QtQuick",
    "QtSql",
    "QtSvg",
    "QtSvgWidgets",
    "QtPrintSupport",
    "QtXml",
    "QtQuickControls2",
    "QtQuickWidgets",
    "QtUiTools",
    "QtDBus",
    "QtOpenGL",
    "QtOpenGLWidgets",
    "QtHelp",
];

/// The modules whose headers and metatypes are installed.
fn installed(headers: &str, metatypes: &Path) -> Result<Vec<&'static str>, String> {
    let mut out = Vec::new();
    for &module in MODULES {
        let header = Path::new(headers).join(module).join(module);
        if header.is_file() && metatypes_file(metatypes, module)?.is_some() {
            out.push(module);
        } else if module == "QtCore" {
            return Err(format!("Qt Core is not installed under {headers}"));
        } else {
            eprintln!("cute-bindgen: {module} is not installed, its bindings stay as they are");
        }
    }
    Ok(out)
}

fn qmake(property: &str) -> Result<String, String> {
    let out = Command::new("qmake6")
        .args(["-query", property])
        .output()
        .map_err(|e| format!("cannot run qmake6: {e}"))?;
    let value = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if value.is_empty() || !out.status.success() {
        return Err(format!("qmake6 does not know {property}"));
    }
    Ok(value)
}

fn metatypes_file(dir: &Path, module: &str) -> Result<Option<PathBuf>, String> {
    let name = format!("qt6{}_metatypes.json", module[2..].to_lowercase());
    // Some packages add a build type: qt6core_relwithdebinfo_metatypes.json.
    let prefix = format!("qt6{}_", module[2..].to_lowercase());
    let entries = std::fs::read_dir(dir).map_err(|e| format!("cannot read {}: {e}", dir.display()))?;
    let mut found: Vec<PathBuf> = entries
        .filter_map(|e| Some(e.ok()?.path()))
        .filter(|p| {
            let file = p.file_name().unwrap_or_default().to_string_lossy();
            file == name || file.starts_with(&prefix) && file.ends_with("_metatypes.json")
        })
        .collect();
    found.sort();
    Ok(found.into_iter().next())
}

fn read_properties(dir: &Path, modules: &[&str]) -> Result<Properties, String> {
    let mut out = Properties::new();
    for module in modules {
        let path = metatypes_file(dir, module)?.ok_or(format!("no metatypes of {module} in {}", dir.display()))?;
        let text = std::fs::read_to_string(&path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        let json: serde_json::Value = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        for class in json
            .as_array()
            .into_iter()
            .flatten()
            .flat_map(|f| f["classes"].as_array())
            .flatten()
        {
            if let (Some(name), Some(props)) = (class["qualifiedClassName"].as_str(), class["properties"].as_array()) {
                out.insert(name.to_string(), props.clone());
            }
        }
    }
    Ok(out)
}

fn run(args: &[String]) -> Result<(), String> {
    let mut out_dir = None;
    let mut overrides_dir = None;
    let mut headers = None;
    let mut metatypes = None;
    let mut report = None;
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        let slot = match arg.as_str() {
            "--out-dir" => &mut out_dir,
            "--overrides" => &mut overrides_dir,
            "--qt-headers" => &mut headers,
            "--metatypes" => &mut metatypes,
            "--report" => &mut report,
            _ => return Err(format!("unknown option {arg}\n{USAGE}")),
        };
        *slot = Some(it.next().ok_or(format!("{arg} needs a value"))?.clone());
    }
    let out_dir = PathBuf::from(out_dir.ok_or(USAGE)?);
    let headers = headers.map_or_else(|| qmake("QT_INSTALL_HEADERS"), Ok)?;
    let metatypes = metatypes.map_or_else(
        || Ok::<_, String>(format!("{}/metatypes", qmake("QT_INSTALL_ARCHDATA")?)),
        Ok,
    )?;
    let version = qmake("QT_VERSION")?;
    let modules = installed(&headers, Path::new(&metatypes))?;

    clang_sys::load().map_err(|e| format!("cannot load libclang: {e}"))?;
    let mut flags: Vec<String> = ["-x", "c++", "-std=c++20", "-fPIC", "-DQT_NO_KEYWORDS"]
        .map(String::from)
        .to_vec();
    // Qt offers this hook so that tools can tell signals from methods.
    flags.push("-DQT_ANNOTATE_ACCESS_SPECIFIER(x)=__attribute__((annotate(#x)))".into());
    flags.push(format!("-isystem{headers}"));
    flags.extend(modules.iter().map(|m| format!("-isystem{headers}/{m}")));
    let cfg = Config {
        include_root: headers,
        modules: modules.iter().map(|m| m.to_string()).collect(),
        args: flags,
    };
    let mut api = extract::extract(&cfg, &read_properties(Path::new(&metatypes), &modules)?)?;
    // Reported after writing, so the new API can be read while fixing them.
    let mut stale = Vec::new();
    if let Some(dir) = overrides_dir {
        for module in &modules {
            let path = Path::new(&dir).join(format!("{module}.txt"));
            if !path.exists() {
                continue;
            }
            let text = std::fs::read_to_string(&path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
            if let Err(e) = overrides::apply(&mut api, &path.display().to_string(), &text) {
                stale.push(e);
            }
        }
    }
    std::fs::create_dir_all(&out_dir).map_err(|e| format!("cannot create {}: {e}", out_dir.display()))?;
    for module in &modules {
        let path = out_dir.join(format!("{module}.qapi"));
        std::fs::write(&path, render::render(&api, module, &version))
            .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    }
    if let Some(path) = report {
        let lines: String = api
            .skipped
            .iter()
            .map(|((module, signature), why)| format!("{module}\t{why}\t{signature}\n"))
            .collect();
        std::fs::write(&path, lines).map_err(|e| format!("cannot write {path}: {e}"))?;
    }
    if stale.is_empty() {
        Ok(())
    } else {
        Err(stale.join("\n"))
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("cute-bindgen: {message}");
            ExitCode::FAILURE
        }
    }
}
