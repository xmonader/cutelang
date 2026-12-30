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
    /// It changes something that is not a local value of its own: a field
    /// reached through a reference, or a list in such a field.
    pub writes: bool,
    /// The functions and methods of the module that it calls, by name, a method
    /// of a struct as `Struct.method`.
    pub calls: BTreeSet<String>,
}

/// A body that may have to check `self`.
#[derive(Clone, Debug)]
pub struct Framed {
    pub acts: Acts,
    /// `this`, or what stands for it in a default method.
    pub this: &'static str,
    /// The body of an `init`, which also checks as it ends: the caller is
    /// given the object.
    pub building: bool,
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

/// A `Struct.method` without a body here is looked up by the method alone.
fn resolved<'a>(name: &'a str, known: &HashSet<&str>) -> &'a str {
    match known.contains(name) {
        true => name,
        false => name.rsplit('.').next().unwrap_or(name),
    }
}

/// A call of a name without a body is taken to delete.
pub fn may_delete(acts: &Acts, deleting: &HashSet<String>, known: &HashSet<&str>) -> bool {
    acts.direct
        || acts
            .calls
            .iter()
            .map(|c| resolved(c, known))
            .any(|c| deleting.contains(c) || !known.contains(c))
}

/// The names of the functions and methods that can change something outside
/// the value they are called on: anything that deletes, and writes elsewhere.
pub fn can_touch(bodies: &[(String, Acts)], foreign: HashSet<String>) -> HashSet<String> {
    let widened: Vec<(String, Acts)> = bodies
        .iter()
        .map(|(name, acts)| {
            let mut acts = acts.clone();
            acts.direct |= acts.writes;
            (name.clone(), acts)
        })
        .collect();
    can_delete(&widened, foreign)
}

// A choice between two pieces of code, decided when every body of the module
// is known: `CHOOSE name THEN a OTHERWISE b END`. Only control characters
// that no string of the program can hold.
const CHOOSE: char = '\u{10}';
const THEN: char = '\u{11}';
const OTHERWISE: char = '\u{12}';
const END: char = '\u{13}';

/// `touching` if the method called `name` can change something outside the
/// value it is called on, else `in_place`.
pub fn choice(name: &str, touching: &str, in_place: &str) -> String {
    format!("{CHOOSE}{name}{THEN}{touching}{OTHERWISE}{in_place}{END}")
}

/// Puts one side of every `choice` into `code`.
pub fn choose(code: &mut [String], touching: &HashSet<String>, known: &HashSet<&str>) {
    for entry in code.iter_mut().filter(|e| e.contains(CHOOSE)) {
        let mut rest = entry.as_str();
        let chosen = chosen(&mut rest, touching, known);
        *entry = chosen;
    }
}

/// Reads up to an `OTHERWISE` or `END` that closes the choice around it.
fn chosen(rest: &mut &str, touching: &HashSet<String>, known: &HashSet<&str>) -> String {
    let mut out = String::new();
    loop {
        let Some(at) = rest.find([CHOOSE, OTHERWISE, END]) else {
            out.push_str(rest);
            *rest = "";
            return out;
        };
        out.push_str(&rest[..at]);
        let mark = rest[at..].chars().next();
        *rest = &rest[at + 1..];
        if mark != Some(CHOOSE) {
            return out;
        }
        let (name, after) = rest.split_once(THEN).unwrap_or((rest, ""));
        *rest = after;
        let first = chosen(rest, touching, known);
        let second = chosen(rest, touching, known);
        let name = resolved(name, known);
        let takes = touching.contains(name) || !known.contains(name);
        out.push_str(if takes { &first } else { &second });
    }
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
                let Framed { this, building, .. } = frames[id];
                if checks[id] && (named || building) {
                    let guard = if building { "Building" } else { "Running" };
                    out.insert(start, format!("const cute::{guard} cute_me({this});"));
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
