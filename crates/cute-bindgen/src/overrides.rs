//! Hand-written facts the headers do not contain: who owns an object, which
//! pointers are never null, which methods place a child in a tree.
//!
//! One rule per line: `Class.member @attr`, `Class.member.param @attr`,
//! `Class.member.return @nonnull`, `Class.member.param @nullable` (a text),
//! `Class.property @nonnull` or `Class @skip`. `Class.member.param @uses`
//! says that the object goes on using an argument that Qt does not watch: its
//! owner does not delete it while the object lives. A rule applies to every
//! overload it fits. A rule that fits nothing is an error, so the file cannot
//! drift away from the Qt version in use.

use crate::model::*;

pub fn apply(api: &mut Api, file: &str, text: &str) -> Result<(), String> {
    let mut unused = Vec::new();
    for (i, line) in text.lines().enumerate() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let (path, attrs) = line.split_once(" @").ok_or(format!("{file}:{}: no attribute", i + 1))?;
        let attrs: Vec<&str> = attrs.split(" @").map(str::trim).collect();
        if !rule(api, path.trim(), &attrs) {
            unused.push(format!("{file}:{}: `{path}` matches nothing", i + 1));
        }
    }
    // `@uses` records the object that keeps the argument, which `cutec` does
    // for a new object and for a method of one that takes nothing else.
    for class in api.classes.values() {
        let uses = |f: &&Func| f.params.iter().any(|p| p.attrs.iter().any(|a| a == "uses"));
        let value = class.kind != Kind::Object && class.inits.iter().chain(&class.methods).any(|f| uses(&f));
        let many = class.methods.iter().filter(uses).any(|f| f.params.len() != 1);
        if value || many {
            unused.push(format!(
                "{file}: `{}`: `@uses` needs an object, and a method with one argument",
                class.name
            ));
        }
    }
    if unused.is_empty() {
        Ok(())
    } else {
        Err(unused.join("\n"))
    }
}

fn add(attrs: &mut Vec<String>, new: &[&str]) {
    for a in new {
        if !attrs.iter().any(|old| old == a) {
            attrs.push(a.to_string());
        }
    }
}

fn rule(api: &mut Api, path: &str, attrs: &[&str]) -> bool {
    let mut parts = path.split('.');
    let class = parts.next().unwrap_or_default();
    let member = parts.next();
    let part = parts.next();
    // A nested class has a dot in its name.
    if attrs == ["skip"] && (member.is_none() || api.classes.contains_key(path)) {
        let class = if member.is_none() { class } else { path };
        let Some(removed) = api.classes.remove(class) else {
            return false;
        };
        api.skipped.insert(
            (removed.module, format!("class {}", removed.cpp)),
            "override rule @skip".into(),
        );
        return true;
    }
    let Some(class) = api.classes.get_mut(class) else {
        return false;
    };
    let Some(member) = member else {
        add(&mut class.attrs, attrs);
        return true;
    };
    let mut used = false;
    if attrs == ["skip"] && part.is_none() {
        let before = class.methods.len() + class.signals.len() + class.props.len();
        class.methods.retain(|m| m.name != member);
        class.signals.retain(|m| m.name != member);
        class.props.retain(|m| m.name != member);
        let removed = before != class.methods.len() + class.signals.len() + class.props.len();
        if removed {
            let signature = format!("{}::{member}", class.cpp);
            api.skipped
                .insert((class.module.clone(), signature), "override rule @skip".into());
        }
        return removed;
    }
    if attrs == ["nonnull"] && part.is_none() {
        for p in class
            .props
            .iter_mut()
            .filter(|p| p.name == member && p.ty.ends_with('?'))
        {
            p.ty.pop();
            used = true;
        }
        return used;
    }
    let all = class
        .methods
        .iter_mut()
        .chain(&mut class.signals)
        .chain(&mut class.inits);
    for f in all.filter(|f| f.name == member) {
        match part {
            None => {
                add(&mut f.attrs, attrs);
                used = true;
            }
            Some("return") => {
                if let Some(ret) = f.ret.as_mut().filter(|r| r.ends_with('?')) {
                    ret.pop();
                    used = true;
                }
            }
            // A text whose null Qt treats unlike an empty one, so that Cute,
            // where `""` is never null, has to pass `null` for it.
            Some(name) if attrs == ["nullable"] => {
                let text = |p: &&mut Param| p.ty == "String" || p.ty == "QByteArray";
                for p in f.params.iter_mut().filter(|p| p.name == name).filter(text) {
                    used = true;
                    p.ty.push('?');
                    add(&mut p.attrs, attrs);
                }
            }
            Some(name) => {
                // Pointers, or lists of them.
                let is_pointer = |p: &&mut Param| p.ty.ends_with('?') || p.ty.starts_with('[');
                for p in f.params.iter_mut().filter(|p| p.name == name).filter(is_pointer) {
                    used = true;
                    if attrs.contains(&"nonnull") && p.ty.ends_with('?') {
                        p.ty.pop();
                        if p.default.is_some() {
                            p.default = Some(None);
                        }
                    }
                    let rest: Vec<&str> = attrs.iter().copied().filter(|a| *a != "nonnull").collect();
                    add(&mut p.attrs, &rest);
                }
            }
        }
    }
    used
}
