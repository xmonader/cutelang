//! Walks the Qt headers and translates every public class and enum.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};

use clang_sys::*;

use crate::clang::{Cursor, Type, Unit};
use crate::model::*;

/// Words the Cute lexer reserves; names in the API must avoid them.
pub const KEYWORDS: &[&str] = &[
    "fn", "let", "var", "if", "else", "match", "for", "in", "while", "return", "break", "continue", "struct", "enum",
    "class", "object", "import", "extern", "async", "await", "true", "false", "null", "self", "super",
];

/// Facts only the C++ compiler can answer, one bit each.
const TRAITS: &str = r#"
#include <type_traits>
#include <concepts>
template <class T> constexpr bool cute_eq = requires(const T &a) { { a == a } -> std::convertible_to<bool>; };
template <class T> constexpr bool cute_lt = requires(const T &a) { { a < a } -> std::convertible_to<bool>; };
template <class T> constexpr bool cute_add = requires(const T &a) { { a + a } -> std::convertible_to<T>; };
template <class T> constexpr bool cute_sub = requires(const T &a) { { a - a } -> std::convertible_to<T>; };
// Objects are never compared or copied; asking would only cost time.
template <class T> constexpr long cute_object_traits =
    (std::is_polymorphic_v<T> ? 2 : 0) | (std::is_default_constructible_v<T> ? 4 : 0) |
    (std::is_destructible_v<T> ? 8 : 0) | (std::is_abstract_v<T> ? 16 : 0);
template <class T> constexpr long cute_traits =
    (std::is_copy_constructible_v<T> ? 1 : 0) | (std::is_polymorphic_v<T> ? 2 : 0) |
    (std::is_default_constructible_v<T> ? 4 : 0) | (std::is_destructible_v<T> ? 8 : 0) |
    (std::is_abstract_v<T> ? 16 : 0) | (cute_eq<T> ? 32 : 0) |
    (cute_lt<T> ? 128 : 0) | (cute_add<T> ? 256 : 0) | (cute_sub<T> ? 512 : 0) |
    (std::is_base_of_v<QPaintDevice, T> ? 1024 : 0) | (std::is_copy_assignable_v<T> ? 2048 : 0);
"#;

/// `const char *` ends at the first zero byte. Where the method also takes a
/// `QByteArray` in that place, Cute passes the whole text as one.
fn pass_text_whole(methods: &mut [Func]) {
    let takes_bytes = |m: &Func, other: &Func, at: usize| {
        m.name == other.name
            && m.params.len() == other.params.len()
            && other.params[at].ty == "QByteArray"
            && !other.params[at].attrs.iter().any(|a| a == "cstr")
    };
    for i in 0..methods.len() {
        for at in 0..methods[i].params.len() {
            let cstr = methods[i].params[at].attrs.iter().position(|a| a == "cstr");
            let Some(attr) = cstr else { continue };
            if methods.iter().any(|other| takes_bytes(&methods[i], other, at)) {
                methods[i].params[at].attrs[attr] = "utf8".into();
            }
        }
    }
}

/// A value type that Qt deprecated copying, or forbids it: Cute only moves it.
fn copy_is_refused(class: Cursor) -> bool {
    let copies = |m: &Cursor| m.kind() == CXCursor_Constructor && m.is_copy_constructor();
    class
        .children()
        .iter()
        .filter(|m| copies(m))
        .any(|m| m.is_deprecated() || m.is_deleted())
}

struct Bits(i64);

impl Bits {
    fn has(&self, bit: i64) -> bool {
        self.0 & bit != 0
    }
}

/// What a function is, for the parameters it may take.
#[derive(Clone, Copy)]
enum Use<'a> {
    /// A method and its class.
    Method(&'a str, &'a str),
    Function(&'a str),
    Constructor,
    Signal,
}

fn is_const_char(t: Type) -> bool {
    t.is_const() && t.canonical().kind() == CXType_Char_S
}

/// C++ types that Cute names by another type of the same or a larger size.
fn converted(t: Type) -> bool {
    let t = t.canonical();
    let t = if t.kind() == CXType_LValueReference {
        t.pointee().canonical()
    } else {
        t
    };
    matches!(t.kind(), CXType_Char16 | CXType_Char32 | CXType_Long | CXType_ULong)
}

pub struct Config {
    pub include_root: String,
    pub modules: Vec<String>,
    pub args: Vec<String>,
}

struct Extractor<'a> {
    unit: &'a Unit,
    cfg: &'a Config,
    /// C++ name to definition.
    classes: BTreeMap<String, Cursor>,
    enums: BTreeMap<String, Cursor>,
    /// Functions of the global namespace, overloads in header order.
    functions: Vec<Cursor>,
    /// Names of Qt's public function templates.
    templates: BTreeSet<String>,
    /// C++ enum name to its `QFlags` typedef.
    flags: HashMap<String, String>,
    kinds: HashMap<String, Kind>,
    /// C++ types that have a `qHash` overload. The type probe cannot ask for
    /// this: Qt's templates fail outside of what `requires` checks.
    hashable: BTreeSet<String>,
    api: Api,
    /// See `Api::skipped`.
    skipped: RefCell<BTreeMap<(String, String), String>>,
}

pub fn dotted(cpp: &str) -> String {
    if cpp == "QString" {
        "String".into()
    } else {
        cpp.replace("::", ".")
    }
}

/// Q_PROPERTY lines from moc's JSON files: C++ class name to properties.
pub type Properties = HashMap<String, Vec<serde_json::Value>>;

pub fn extract(cfg: &Config, properties: &Properties) -> Result<Api, String> {
    let includes: String = cfg.modules.iter().map(|m| format!("#include <{m}/{m}>\n")).collect();
    let unit = Unit::parse(&includes, &cfg.args)?;
    let mut ex = Extractor {
        unit: &unit,
        cfg,
        classes: BTreeMap::new(),
        enums: BTreeMap::new(),
        functions: Vec::new(),
        templates: BTreeSet::new(),
        flags: HashMap::new(),
        kinds: HashMap::new(),
        hashable: BTreeSet::new(),
        api: Api::default(),
        skipped: RefCell::default(),
    };
    ex.collect(unit.root());
    let traits = ex.probe()?;
    for (cpp, _) in ex.classes.clone() {
        let bits = &traits[&cpp];
        // Pictures are copied like values even though they have virtuals.
        let value = bits.has(1) && bits.has(2048) && bits.has(8) && (!bits.has(2) || bits.has(1024));
        ex.kinds.insert(cpp, if value { Kind::Struct } else { Kind::Object });
    }
    for (cpp, cursor) in ex.enums.clone() {
        ex.enumeration(&cpp, cursor);
    }
    for (cpp, cursor) in ex.classes.clone() {
        ex.class(&cpp, cursor, &traits[&cpp]);
    }
    ex.free_functions();
    let mut declared = std::mem::take(&mut ex.templates);
    declared.extend(ex.functions.iter().map(|f| f.name()));
    ex.api.math = crate::math::functions(&declared)?;
    for (_, f) in &ex.api.math {
        // The list takes the place of the one overload that is not a template.
        ex.api.functions.remove(&f.name);
    }
    ex.properties(properties);
    ex.unmapped_pure_methods();
    ex.api.skipped = ex.skipped.take();
    Ok(ex.api)
}

impl Extractor<'_> {
    fn probe(&self) -> Result<HashMap<String, Bits>, String> {
        let classes = &self.classes;
        let mut source = format!("{TRAITS}enum CuteTraits : long {{\n");
        for (i, (cpp, cursor)) in classes.iter().enumerate() {
            let traits = if self.derives_from(*cursor, "QObject") {
                "cute_object_traits"
            } else {
                "cute_traits"
            };
            source.push_str(&format!("cute_{i} = {traits}<{cpp}>,\n"));
        }
        source.push_str("};\n");
        // Reuse the headers that are already parsed.
        let pch = std::env::temp_dir().join(format!("cute-bindgen-{}.pch", std::process::id()));
        let path = pch.display().to_string();
        self.unit.save(&path)?;
        let mut args = self.cfg.args.clone();
        args.extend(["-include-pch".to_string(), path]);
        let unit = Unit::parse(&source, &args);
        let _ = std::fs::remove_file(&pch);
        let unit = unit?;
        let values: Vec<i64> = unit
            .root()
            .children()
            .into_iter()
            .filter(|c| c.kind() == CXCursor_EnumDecl && c.name() == "CuteTraits")
            .flat_map(Cursor::children)
            .map(Cursor::enum_value)
            .collect();
        if values.len() != classes.len() {
            return Err("the type probe returned an unexpected number of answers".into());
        }
        Ok(classes.keys().cloned().zip(values.into_iter().map(Bits)).collect())
    }

    /// Module and header of a declaration, when it is in a wanted module.
    fn location(&self, c: Cursor) -> Option<(String, String)> {
        let file = c.file();
        let rest = file.strip_prefix(&self.cfg.include_root)?.trim_start_matches('/');
        let (module, header) = rest.split_once('/')?;
        if header.contains('/') || header.ends_with("_p.h") || !self.cfg.modules.iter().any(|m| m == module) {
            return None;
        }
        Some((module.to_string(), format!("{module}/{header}")))
    }

    fn collect(&mut self, scope: Cursor) {
        for c in scope.children() {
            let kind = c.kind();
            if kind == CXCursor_LinkageSpec || kind == CXCursor_UnexposedDecl {
                self.collect(c);
                continue;
            }
            if kind == CXCursor_FriendDecl {
                self.collect_hash(c.children());
                continue;
            }
            if kind == CXCursor_FunctionDecl {
                self.collect_hash(vec![c]);
                if scope.kind() != CXCursor_ClassDecl && scope.kind() != CXCursor_StructDecl {
                    self.functions.push(c);
                }
                continue;
            }
            if !c.is_public() {
                if kind == CXCursor_EnumDecl {
                    self.skip_type(c, "enum", "not public: only a subclass may name it");
                }
                continue;
            }
            if self.location(c).is_none() {
                continue;
            }
            let name = c.name();
            if kind == CXCursor_FunctionTemplate {
                self.templates.insert(name);
                continue;
            }
            if kind == CXCursor_ClassTemplate {
                self.skip_type(c, "class", "class template");
                continue;
            }
            // Unnamed declarations are spelled like "(unnamed enum at ...)".
            let named = name.starts_with(|c: char| c.is_ascii_alphabetic()) && !name.contains(' ');
            let at_top = scope.kind() == CXCursor_TranslationUnit || scope.kind() == CXCursor_LinkageSpec;
            match kind {
                CXCursor_Namespace if at_top && !name.contains("Private") && name.starts_with('Q') => self.collect(c),
                CXCursor_ClassDecl | CXCursor_StructDecl if named && c.is_definition() && !c.is_specialization() => {
                    let is_qt = !at_top || name.starts_with('Q');
                    if !is_qt || name.contains("Private") || name == "QtMetaTypePrivate" {
                        continue;
                    }
                    if c.is_deprecated() {
                        self.skip_type(c, "class", "deprecated");
                        continue;
                    }
                    // Qt's tables of functions per OpenGL version.
                    if name.ends_with("Backend") && name.starts_with("QOpenGL") {
                        self.skip_type(c, "class", "internal to Qt");
                        continue;
                    }
                    self.classes.insert(c.qualified(), c);
                    self.collect(c);
                }
                CXCursor_EnumDecl if named && c.is_definition() => {
                    if c.is_deprecated() {
                        self.skip_type(c, "enum", "deprecated");
                    } else {
                        self.enums.insert(c.qualified(), c);
                    }
                }
                CXCursor_TypedefDecl | CXCursor_TypeAliasDecl => {
                    let target = c.ty().canonical();
                    let args = target.template_args();
                    if target.spelling().starts_with("QFlags<") && args.len() == 1 {
                        let enumeration = args[0].canonical().declaration().qualified();
                        self.flags.entry(enumeration).or_insert_with(|| c.qualified());
                    }
                }
                _ => {}
            }
        }
    }

    /// Remembers that the class or enum `c` has no binding.
    fn skip_type(&self, c: Cursor, what: &str, why: &str) {
        let Some((module, _)) = self.location(c) else { return };
        let name = c.name();
        let cpp = c.qualified();
        if !name.starts_with(|c: char| c.is_ascii_alphabetic()) || name.contains(' ') || cpp.contains("Private") {
            return;
        }
        self.skipped
            .borrow_mut()
            .entry((module, format!("{what} {cpp}")))
            .or_insert_with(|| why.into());
    }

    /// Remembers that `c` has no binding. What Cute is not meant to call does
    /// not count.
    fn skip(&self, c: Cursor, why: &str) {
        let Some((module, _)) = self.location(c) else { return };
        let name = c.name();
        if c.is_deprecated()
            || c.is_deleted()
            || name.starts_with("operator")
            || name.starts_with("qt_")
            || name.starts_with('_')
        {
            return;
        }
        let signature = format!("{}::{}", c.parent().qualified(), c.signature());
        self.skipped
            .borrow_mut()
            .entry((module, signature))
            .or_insert_with(|| why.into());
    }

    /// `qEnvironmentVariable`, `qRed` and the other global functions of Qt. Cute
    /// has one signature per name, so trailing parameters that only some
    /// overloads take become optional; other overloads are left out.
    fn free_functions(&mut self) {
        let mut found: BTreeMap<String, Vec<(String, String, Func, Cursor)>> = BTreeMap::new();
        for c in self.functions.clone() {
            let name = c.name();
            let parent = c.parent().kind();
            let global = parent == CXCursor_TranslationUnit || parent == CXCursor_LinkageSpec;
            let Some((module, header)) = self.location(c) else {
                continue;
            };
            let wanted = name.len() > 1
                && name.starts_with('q')
                && !name.starts_with("qt_")
                // What moc and the QML type registrar declare for themselves.
                && !name.starts_with("qml_")
                && !["qHash", "qSwap", "qRegisterNormalizedMetaType", "qRegisterResourceData"].contains(&name.as_str())
                && !name.starts_with("qRegister")
                // Casts, C string functions over buffers, and internals.
                && !name.ends_with("_cast")
                && !name.ends_with("_helper")
                && !name.starts_with("qstr")
                && name != "qBadAlloc"
                && !name.starts_with("qUnregister");
            if !global || c.is_deprecated() || c.is_deleted() || !c.is_public() {
                continue;
            }
            if !wanted {
                self.skip(c, "free function that is internal or has no `q` prefix");
                continue;
            }
            let Some((mut f, shortened)) = self.callable(c, Use::Function(&name)) else {
                continue;
            };
            let result = c.result().canonical();
            if result.kind() != CXType_Void {
                match self.map_result(result) {
                    Some((ty, view)) => {
                        f.ret = Some(ty);
                        if view {
                            f.attrs.push("view".into());
                        }
                    }
                    None => {
                        self.skip(c, self.unmapped(result));
                        continue;
                    }
                }
            }
            if shortened {
                f.params.retain(|p| !p.ty.is_empty());
            }
            let overloads = found.entry(name).or_default();
            if !overloads.iter().any(|o| o.2.key() == f.key()) {
                overloads.push((module, header, f, c));
            }
        }
        for (name, mut overloads) in found {
            // The longest first, so that shorter ones can fold into it.
            overloads.sort_by_key(|o| {
                (
                    o.2.attrs.len() + o.2.params.iter().filter(|p| !p.attrs.is_empty()).count(),
                    usize::MAX - o.2.params.len(),
                )
            });
            let (module, header, mut chosen, _) = overloads.remove(0);
            for (_, _, other, cursor) in overloads {
                let prefix = other.params.len() <= chosen.params.len()
                    && other.ret == chosen.ret
                    && other.params.iter().zip(&chosen.params).all(|(a, b)| a.ty == b.ty);
                if prefix {
                    for p in chosen.params.iter_mut().skip(other.params.len()) {
                        p.default.get_or_insert(None);
                    }
                } else {
                    self.skip(cursor, "overload of a free function");
                }
            }
            self.api.functions.insert(name, (module, header, chosen));
        }
    }

    /// Why `ty` has no Cute spelling.
    fn unmapped(&self, ty: Type) -> &'static str {
        let t = ty.canonical();
        match t.kind() {
            CXType_Pointer => match t.pointee().canonical() {
                p if p.kind() == CXType_Char_S && p.is_const() => "const char pointer",
                p if matches!(p.kind(), CXType_Char_S | CXType_UChar | CXType_SChar | CXType_Void) => "raw memory",
                p if matches!(p.kind(), CXType_FunctionProto | CXType_FunctionNoProto) => "function pointer",
                p if p.is_const() => "const pointer",
                p if p.kind() == CXType_Pointer => "pointer to a pointer",
                p if p.kind() == CXType_Record
                    && self.kinds.get(&p.declaration().qualified()) != Some(&Kind::Struct) =>
                {
                    "pointer to an unbound class"
                }
                _ => "out parameter (pointer)",
            },
            CXType_LValueReference if !t.pointee().is_const() => "non-const reference",
            CXType_LValueReference => self.unmapped(t.pointee()),
            CXType_RValueReference => "rvalue reference",
            CXType_Char16 | CXType_Char32 | CXType_Char_S | CXType_WChar => "character type",
            CXType_Long | CXType_ULong => "long or size_t",
            CXType_ConstantArray | CXType_IncompleteArray => "array",
            CXType_Record => {
                let name = t.declaration().qualified();
                match name.as_str() {
                    "QStringView" | "QAnyStringView" | "QByteArrayView" | "QLatin1String" | "QLatin1StringView"
                    | "QUtf8StringView" => "view result",
                    n if n.starts_with("std::") => "standard library type",
                    "QList" | "QSet" | "QHash" | "QMap" | "QFlags" => "container of an unbound type",
                    _ => "unbound class",
                }
            }
            _ => "other type",
        }
    }

    fn collect_hash(&mut self, functions: Vec<Cursor>) {
        for f in functions.into_iter().filter(|f| f.name() == "qHash" && !f.is_deleted()) {
            if let Some(first) = f.params().first() {
                let ty = first.ty().canonical();
                let ty = if ty.kind() == CXType_LValueReference {
                    ty.pointee()
                } else {
                    ty
                };
                self.hashable.insert(ty.declaration().qualified());
            }
        }
    }

    fn header_for(&self, cpp: &str, location: (String, String)) -> String {
        let (module, header) = location;
        let outer = cpp.split("::").next().unwrap_or(cpp);
        let short = format!("{module}/{outer}");
        if std::path::Path::new(&self.cfg.include_root).join(&short).is_file() {
            short
        } else {
            header
        }
    }

    fn enumeration(&mut self, cpp: &str, c: Cursor) {
        let Some(location) = self.location(c) else { return };
        let module = location.0.clone();
        let cases: Vec<String> = c
            .children()
            .into_iter()
            .filter(|v| v.kind() == CXCursor_EnumConstantDecl && !v.is_deprecated())
            .map(Cursor::name)
            .filter(|n| !KEYWORDS.contains(&n.as_str()) && !n.starts_with('_'))
            .collect();
        let name = dotted(cpp);
        self.api.enums.insert(
            name.clone(),
            Enum {
                name,
                header: self.header_for(cpp, location),
                module,
                scoped: c.is_scoped_enum(),
                flags: self.flags.get(cpp).map(|f| dotted(f)),
                cases,
            },
        );
    }

    // ----- types -----

    /// The Cute spelling of a C++ type, or `None` when it has none.
    fn map_type(&self, ty: Type, is_param: bool) -> Option<String> {
        let t = ty.canonical();
        match t.kind() {
            CXType_Bool => Some("Bool".into()),
            CXType_Int => Some("Int32".into()),
            CXType_UInt => Some("UInt32".into()),
            CXType_Short => Some("Int16".into()),
            CXType_UShort => Some("UInt16".into()),
            CXType_SChar => Some("Int8".into()),
            CXType_UChar => Some("UInt8".into()),
            CXType_LongLong => Some("Int".into()),
            CXType_ULongLong => Some("UInt64".into()),
            CXType_Double => Some("Float".into()),
            CXType_Float => Some("Float32".into()),
            // Cute has no type of its own for these: the value is converted.
            CXType_Char16 => Some("UInt16".into()),
            CXType_Char32 => Some("UInt32".into()),
            CXType_Long => Some("Int".into()),
            CXType_ULong => Some("UInt64".into()),
            CXType_LValueReference => {
                let target = t.pointee();
                target.is_const().then(|| self.map_type(target, is_param)).flatten()
            }
            CXType_Pointer => {
                let target = t.pointee();
                let cpp = target.declaration().qualified();
                let is_object = self.kinds.get(&cpp) == Some(&Kind::Object);
                // Returning a pointer to const would lose the const.
                (is_object && (is_param || !target.is_const())).then(|| format!("{}?", dotted(&cpp)))
            }
            CXType_Enum => {
                let cpp = t.declaration().qualified();
                self.enums.contains_key(&cpp).then(|| dotted(&cpp))
            }
            CXType_Record => self.map_record(t, is_param),
            _ => None,
        }
    }

    fn map_record(&self, t: Type, is_param: bool) -> Option<String> {
        let decl = t.declaration();
        let cpp = decl.qualified();
        let args = t.template_args();
        // Elements of containers are never null in Qt's own API.
        let element = |i: usize| {
            let ty = *args.get(i)?;
            // A list of `long` is not the list of `long long` that Cute would make.
            if converted(ty) {
                return None;
            }
            let ty = self.map_type(ty, false)?;
            Some(ty.trim_end_matches('?').to_string())
        };
        match cpp.as_str() {
            "QStringView" | "QAnyStringView" if is_param => return Some("String".into()),
            "QByteArrayView" if is_param => return Some("QByteArray".into()),
            "QStringView" | "QAnyStringView" | "QByteArrayView" | "QLatin1String" | "QLatin1StringView"
            | "QUtf8StringView" => return None,
            "QList" => return Some(format!("[{}]", element(0)?)),
            "QSet" => return Some(format!("Set<{}>", element(0)?)),
            "QHash" => return Some(format!("[{}: {}]", element(0)?, element(1)?)),
            "std::optional" => return Some(format!("{}?", element(0)?)),
            "QFlags" => {
                let enumeration = args.first()?.canonical().declaration().qualified();
                let known = self.enums.contains_key(&enumeration);
                return self.flags.get(&enumeration).filter(|_| known).map(|f| dotted(f));
            }
            _ => {}
        }
        (self.kinds.get(&cpp) == Some(&Kind::Struct)).then(|| dotted(&cpp))
    }

    /// A `const` pointer result that Cute hands out all the same, since there
    /// is no other way to reach the object: what a drag or the clipboard carries.
    fn read_through_const(&self, owner: Cursor, name: &str, result: Type) -> Option<(String, bool)> {
        const LISTED: &[(&str, &str)] = &[("QDropEvent", "mimeData"), ("QClipboard", "mimeData")];
        let t = result.canonical();
        if t.kind() != CXType_Pointer || !LISTED.contains(&(owner.name().as_str(), name)) {
            return None;
        }
        let class = t.pointee().canonical().declaration().qualified();
        Some((format!("{}?", dotted(&class)), false))
    }

    /// A result, and whether it has to be copied: a view does not own what it
    /// shows, so it is turned into a `String` or `QByteArray` at once.
    fn map_result(&self, ty: Type) -> Option<(String, bool)> {
        let t = ty.canonical();
        if t.kind() == CXType_Pointer && is_const_char(t.pointee()) {
            return Some(("String".into(), true));
        }
        match t.declaration().qualified().as_str() {
            "QStringView" | "QAnyStringView" | "QLatin1String" | "QLatin1StringView" | "QUtf8StringView"
                if t.kind() == CXType_Record =>
            {
                Some(("String".into(), true))
            }
            "QByteArrayView" if t.kind() == CXType_Record => Some(("QByteArray".into(), true)),
            _ => Some((self.map_type(ty, false)?, false)),
        }
    }

    /// Parameters that Cute passes as another C++ type than the one it names:
    /// `const char *` text, and pointers and references to a value that the
    /// function reads or fills in.
    fn indirect(&self, c: Cursor, next: Option<Cursor>, used: Use) -> Option<(String, &'static str)> {
        let name = match used {
            Use::Method(name, _) | Use::Function(name) => name,
            Use::Signal | Use::Constructor => return None,
        };
        let t = c.ty().canonical();
        // The `'f'` of `QString::number(x, 'f', 2)`.
        if t.kind() == CXType_Char_S && c.name() == "format" && ["number", "setNum"].contains(&name) {
            return Some(("String".into(), "format"));
        }
        if t.kind() != CXType_Pointer && t.kind() != CXType_LValueReference {
            return None;
        }
        // A pointer followed by a length is a buffer or an array.
        let counted = next.is_some_and(|n| {
            let kind = n.ty().canonical().kind();
            let integer = [CXType_Int, CXType_UInt, CXType_Long, CXType_ULong, CXType_LongLong].contains(&kind);
            let word = n.name().to_lowercase();
            integer
                && (["len", "size", "count", "num", "max"].iter().any(|w| word.contains(w))
                    || ["n", "l"].contains(&word.as_str()))
        });
        let array = [
            "data",
            "values",
            "points",
            "buffer",
            "array",
            "begin",
            "end",
            "first",
            "last",
            "v",
            "constData",
        ];
        if counted || array.contains(&c.name().as_str()) || ["copyDataTo", "writeData"].contains(&name) {
            return None;
        }
        let target = t.pointee();
        if t.kind() == CXType_Pointer && is_const_char(target) {
            // The name of a slot, as `SLOT()` writes it. Cute passes functions.
            if ["member", "slot", "signal"].contains(&c.name().as_str()) {
                return None;
            }
            return Some(("String".into(), "cstr"));
        }
        // What is stored for later cannot be the address of a variable.
        let owner = match used {
            Use::Method(_, owner) => owner,
            _ => "",
        };
        if name.starts_with("set") || name == "swap" || name.starts_with("gl") || owner.starts_with("QOpenGL") {
            return None;
        }
        let value = target.canonical();
        let plain = matches!(
            value.kind(),
            CXType_Bool | CXType_Int | CXType_UInt | CXType_LongLong | CXType_Double | CXType_Float | CXType_Enum
        );
        let decl = value.declaration().qualified();
        let record = value.kind() == CXType_Record
            && (self.kinds.get(&decl) == Some(&Kind::Struct) || decl == "QList" || decl == "QString");
        if !plain && !record {
            return None;
        }
        let mapped = self.map_type(target, false)?;
        // Cute's list of objects is not the list of pointers that Qt fills.
        let element = value.template_args().first().map(|t| t.canonical().kind());
        if decl == "QList" && element == Some(CXType_Pointer) {
            return None;
        }
        let attr = match (t.kind(), target.is_const()) {
            (CXType_Pointer, false) => "out",
            (CXType_Pointer, true) if record && decl != "QList" => "cptr",
            (CXType_LValueReference, false) => "outref",
            _ => return None,
        };
        Some((mapped, attr))
    }

    fn param(&self, c: Cursor, index: usize, next: Option<Cursor>, used: Use) -> Option<Param> {
        let ty = c.ty();
        let (mut mapped, attr) = match self.indirect(c, next, used) {
            Some((mapped, attr)) => (mapped, Some(attr)),
            None => (self.map_type(ty, true)?, None),
        };
        let canonical = ty.canonical();
        if canonical.kind() == CXType_Pointer {
            // Handlers always get an event and a painter.
            let class = mapped.trim_end_matches('?').to_string();
            if class == "QPainter" || self.is_event(&class) {
                mapped = class;
            }
        }
        let mut name = c.name();
        if name.is_empty() {
            name = format!("arg{}", index + 1);
        } else if KEYWORDS.contains(&name.as_str()) {
            name.push('_');
        }
        let default = self.default_of(c, &mapped);
        // The default of `bool *ok = nullptr` is not a `Bool`.
        let default = default.map(|d| d.filter(|_| attr.is_none()));
        Some(Param {
            name,
            by_ref: canonical.kind() == CXType_LValueReference && attr.is_none(),
            ty: mapped,
            default,
            attrs: attr.into_iter().map(String::from).collect(),
        })
    }

    fn is_event(&self, class: &str) -> bool {
        let mut at = self.classes.get(class).copied();
        while let Some(c) = at {
            if c.name() == "QEvent" {
                return true;
            }
            at = c
                .children()
                .into_iter()
                .find(|b| b.kind() == CXCursor_CXXBaseSpecifier)
                .and_then(|b| self.classes.get(&b.ty().canonical().declaration().qualified()).copied());
        }
        false
    }

    /// `None`: required. `Some(None)`: optional, without a Cute spelling.
    fn default_of(&self, c: Cursor, ty: &str) -> Option<Option<String>> {
        let tokens = self.unit.tokens(c);
        let at = tokens.iter().position(|t| t == "=")?;
        let text = tokens[at + 1..].concat();
        let is_number = text.trim_start_matches('-').parse::<u32>().is_ok();
        let spelled = match ty {
            "Bool" if text == "true" || text == "false" => Some(text),
            "Int" | "Int32" | "Int16" | "UInt32" if is_number => Some(text),
            "String" if text == "QString()" || text == "{}" || text == "{}," => Some("\"\"".into()),
            t if t.ends_with('?') && matches!(text.as_str(), "nullptr" | "0") => Some("null".into()),
            _ => None,
        };
        Some(spelled)
    }

    // ----- members -----

    /// Parameters after the first one Cute cannot spell are left out when they
    /// have defaults, such as `bool *ok = nullptr`. The flag says so.
    fn callable(&self, c: Cursor, used: Use) -> Option<(Func, bool)> {
        if c.is_deprecated() || c.is_deleted() {
            return None;
        }
        if c.is_variadic() {
            self.skip(c, "variadic");
            return None;
        }
        let mut out = Func {
            name: c.name(),
            ..Func::default()
        };
        let params = c.params();
        for (i, p) in params.iter().copied().enumerate() {
            if p.ty().spelling().contains("QPrivateSignal") {
                out.attrs.push("private".into());
                continue;
            }
            match self.param(p, i, params.get(i + 1).copied(), used) {
                Some(param) => out.params.push(param),
                None if self.unit.tokens(p).iter().any(|t| t == "=") => return Some((out, true)),
                None => {
                    self.skip(c, self.unmapped(p.ty()));
                    return None;
                }
            }
        }
        Some((out, false))
    }

    fn method(&self, c: Cursor, owner: Cursor) -> Option<Func> {
        let name = c.name();
        const INTERNAL: &[&str] = &["metaObject", "tr", "d_func", "detach", "isDetached", "data_ptr"];
        if name.starts_with("operator") || name.starts_with("qt_") || INTERNAL.contains(&name.as_str()) {
            return None;
        }
        let owner_name = owner.name();
        let (mut out, shortened) = self.callable(c, Use::Method(&name, &owner_name))?;
        if shortened && c.is_pure() {
            self.skip(c, "pure virtual with an unbound parameter");
            return None;
        }
        out.attrs.clear();
        let result = c.result().canonical();
        // Cute holds what a call returns by value, which would copy it.
        if result.kind() == CXType_LValueReference && self.is_move_only(result.pointee()) {
            self.skip(c, "returns a reference to a value that cannot be copied");
            return None;
        }
        let returns_self = result.kind() == CXType_LValueReference
            && !result.pointee().is_const()
            && result.pointee().declaration().qualified() == owner.qualified();
        if result.kind() != CXType_Void && !returns_self {
            let unconst = self.read_through_const(owner, &name, result);
            match unconst.clone().or_else(|| self.map_result(result)) {
                Some((ty, view)) => {
                    out.ret = Some(ty);
                    if unconst.is_some() {
                        out.attrs.push("unconst".into());
                    }
                    if view {
                        out.attrs.push("view".into());
                    }
                }
                None => {
                    self.skip(c, self.unmapped(result));
                    return None;
                }
            }
        }
        let children = c.children();
        let is_final = children.iter().any(|k| k.kind() == CXCursor_CXXFinalAttr);
        // A `const T *` to a value (`@cptr`) is spelled by an override as `T`;
        // one to an object needs `@const_cast` in an override file.
        let cptr = |i: usize| out.params.get(i).is_some_and(|p| p.attrs.iter().any(|a| a == "cptr"));
        let const_pointer = c.params().iter().enumerate().any(|(i, p)| {
            let t = p.ty().canonical();
            t.kind() == CXType_Pointer && t.pointee().is_const() && !cptr(i)
        });
        // An override has to repeat the C++ types exactly.
        let inexact = const_pointer
            || out.attrs.iter().any(|a| a == "view")
            || out.params.iter().any(|p| p.attrs.iter().any(|a| a != "cptr"))
            || converted(c.result())
            || c.params().iter().any(|p| converted(p.ty()));
        for (name, on) in [
            ("static", c.is_static()),
            ("const", c.is_const()),
            ("virtual", c.is_virtual() && !is_final && !inexact && !shortened),
            ("pure", c.is_pure() && !inexact),
            ("protected", c.is_protected()),
        ] {
            if on {
                out.attrs.push(name.into());
            }
        }
        Some(out)
    }

    fn constructor(&self, c: Cursor, at: Cursor, is_qobject: bool) -> Option<Func> {
        if c.is_copy_or_move() || c.is_deprecated() || c.is_deleted() {
            return None;
        }
        let params = c.params();
        let spelled: Vec<String> = params.iter().map(|p| p.ty().canonical().spelling()).collect();
        if spelled.len() >= 2 && spelled[0] == "int &" && spelled[1] == "char **" {
            return Some(Func {
                name: "init".into(),
                attrs: vec!["argv".into()],
                params: vec![Param {
                    name: "args".into(),
                    ty: "[String]".into(),
                    by_ref: false,
                    default: None,
                    attrs: Vec::new(),
                }],
                ret: None,
            });
        }
        let (mut out, _) = self.callable(c, Use::Constructor)?;
        out.name = "init".into();
        for p in &mut out.params {
            // An item class such as `QGraphicsRectItem` takes its own kind.
            let parent = p.ty.trim_end_matches('?').replace('.', "::");
            if p.name == "parent" && p.ty.ends_with('?') && (is_qobject || self.derives_from(at, &parent)) {
                p.attrs.push("parent".into());
            }
        }
        if !c.is_explicit() && !out.params.is_empty() && out.params[1..].iter().all(|p| p.default.is_some()) {
            out.attrs.push("implicit".into());
        }
        Some(out)
    }

    fn class(&mut self, cpp: &str, c: Cursor, bits: &Bits) {
        let Some(location) = self.location(c) else { return };
        let module = location.0.clone();
        let name = dotted(cpp);
        let kind = self.kinds[cpp];
        let children = c.children();
        let bases: Vec<String> = children
            .iter()
            .filter(|b| b.kind() == CXCursor_CXXBaseSpecifier && b.is_public())
            .map(|b| b.ty().canonical().declaration().qualified())
            .filter(|b| self.classes.contains_key(b))
            .map(|b| dotted(&b))
            .collect();
        let is_qobject = self.derives_from(c, "QObject");
        let mut out = Class {
            header: self.header_for(cpp, location),
            cpp: cpp.to_string(),
            module,
            kind,
            attrs: Vec::new(),
            bases,
            inits: Vec::new(),
            props: Vec::new(),
            fields: Vec::new(),
            signals: Vec::new(),
            methods: Vec::new(),
            name: name.clone(),
        };
        if kind == Kind::Struct {
            if copy_is_refused(c) {
                out.attrs.push("move_only".into());
            }
            for (attr, bit) in [("eq", 32), ("ordered", 128), ("add", 256), ("sub", 512)] {
                if bits.has(bit) {
                    out.attrs.push(attr.into());
                }
            }
            if self.hashable.contains(cpp) {
                out.attrs.push("hash".into());
            }
        }
        let (mut declares_init, mut public_init) = (false, false);
        // A constructor that a subclass can call.
        let mut reachable_init = false;
        let mut members: Vec<Cursor> = Vec::new();
        let mut inherits_inits = false;
        for m in children {
            match m.kind() {
                CXCursor_UsingDeclaration if m.is_public() => {
                    let targets = m
                        .children()
                        .into_iter()
                        .filter(|r| r.kind() == CXCursor_OverloadedDeclRef);
                    let targets: Vec<Cursor> = targets.flat_map(Cursor::overloads).collect();
                    inherits_inits |= targets.iter().any(|t| t.kind() == CXCursor_Constructor);
                    members.extend(targets);
                }
                _ => members.push(m),
            }
        }
        let mut seen: BTreeMap<String, usize> = BTreeMap::new();
        for m in members {
            if !m.is_public() && !m.is_protected() {
                declares_init |= m.kind() == CXCursor_Constructor;
                // QAbstractListModel implements `columnCount` where nobody can
                // call it; a subclass still does not have to.
                if m.kind() == CXCursor_CXXMethod && m.is_virtual() && !m.is_pure() {
                    out.attrs.push(format!("implements(\"{}\")", m.name()));
                }
                continue;
            }
            match m.kind() {
                CXCursor_Constructor => {
                    declares_init = true;
                    reachable_init |= !m.is_copy_or_move() && !m.is_deleted();
                    public_init |= m.is_public() && !m.is_copy_or_move();
                    if let Some(init) = self.constructor(m, c, is_qobject) {
                        if !out.inits.iter().any(|i| i.key() == init.key()) {
                            out.inits.push(init);
                        }
                    }
                }
                CXCursor_CXXMethod if m.has_annotation("qt_signal") => {
                    if let Some((signal, false)) = self.callable(m, Use::Signal) {
                        if !out.signals.iter().any(|s| s.key() == signal.key()) {
                            out.signals.push(signal);
                        }
                    }
                }
                CXCursor_FunctionTemplate => self.skip(m, "template"),
                CXCursor_ConversionFunction if m.is_public() && !m.is_deleted() && !m.is_deprecated() => {
                    let result = m.result().canonical().declaration().qualified();
                    if result == "QVariant" && out.module != "QtCore" {
                        self.api.variants.insert(out.name.clone(), out.module.clone());
                    }
                }
                CXCursor_CXXMethod => {
                    let Some(method) = self.method(m, c) else { continue };
                    match seen.get(&method.key()) {
                        // `T *item()` and `const T *item() const`.
                        Some(at) => {
                            // `const QString &` is the better of two that look alike.
                            let text = |f: &Func| f.params.iter().any(|p| !p.attrs.is_empty());
                            if text(&out.methods[*at]) && !text(&method) {
                                out.methods[*at] = method;
                            } else if method.has("const") && !out.methods[*at].has("const") {
                                out.methods[*at].attrs.push("const".into());
                            }
                        }
                        None => {
                            seen.insert(method.key(), out.methods.len());
                            out.methods.push(method);
                        }
                    }
                }
                CXCursor_FieldDecl if m.is_public() && kind == Kind::Struct && !m.is_deprecated() => {
                    let field = m.name();
                    if let Some(ty) = self
                        .map_type(m.ty(), false)
                        .filter(|_| !KEYWORDS.contains(&field.as_str()))
                    {
                        out.fields.push((field, ty));
                    }
                }
                _ => {}
            }
        }
        // libclang does not list the default constructor among those that a
        // `using Base::Base` brings in: there the compiler's answer counts.
        let takes_nothing = |i: &Func| i.params.iter().all(|p| p.default.is_some());
        let missing = !declares_init || inherits_inits && !out.inits.iter().any(takes_nothing);
        if bits.has(4) && missing {
            public_init = true;
            out.inits.push(Func {
                name: "init".into(),
                ..Func::default()
            });
        }
        if kind == Kind::Object && (bits.has(16) || !public_init || !bits.has(8)) {
            out.attrs.push("abstract".into());
        }
        // Only Qt makes a `QClipboard`, and nothing derives from it.
        if kind == Kind::Object && declares_init && !reachable_init && !inherits_inits {
            out.attrs.push("sealed".into());
        }
        pass_text_whole(&mut out.methods);
        self.api.classes.insert(name, out);
    }

    fn is_move_only(&self, t: Type) -> bool {
        let class = t.canonical().declaration().qualified();
        self.classes.get(&class).is_some_and(|c| copy_is_refused(*c))
    }

    fn derives_from(&self, c: Cursor, base: &str) -> bool {
        c.qualified() == base
            || c.children()
                .into_iter()
                .filter(|b| b.kind() == CXCursor_CXXBaseSpecifier)
                .filter_map(|b| self.classes.get(&b.ty().canonical().declaration().qualified()))
                .any(|b| self.derives_from(*b, base))
    }

    /// Adds Q_PROPERTY entries; their types come from the getters.
    fn properties(&mut self, properties: &Properties) {
        let names: Vec<String> = self.api.classes.keys().cloned().collect();
        for name in names {
            let Some(list) = properties.get(&self.api.classes[&name].cpp) else {
                continue;
            };
            let chain = self.api.ancestors(&name);
            let mut props = Vec::new();
            for p in list {
                let field = |key: &str| p[key].as_str().map(str::to_string);
                let (Some(prop), Some(read)) = (field("name"), field("read")) else {
                    continue;
                };
                if KEYWORDS.contains(&prop.as_str()) {
                    continue;
                }
                let find = |method: &str, args: usize| {
                    chain.iter().find_map(|c| {
                        c.methods.iter().find(|m| {
                            let required = m.params.iter().filter(|p| p.default.is_none()).count();
                            m.name == method
                                && !m.has("protected")
                                && !m.has("view")
                                && required <= args
                                && m.params.len() >= args
                        })
                    })
                };
                let Some(ty) = find(&read, 0).and_then(|g| g.ret.clone()) else {
                    continue;
                };
                let mut attrs = Vec::new();
                if read != prop {
                    attrs.push(format!("getter({read})"));
                }
                match field("write").filter(|w| find(w, 1).is_some()) {
                    Some(w) if w == format!("set{}{}", prop[..1].to_uppercase(), &prop[1..]) => {}
                    Some(w) => attrs.push(format!("setter({w})")),
                    None => attrs.push("readonly".into()),
                }
                let is_signal = |n: &String| chain.iter().any(|c| c.signals.iter().any(|s| s.name == *n));
                if let Some(n) = field("notify").filter(is_signal) {
                    attrs.push(format!("notify({n})"));
                }
                props.push(Prop { name: prop, ty, attrs });
            }
            let Some(class) = self.api.classes.get_mut(&name) else {
                continue;
            };
            // `label.text` is the one way to read a property; virtual getters
            // stay so that they can be overridden.
            for p in &props {
                let same: Vec<bool> = class
                    .methods
                    .iter()
                    .map(|m| m.name == p.name && m.params.is_empty() && !m.has("virtual"))
                    .collect();
                let overloads = class.methods.iter().filter(|m| m.name == p.name).count();
                if overloads == 1 {
                    let mut keep = same.into_iter().map(|s| !s);
                    class.methods.retain(|_| keep.next().unwrap_or(true));
                }
            }
            class.props = props;
        }
    }

    /// Marks classes whose remaining pure virtuals Cute cannot override.
    fn unmapped_pure_methods(&mut self) {
        let mut marks: Vec<(String, String)> = Vec::new();
        for (cpp, c) in &self.classes {
            let name = dotted(cpp);
            let Some(class) = self.api.classes.get(&name) else {
                continue;
            };
            if class.kind != Kind::Object {
                continue;
            }
            let left: Vec<String> = self
                .open_pure(*c)
                .into_iter()
                .filter(|m| {
                    let chain = self.api.ancestors(&name);
                    !chain
                        .iter()
                        .any(|a| a.methods.iter().any(|x| x.name == *m && x.has("pure")))
                })
                .collect();
            marks.extend(left.into_iter().map(|m| (name.clone(), m)));
        }
        for (class, method) in marks {
            if let Some(c) = self.api.classes.get_mut(&class) {
                c.attrs.push(format!("unmapped_pure(\"{method}\")"));
            }
        }
    }

    fn open_pure(&self, c: Cursor) -> BTreeSet<String> {
        let mut open = BTreeSet::new();
        let children = c.children();
        for base in children.iter().filter(|b| b.kind() == CXCursor_CXXBaseSpecifier) {
            if let Some(b) = self.classes.get(&base.ty().canonical().declaration().qualified()) {
                open.extend(self.open_pure(*b));
            }
        }
        for m in children.iter().filter(|m| m.kind() == CXCursor_CXXMethod) {
            if m.is_pure() {
                open.insert(m.name());
            } else {
                open.remove(&m.name());
            }
        }
        open
    }
}
