use std::fmt;

/// The type of a value while checking. Reference kinds that only matter for
/// storage (`child`) are kept on the field, not here.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Ty {
    /// Already reported; converts to anything so one mistake gives one error.
    Error,
    /// The expression never produces a value (`return`, `break`).
    Never,
    Unit,
    Null,
    EmptyList,
    EmptyMap,
    Int,
    /// A Qt integer that is not `qint64`, by its Cute name (`Int32`, `UInt8`).
    IntN(&'static str),
    Float,
    Float32,
    Bool,
    String,
    List(Box<Ty>),
    Map(Box<Ty>, Box<Ty>),
    Set(Box<Ty>),
    Range,
    Optional(Box<Ty>),
    Result(Box<Ty>, Box<Ty>),
    /// Value type, user-written or from the bindings.
    Struct(String),
    /// Reference-counted `class`.
    Class(String, Vec<Ty>),
    Enum(String),
    QtEnum(String),
    /// Combination of the named Qt enum's values (a `QFlags`).
    Flags(String),
    /// Borrowed object.
    Object(String),
    /// Holds `Object` or `Optional(Object)`.
    Owned(Box<Ty>),
    Weak(String),
    /// `weak C?` of a class: a `std::weak_ptr`, read as `C?`.
    WeakClass(Box<Ty>),
    Param(String),
    /// A value of an interface type: `cute::Any` in C++.
    Interface(String),
    /// A function value that may be kept: `cute::Fn` in C++.
    Fn(FnSig),
    /// A local closure, or a parameter without `@stored`: valid while the
    /// variables around it are.
    LocalFn(FnSig),
    /// Result of calling an `async fn` without awaiting it.
    Task(Box<Ty>),
    /// The handle of a background job, by what the job returns.
    Job(Box<Ty>),
    /// The handle of a job that sends pieces: their type and the result's.
    Stream(Box<Ty>, Box<Ty>),
    /// What a job sends the pieces of its stream to.
    Sink(Box<Ty>),
}

/// What a function value takes and returns.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FnSig {
    pub is_async: bool,
    pub params: Vec<Ty>,
    pub ret: Box<Ty>,
}

impl FnSig {
    /// A call passes a `weak T?` as `T?`, also where the `weak` comes from a
    /// type argument.
    pub fn new(is_async: bool, params: Vec<Ty>, ret: Ty) -> FnSig {
        let passed = |t: Ty| match t {
            Ty::Weak(_) => t.optional(),
            t => t,
        };
        FnSig {
            is_async,
            params: params.into_iter().map(passed).collect(),
            ret: Box::new(passed(ret)),
        }
    }

    fn map(&self, f: &dyn Fn(&Ty) -> Option<Ty>) -> FnSig {
        let params = self.params.iter().map(|t| t.map(f)).collect();
        FnSig::new(self.is_async, params, self.ret.map(f))
    }
}

impl fmt::Display for FnSig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let params: Vec<String> = self.params.iter().map(Ty::to_string).collect();
        let prefix = if self.is_async { "async " } else { "" };
        write!(f, "{prefix}fn({})", params.join(", "))?;
        if *self.ret != Ty::Unit {
            write!(f, " -> {}", self.ret)?;
        }
        Ok(())
    }
}

/// Cute name and C++ name of the sized integers.
pub const SIZED_INTS: &[(&str, &str)] = &[
    ("Int32", "int"),
    ("Int8", "qint8"),
    ("Int16", "qint16"),
    ("UInt8", "quint8"),
    ("UInt16", "quint16"),
    ("UInt32", "quint32"),
    ("UInt64", "quint64"),
];

/// The least and the greatest value of a sized integer.
pub fn sized_range(name: &str) -> (i128, i128) {
    let bits: u32 = name
        .trim_start_matches(|c: char| !c.is_ascii_digit())
        .parse()
        .unwrap_or(64);
    if name.starts_with('U') {
        (0, (1 << bits) - 1)
    } else {
        (-(1 << (bits - 1)), (1 << (bits - 1)) - 1)
    }
}

impl Ty {
    pub fn optional(self) -> Ty {
        match self {
            Ty::Optional(_) | Ty::Error => self,
            Ty::Weak(n) => Ty::Optional(Box::new(Ty::Object(n))),
            Ty::WeakClass(t) => Ty::Optional(t),
            other => Ty::Optional(Box::new(other)),
        }
    }

    pub fn is_int(&self) -> bool {
        matches!(self, Ty::Int | Ty::IntN(_))
    }

    pub fn is_float(&self) -> bool {
        matches!(self, Ty::Float | Ty::Float32)
    }

    /// Null is represented by the C++ value itself, not by `std::optional`.
    pub fn is_pointer(&self) -> bool {
        matches!(
            self,
            Ty::Object(_) | Ty::Class(..) | Ty::Interface(_) | Ty::Fn(_) | Ty::LocalFn(_)
        )
    }

    /// The object class behind any kind of object reference.
    pub fn object(&self) -> Option<&str> {
        match self {
            Ty::Object(n) | Ty::Weak(n) => Some(n),
            Ty::Optional(t) | Ty::Owned(t) => t.object(),
            _ => None,
        }
    }

    /// The non-null type inside a nullable one.
    /// `T` of a `T?`, and any other type as it is.
    pub fn without_null(&self) -> &Ty {
        match self {
            Ty::Optional(t) => t,
            t => t,
        }
    }

    pub fn non_null(&self) -> Option<Ty> {
        match self {
            Ty::Optional(t) => Some((**t).clone()),
            Ty::Weak(n) => Some(Ty::Object(n.clone())),
            Ty::WeakClass(t) => Some((**t).clone()),
            Ty::Owned(t) => t.non_null().map(|t| Ty::Owned(Box::new(t))),
            _ => None,
        }
    }

    /// Contains a borrowed or owned object at any depth. Weak ones are fine.
    pub fn holds_object(&self) -> bool {
        match self {
            Ty::Object(_) | Ty::Owned(_) => true,
            Ty::List(t) | Ty::Set(t) | Ty::Optional(t) => t.holds_object(),
            Ty::Map(k, v) | Ty::Result(k, v) => k.holds_object() || v.holds_object(),
            Ty::Class(_, args) => args.iter().any(Ty::holds_object),
            _ => false,
        }
    }

    /// The signature of a function type, nullable or not.
    pub fn signature(&self) -> Option<&FnSig> {
        match self {
            Ty::Fn(sig) | Ty::LocalFn(sig) => Some(sig),
            Ty::Optional(t) => t.signature(),
            _ => None,
        }
    }

    /// A function type that nobody may keep, nullable or not.
    pub fn is_local_fn(&self) -> bool {
        match self {
            Ty::LocalFn(_) => true,
            Ty::Optional(t) => t.is_local_fn(),
            _ => false,
        }
    }

    /// Is or contains a function value or a local closure.
    pub fn holds_fn(&self) -> bool {
        match self {
            Ty::Fn(_) | Ty::LocalFn(_) => true,
            Ty::List(t) | Ty::Set(t) | Ty::Optional(t) | Ty::Owned(t) => t.holds_fn(),
            Ty::Map(k, v) | Ty::Result(k, v) => k.holds_fn() || v.holds_fn(),
            Ty::Class(_, args) => args.iter().any(Ty::holds_fn),
            _ => false,
        }
    }

    /// Is or contains a closure.
    pub fn holds_closure(&self) -> bool {
        match self {
            Ty::LocalFn(_) => true,
            Ty::List(t) | Ty::Set(t) | Ty::Optional(t) | Ty::Owned(t) => t.holds_closure(),
            Ty::Map(k, v) | Ty::Result(k, v) => k.holds_closure() || v.holds_closure(),
            Ty::Class(_, args) => args.iter().any(Ty::holds_closure),
            _ => false,
        }
    }

    /// Mentions a type parameter.
    pub fn has_param(&self) -> bool {
        match self {
            Ty::Param(_) => true,
            Ty::Class(_, args) => args.iter().any(Ty::has_param),
            Ty::List(t) | Ty::Set(t) | Ty::Optional(t) => t.has_param(),
            Ty::Map(k, v) | Ty::Result(k, v) => k.has_param() || v.has_param(),
            _ => false,
        }
    }

    pub fn mentions_sink(&self) -> bool {
        match self {
            Ty::Sink(_) => true,
            Ty::List(t) | Ty::Set(t) | Ty::Optional(t) => t.mentions_sink(),
            Ty::Map(k, v) | Ty::Result(k, v) => k.mentions_sink() || v.mentions_sink(),
            _ => false,
        }
    }

    /// Contains a generic object that can hold on to borrowed objects.
    pub fn holds_generic(&self) -> bool {
        match self {
            Ty::Class(..) => self.holds_object(),
            Ty::List(t) | Ty::Set(t) | Ty::Optional(t) => t.holds_generic(),
            Ty::Map(k, v) | Ty::Result(k, v) => k.holds_generic() || v.holds_generic(),
            _ => false,
        }
    }

    /// Can depend on an object that somebody else owns.
    pub fn borrows(&self) -> bool {
        self.holds_object() || self.signature().is_some() || matches!(self, Ty::Task(_) | Ty::Interface(_))
    }

    /// The class of the objects that an `[owned T]` list or a `[K: owned T]`
    /// map owns.
    pub fn owned_class(&self) -> Option<&str> {
        match self {
            Ty::List(t) | Ty::Map(_, t) => match &**t {
                Ty::Owned(o) => o.object(),
                _ => None,
            },
            _ => None,
        }
    }

    pub fn owns_elements(&self) -> bool {
        self.owned_class().is_some()
    }

    /// An owned object, list or map: deleting it deletes objects.
    pub fn is_owner(&self) -> bool {
        matches!(self, Ty::Owned(_)) || self.owns_elements()
    }

    /// The type of a borrowed look at an owned list or map: `[T]`, `[K: T]`.
    pub fn view_of_owned(&self) -> Option<Ty> {
        match self {
            Ty::List(t) => match &**t {
                Ty::Owned(o) => Some(Ty::List(o.clone())),
                _ => None,
            },
            Ty::Map(k, v) => match &**v {
                Ty::Owned(o) => Some(Ty::Map(k.clone(), o.clone())),
                _ => None,
            },
            _ => None,
        }
    }

    /// What `-> owned` of a binding makes of the result type: a list owns its
    /// elements.
    pub fn owned_result(self) -> Ty {
        match self {
            Ty::List(t) => Ty::List(Box::new(Ty::Owned(t))),
            other => Ty::Owned(Box::new(other)),
        }
    }

    /// Cannot be copied in C++, only moved.
    pub fn is_unique(&self) -> bool {
        match self {
            Ty::Owned(_) | Ty::Task(_) => true,
            Ty::List(t) | Ty::Map(_, t) => matches!(**t, Ty::Owned(_)),
            Ty::Optional(t) => t.is_unique(),
            Ty::Result(t, e) => t.is_unique() || e.is_unique(),
            _ => false,
        }
    }

    /// The type a new variable gets when initialised from this one.
    pub fn widened(&self) -> Ty {
        match self {
            Ty::IntN(_) => Ty::Int,
            Ty::Float32 => Ty::Float,
            other => other.clone(),
        }
    }

    pub fn map(&self, f: &dyn Fn(&Ty) -> Option<Ty>) -> Ty {
        if let Some(t) = f(self) {
            return t;
        }
        let go = |t: &Ty| Box::new(t.map(f));
        match self {
            Ty::List(t) => Ty::List(go(t)),
            Ty::Set(t) => Ty::Set(go(t)),
            Ty::Map(k, v) => Ty::Map(go(k), go(v)),
            Ty::Optional(t) => t.map(f).optional(),
            Ty::Result(t, e) => Ty::Result(go(t), go(e)),
            Ty::Class(n, args) => Ty::Class(n.clone(), args.iter().map(|t| t.map(f)).collect()),
            Ty::Owned(t) => Ty::Owned(go(t)),
            Ty::Fn(sig) => Ty::Fn(sig.map(f)),
            Ty::LocalFn(sig) => Ty::LocalFn(sig.map(f)),
            Ty::Task(t) => Ty::Task(go(t)),
            Ty::Job(t) => Ty::Job(go(t)),
            Ty::Stream(p, r) => Ty::Stream(go(p), go(r)),
            Ty::Sink(t) => Ty::Sink(go(t)),
            Ty::WeakClass(t) => Ty::WeakClass(go(t)),
            other => other.clone(),
        }
    }
}

impl fmt::Display for Ty {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Ty::Error => write!(f, "<error>"),
            Ty::Never => write!(f, "Never"),
            Ty::Unit => write!(f, "Unit"),
            Ty::Null => write!(f, "null"),
            Ty::EmptyList => write!(f, "[]"),
            Ty::EmptyMap => write!(f, "[:]"),
            Ty::Int => write!(f, "Int"),
            Ty::IntN(n) => write!(f, "{n}"),
            Ty::Float => write!(f, "Float"),
            Ty::Float32 => write!(f, "Float32"),
            Ty::Bool => write!(f, "Bool"),
            Ty::String => write!(f, "String"),
            Ty::List(t) => write!(f, "[{t}]"),
            Ty::Map(k, v) => write!(f, "[{k}: {v}]"),
            Ty::Set(t) => write!(f, "Set<{t}>"),
            Ty::Range => write!(f, "Range"),
            Ty::Optional(t) if matches!(**t, Ty::Fn(_) | Ty::LocalFn(_)) => write!(f, "({t})?"),
            Ty::Optional(t) => write!(f, "{t}?"),
            Ty::Result(t, e) => write!(f, "Result<{t}, {e}>"),
            Ty::Class(n, args) if !args.is_empty() => {
                let args: Vec<String> = args.iter().map(Ty::to_string).collect();
                write!(f, "{n}<{}>", args.join(", "))
            }
            Ty::Struct(n)
            | Ty::Enum(n)
            | Ty::QtEnum(n)
            | Ty::Object(n)
            | Ty::Class(n, _)
            | Ty::Param(n)
            | Ty::Interface(n) => {
                write!(f, "{n}")
            }
            Ty::Flags(n) => write!(f, "flags of {n}"),
            Ty::Owned(t) => write!(f, "owned {t}"),
            Ty::Weak(n) => write!(f, "weak {n}?"),
            Ty::WeakClass(t) => write!(f, "weak {t}?"),
            Ty::Fn(sig) | Ty::LocalFn(sig) => write!(f, "{sig}"),
            Ty::Task(t) => write!(f, "un-awaited {t}"),
            Ty::Job(t) => write!(f, "Job<{t}>"),
            Ty::Stream(p, r) => write!(f, "Stream<{p}, {r}>"),
            Ty::Sink(t) => write!(f, "Sink<{t}>"),
        }
    }
}
