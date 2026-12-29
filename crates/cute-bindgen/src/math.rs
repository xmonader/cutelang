//! Qt's math functions are templates, which have no signature to translate.
//! This is the list of those Cute binds, each with the types it takes.

use std::collections::BTreeSet;

use crate::model::{Func, Param};

/// Name, header, parameter names, and `(parameter type, result type)` for each
/// version. All parameters of one version have the same type.
type Template = (
    &'static str,
    &'static str,
    &'static [&'static str],
    &'static [(&'static str, &'static str)],
);

const NUMBERS: &[(&str, &str)] = &[("Int", "Int"), ("Float", "Float")];
const REAL: &[(&str, &str)] = &[("Float", "Float")];
const ROUNDED: &[(&str, &str)] = &[("Float", "Int32")];
const ANGLES: &[(&str, &str)] = &[("Float32", "Float32"), ("Float", "Float")];

const MATH: &str = "QtCore/qmath.h";
const GLOBAL: &str = "QtCore/qglobal.h";

const TEMPLATES: &[Template] = &[
    ("qAbs", GLOBAL, &["v"], NUMBERS),
    ("qMin", GLOBAL, &["a", "b"], NUMBERS),
    ("qMax", GLOBAL, &["a", "b"], NUMBERS),
    ("qBound", GLOBAL, &["min", "val", "max"], NUMBERS),
    ("qSqrt", MATH, &["v"], REAL),
    ("qPow", MATH, &["x", "y"], REAL),
    ("qExp", MATH, &["v"], REAL),
    ("qLn", MATH, &["v"], REAL),
    ("qSin", MATH, &["v"], REAL),
    ("qCos", MATH, &["v"], REAL),
    ("qTan", MATH, &["v"], REAL),
    ("qAsin", MATH, &["v"], REAL),
    ("qAcos", MATH, &["v"], REAL),
    ("qAtan", MATH, &["v"], REAL),
    ("qAtan2", MATH, &["y", "x"], REAL),
    ("qHypot", MATH, &["x", "y"], REAL),
    ("qFabs", MATH, &["v"], REAL),
    ("qFloor", MATH, &["v"], ROUNDED),
    ("qCeil", MATH, &["v"], ROUNDED),
    ("qDegreesToRadians", MATH, &["degrees"], ANGLES),
    ("qRadiansToDegrees", MATH, &["radians"], ANGLES),
];

/// The functions of the list, as `(header, function)`. A name that Qt no longer
/// declares is an error, so the list cannot drift away from the Qt in use.
pub fn functions(declared: &BTreeSet<String>) -> Result<Vec<(String, Func)>, String> {
    let mut out = Vec::new();
    for &(name, header, params, versions) in TEMPLATES {
        if !declared.contains(name) {
            return Err(format!("Qt does not declare `{name}`, which is on the math list"));
        }
        for &(ty, ret) in versions {
            let params = params.iter().map(|p| Param {
                name: (*p).into(),
                ty: ty.into(),
                by_ref: false,
                default: None,
                attrs: Vec::new(),
            });
            let f = Func {
                name: name.into(),
                params: params.collect(),
                ret: Some(ret.into()),
                // Arithmetic on its arguments alone.
                attrs: vec!["background".into()],
            };
            out.push((header.to_string(), f));
        }
    }
    Ok(out)
}
