//! Syntax tree. Spans are byte offsets into one file; `Span::file` indexes the
//! compilation's file table.

#[derive(Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct Span {
    pub file: usize,
    pub start: usize,
    pub end: usize,
}

/// On one line, so that syntax tree dumps stay readable.
impl std::fmt::Debug for Span {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}:{}..{}", self.file, self.start, self.end)
    }
}

impl Span {
    pub fn to(self, end: Span) -> Span {
        Span { end: end.end, ..self }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Name {
    pub text: String,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct Attr {
    pub name: String,
    /// `(label, value)`; the label is empty for positional arguments.
    pub args: Vec<(String, String)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RefKind {
    Plain,
    Owned,
    Child,
    Weak,
}

#[derive(Clone, Debug)]
pub struct TypeRef {
    pub kind: RefKind,
    pub base: TypeBase,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum TypeBase {
    Named(String, Vec<TypeRef>),
    List(Box<TypeRef>),
    Map(Box<TypeRef>, Box<TypeRef>),
    Optional(Box<TypeRef>),
    /// `fn(A, B) -> R`, or `async fn(...)`.
    Fn {
        is_async: bool,
        params: Vec<TypeRef>,
        ret: Option<Box<TypeRef>>,
    },
}

#[derive(Clone, Debug, Default)]
pub struct Program {
    pub imports: Vec<Name>,
    pub items: Vec<Item>,
}

#[derive(Clone, Debug)]
pub enum Item {
    Fn(FnDecl),
    Type(Box<TypeDecl>),
    Enum(EnumDecl),
    /// `let name: T = value` at the top level.
    Const(Box<ConstDecl>),
    /// `test "name" { }`, `setup { }` and `cleanup { }` of a test file.
    Test(Box<TestDecl>),
}

#[derive(Clone, Debug)]
pub struct ConstDecl {
    pub name: Name,
    pub is_private: bool,
    pub ty: TypeRef,
    pub value: Expr,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TestKind {
    Test,
    Setup,
    Cleanup,
}

#[derive(Clone, Debug)]
pub struct TestDecl {
    pub kind: TestKind,
    /// The text of the test's name; `setup` or `cleanup` for those.
    pub name: String,
    pub is_async: bool,
    pub attrs: Vec<Attr>,
    pub body: Block,
    /// The keyword and the name.
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct FnDecl {
    pub name: Name,
    pub is_async: bool,
    pub is_override: bool,
    pub is_slot: bool,
    pub is_private: bool,
    /// `test fn`: a helper that may `assert`, callable from test code only.
    pub is_test: bool,
    pub attrs: Vec<Attr>,
    /// `<T: Comparable + Printable, U>`.
    pub type_params: Vec<TypeParam>,
    pub params: Vec<Param>,
    pub ret: Option<TypeRef>,
    /// Absent only in `extern` declarations.
    pub body: Option<Block>,
}

#[derive(Clone, Debug)]
pub struct TypeParam {
    pub name: Name,
    pub constraints: Vec<Name>,
}

#[derive(Clone, Debug)]
pub struct Param {
    pub attrs: Vec<Attr>,
    pub name: Name,
    pub ty: TypeRef,
    pub default: Option<Expr>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TypeKind {
    Struct,
    Class,
    Object,
    Interface,
}

#[derive(Clone, Debug)]
pub struct TypeDecl {
    pub kind: TypeKind,
    pub name: Name,
    pub attrs: Vec<Attr>,
    pub is_extern: bool,
    /// Visible only inside its module.
    pub is_private: bool,
    pub type_params: Vec<Name>,
    pub base: Option<Name>,
    /// The names after the first one in the base list.
    pub more: Vec<Name>,
    pub fields: Vec<FieldDecl>,
    pub methods: Vec<FnDecl>,
    pub signals: Vec<SignalDecl>,
    pub inits: Vec<InitDecl>,
    pub deinit: Option<Block>,
    pub handlers: Vec<Handler>,
    pub tree: Option<TreeNode>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldKind {
    Prop,
    Var,
    Let,
}

#[derive(Clone, Debug)]
pub struct FieldDecl {
    pub kind: FieldKind,
    pub is_private: bool,
    pub attrs: Vec<Attr>,
    pub name: Name,
    pub ty: TypeRef,
    pub default: Option<Expr>,
}

#[derive(Clone, Debug)]
pub struct SignalDecl {
    pub attrs: Vec<Attr>,
    pub name: Name,
    pub params: Vec<Param>,
}

#[derive(Clone, Debug)]
pub struct InitDecl {
    pub attrs: Vec<Attr>,
    pub params: Vec<Param>,
    pub body: Option<Block>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct EnumDecl {
    /// Dotted for nested Qt enums, for example `QIODevice.OpenModeFlag`.
    pub name: Name,
    pub attrs: Vec<Attr>,
    pub is_extern: bool,
    pub is_private: bool,
    pub cases: Vec<EnumCase>,
}

#[derive(Clone, Debug)]
pub struct EnumCase {
    pub name: Name,
    pub fields: Vec<(Name, TypeRef)>,
}

/// `on a.b.sig(x, y) in ctx { ... }`
#[derive(Clone, Debug)]
pub struct Handler {
    pub sender: Option<Expr>,
    pub signal: Name,
    pub args: Vec<Name>,
    pub context: Option<Expr>,
    pub body: Block,
    pub span: Span,
}

/// One object in a `tree`. The root node stands for `self` and has no type.
#[derive(Clone, Debug)]
pub struct TreeNode {
    pub ty: Name,
    pub name: Option<Name>,
    pub bindings: Vec<(Name, Expr)>,
    pub handlers: Vec<Handler>,
    pub children: Vec<TreeNode>,
}

#[derive(Clone, Debug)]
pub struct Block {
    pub stmts: Vec<Stmt>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct Stmt {
    pub kind: StmtKind,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum StmtKind {
    Let {
        mutable: bool,
        name: Name,
        ty: Option<TypeRef>,
        init: Expr,
    },
    Assign {
        target: Expr,
        /// `=`, `+=`, `-=`, `*=`, `/=`
        op: &'static str,
        value: Expr,
    },
    Expr(Expr),
    Return(Option<Expr>),
    Break,
    Continue,
    For {
        var: Name,
        iter: Expr,
        body: Block,
    },
    While {
        cond: Expr,
        body: Block,
    },
    On(Handler),
    /// `assert cond` or `assert cond, note`.
    Assert {
        cond: Expr,
        note: Option<Expr>,
    },
    /// `assert stops(text) { }`.
    AssertStops {
        text: Expr,
        body: Block,
    },
}

#[derive(Clone, Debug)]
pub struct Expr {
    pub kind: ExprKind,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum StringPart {
    Lit(String),
    Expr(Expr),
}

#[derive(Clone, Debug)]
pub struct Arg {
    pub name: Option<Name>,
    pub value: Expr,
}

#[derive(Clone, Debug)]
pub enum ExprKind {
    Int(i64),
    Float(f64),
    Bool(bool),
    Null,
    Str(Vec<StringPart>),
    /// The type arguments are only present in `Stack<Int>()`.
    Ident(String, Vec<TypeRef>),
    SelfExpr,
    Super,
    Member {
        obj: Box<Expr>,
        name: Name,
        optional: bool,
    },
    Index(Box<Expr>, Box<Expr>),
    Call(Box<Expr>, Vec<Arg>),
    Neg(Box<Expr>),
    Not(Box<Expr>),
    Binary(&'static str, Box<Expr>, Box<Expr>),
    Range {
        lo: Box<Expr>,
        hi: Box<Expr>,
        inclusive: bool,
    },
    Coalesce(Box<Expr>, Box<Expr>),
    If {
        cond: Box<Cond>,
        then: Block,
        otherwise: Option<Box<Expr>>,
    },
    Match(Box<Expr>, Vec<MatchArm>),
    Block(Block),
    Closure(Vec<(Name, Option<TypeRef>)>, Box<Expr>),
    Array(Vec<Expr>),
    Map(Vec<(Expr, Expr)>),
    Try(Box<Expr>),
    Force(Box<Expr>),
    /// `obj as? Class`: the object when it is of that class, else `null`.
    Cast(Box<Expr>, TypeRef),
    Await(Box<Expr>),
    /// `background f(x)`: a call that runs as a job on another thread.
    Background(Box<Expr>),
    Else(Box<Expr>, Block),
}

#[derive(Clone, Debug)]
pub enum Cond {
    Expr(Expr),
    Let(Name, Expr),
}

#[derive(Clone, Debug)]
pub struct MatchArm {
    pub pattern: Pattern,
    pub body: Expr,
}

#[derive(Clone, Debug)]
pub struct Pattern {
    pub kind: PatternKind,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum PatternKind {
    Wildcard,
    Null,
    Int(i64),
    Float(f64),
    Bool(bool),
    Str(String),
    /// A dotted path with optional sub-patterns: a case, a Qt constant or a
    /// new binding, decided by the checker.
    Path(Vec<String>, Option<Vec<Pattern>>),
}

/// What `walk_block` visits.
pub enum Node<'a> {
    Expr(&'a Expr),
    /// Target of an assignment.
    Assign(&'a Expr),
    /// A block starts or ends.
    Open,
    Close,
    /// A `let` or `var`, after its initialiser.
    Declare(&'a str),
}

/// The member of the call that `x.findChild<T>(..)` is parsed into, which no
/// program can write.
pub const FIND_CHILD: &str = "findChild<>";

/// Calls `f` for every expression and assignment in a block, outermost first.
pub fn walk_block<'a>(block: &'a Block, f: &mut dyn FnMut(Node<'a>)) {
    f(Node::Open);
    for stmt in &block.stmts {
        match &stmt.kind {
            StmtKind::Let { name, init, .. } => {
                walk_expr(init, f);
                f(Node::Declare(&name.text));
            }
            StmtKind::Assign { target, value, .. } => {
                f(Node::Assign(target));
                walk_expr(target, f);
                walk_expr(value, f);
            }
            StmtKind::Expr(e) | StmtKind::Return(Some(e)) => walk_expr(e, f),
            StmtKind::Return(None) | StmtKind::Break | StmtKind::Continue => {}
            StmtKind::For { iter, body, .. } => {
                walk_expr(iter, f);
                walk_block(body, f);
            }
            StmtKind::While { cond, body } => {
                walk_expr(cond, f);
                walk_block(body, f);
            }
            StmtKind::Assert { cond, note } => {
                walk_expr(cond, f);
                if let Some(note) = note {
                    walk_expr(note, f);
                }
            }
            StmtKind::AssertStops { text, body } => {
                walk_expr(text, f);
                walk_block(body, f);
            }
            StmtKind::On(h) => {
                for e in h.sender.iter().chain(&h.context) {
                    walk_expr(e, f);
                }
                walk_block(&h.body, f);
            }
        }
    }
    f(Node::Close);
}

pub fn walk_expr<'a>(e: &'a Expr, f: &mut dyn FnMut(Node<'a>)) {
    f(Node::Expr(e));
    match &e.kind {
        ExprKind::Int(_)
        | ExprKind::Float(_)
        | ExprKind::Bool(_)
        | ExprKind::Null
        | ExprKind::Ident(..)
        | ExprKind::SelfExpr
        | ExprKind::Super => {}
        ExprKind::Str(parts) => {
            for part in parts {
                if let StringPart::Expr(e) = part {
                    walk_expr(e, f);
                }
            }
        }
        ExprKind::Member { obj, .. } => walk_expr(obj, f),
        ExprKind::Index(a, b) | ExprKind::Binary(_, a, b) | ExprKind::Coalesce(a, b) => {
            walk_expr(a, f);
            walk_expr(b, f);
        }
        ExprKind::Range { lo, hi, .. } => {
            walk_expr(lo, f);
            walk_expr(hi, f);
        }
        ExprKind::Call(callee, args) => {
            walk_expr(callee, f);
            for a in args {
                walk_expr(&a.value, f);
            }
        }
        ExprKind::Neg(e)
        | ExprKind::Not(e)
        | ExprKind::Try(e)
        | ExprKind::Force(e)
        | ExprKind::Cast(e, _)
        | ExprKind::Await(e)
        | ExprKind::Background(e) => {
            walk_expr(e, f);
        }
        ExprKind::Closure(_, body) => walk_expr(body, f),
        ExprKind::If { cond, then, otherwise } => {
            match &**cond {
                Cond::Expr(e) | Cond::Let(_, e) => walk_expr(e, f),
            }
            walk_block(then, f);
            if let Some(e) = otherwise {
                walk_expr(e, f);
            }
        }
        ExprKind::Match(e, arms) => {
            walk_expr(e, f);
            for arm in arms {
                walk_expr(&arm.body, f);
            }
        }
        ExprKind::Block(b) => walk_block(b, f),
        ExprKind::Array(items) => {
            for e in items {
                walk_expr(e, f);
            }
        }
        ExprKind::Map(entries) => {
            for (k, v) in entries {
                walk_expr(k, f);
                walk_expr(v, f);
            }
        }
        ExprKind::Else(e, block) => {
            walk_expr(e, f);
            walk_block(block, f);
        }
    }
}
