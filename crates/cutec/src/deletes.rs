//! Which methods have to check that `self` is still there.
//!
//! A method can delete the object it runs on: through an owner it can reach,
//! a signal, a stored closure or a list that owns it. Only what a body does
//! *can* do that if it, or something it calls, assigns or removes what may
//! run a `deinit`, or runs code that is not known here. A body that cannot is
//! left exactly as it would be without the check.
//!
//! In lowered C++, `SELF` stands for `self` between a `begin` and an `end`
//! line, and `resolve` puts in either `this` or the checked pointer.

use std::collections::{BTreeSet, HashSet};

/// `self`, until it is known whether the body around it has to check. No
/// string of the program holds this: control characters are escaped.
pub const SELF: &str = "\u{4}";
const FRAME: char = '\u{3}';
const CHECKED: &str = "cute_me.get()";

/// What one body does that can end in a deletion.
#[derive(Clone, Debug, Default)]
pub struct Acts {
    /// It deletes, or runs code that may: a signal, a function value, a
    /// non-`const` method of a Qt object, an assignment of anything but plain
    /// data.
    pub direct: bool,
    /// The functions and methods of the module that it calls, by name.
    pub calls: BTreeSet<String>,
}

/// A body that may have to check `self`.
#[derive(Clone, Debug)]
pub struct Framed {
    pub acts: Acts,
    /// `this`, or what stands for it in a default method.
    pub this: &'static str,
}

/// The names of the functions and methods that can delete something.
///
/// Reads the record of every body of the module, functions and methods of all
/// types alike: `(name, what it does)`. Bodies with one name count as one, so
/// an override or an implementation of an interface is covered by the call.
/// `foreign` are the names whose call may run code of another module.
pub fn can_delete(bodies: &[(String, Acts)], foreign: HashSet<String>) -> HashSet<String> {
    let known: HashSet<&str> = bodies.iter().map(|(name, _)| name.as_str()).collect();
    let mut out = foreign;
    loop {
        let before = out.len();
        for (name, acts) in bodies {
            if !out.contains(name) && may_delete(acts, &out, &known) {
                out.insert(name.clone());
            }
        }
        if out.len() == before {
            return out;
        }
    }
}

/// A call of a name without a body is taken to delete.
pub fn may_delete(acts: &Acts, deleting: &HashSet<String>, known: &HashSet<&str>) -> bool {
    acts.direct
        || acts
            .calls
            .iter()
            .any(|c| deleting.contains(c) || !known.contains(c.as_str()))
}

/// The lines around the body of `frames[id]`.
pub fn wrap(lines: &mut Vec<String>, id: usize) {
    lines.insert(0, format!("{FRAME}{id}"));
    lines.push(FRAME.to_string());
}

/// Replaces `SELF` in generated code. `checks[id]` says whether the body of
/// `frames[id]` has to check.
pub fn resolve(code: &mut Vec<String>, frames: &[Framed], checks: &[bool]) {
    let mut out: Vec<String> = Vec::new();
    // For each open body: its frame, and whether it has named `self` yet.
    let mut open: Vec<(usize, usize, bool)> = Vec::new();
    for line in code.iter().flat_map(|entry| entry.split('\n')) {
        if let Some(mark) = line.strip_prefix(FRAME) {
            if let Ok(id) = mark.parse::<usize>() {
                open.push((id, out.len(), false));
            } else if let Some((id, start, named)) = open.pop() {
                if checks[id] && named {
                    let this = frames[id].this;
                    out.insert(start, format!("const cute::Running cute_me({this});"));
                }
            }
            continue;
        }
        if !line.contains(SELF) {
            out.push(line.to_string());
            continue;
        }
        let with = match open.last_mut() {
            Some((id, _, named)) => {
                *named = true;
                if checks[*id] {
                    CHECKED
                } else {
                    frames[*id].this
                }
            }
            None => "this",
        };
        out.push(line.replace(SELF, with));
    }
    *code = out;
}
