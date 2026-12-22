use crate::types::Ty;

#[derive(Clone, Debug)]
pub struct Span {
    pub line: usize,
    pub col: usize,
    pub start: usize,
    pub end: usize,
}

impl Span {
    pub fn new(line: usize, col: usize, start: usize, end: usize) -> Span {
        Span { line, col, start, end }
    }
    pub fn point(line: usize, col: usize, offset: usize) -> Span {
        Span {
            line,
            col,
            start: offset,
            end: offset + 1,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Attr {
    pub name: String,
    pub args: Vec<AttrArg>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct AttrArg {
    pub name: Option<String>,
    pub value: String,
}

#[derive(Clone, Debug, PartialEq)]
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
    Named { name: String, args: Vec<TypeRef> },
    List(Box<TypeRef>),
    Map(Box<TypeRef>, Box<TypeRef>),
    Set(Box<TypeRef>),
    Optional(Box<TypeRef>),
    Result(Box<TypeRef>, Box<TypeRef>),
}

impl TypeRef {
    pub fn named(name: &str, span: Span) -> TypeRef {
        TypeRef {
            kind: RefKind::Plain,
            base: TypeBase::Named {
                name: name.to_string(),
                args: Vec::new(),
            },
            span,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Program {
    pub imports: Vec<String>,
    pub items: Vec<Item>,
}

#[derive(Clone, Debug)]
pub enum Item {
    Fn(FnDecl),
    Struct(StructDecl),
    Enum(EnumDecl),
    Object(ObjectDecl),
}

#[derive(Clone, Debug)]
pub struct FnDecl {
    pub name: String,
    pub is_async: bool,
    pub is_override: bool,
    pub is_slot: bool,
    pub attrs: Vec<Attr>,
    pub params: Vec<Param>,
    pub ret: Option<TypeRef>,
    pub body: Option<Block>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct Param {
    pub attrs: Vec<Attr>,
    pub name: String,
    pub ty: TypeRef,
    pub default: Option<Expr>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct StructDecl {
    pub name: String,
    pub attrs: Vec<Attr>,
    pub is_extern: bool,
    pub type_params: Vec<String>,
    pub fields: Vec<FieldDecl>,
    pub methods: Vec<FnDecl>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct FieldDecl {
    pub attrs: Vec<Attr>,
    pub kind: RefKind,
    pub mutable: bool,
    pub name: String,
    pub ty: TypeRef,
    pub default: Option<Expr>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct EnumDecl {
    pub name: String,
    pub attrs: Vec<Attr>,
    pub is_extern: bool,
    pub cases: Vec<EnumCase>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct EnumCase {
    pub name: String,
    pub fields: Vec<(String, TypeRef)>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct ObjectDecl {
    pub name: String,
    pub attrs: Vec<Attr>,
    pub is_extern: bool,
    pub type_params: Vec<String>,
    pub base: Option<String>,
    pub members: Vec<ObjectMember>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum ObjectMember {
    Prop {
        name: String,
        ty: TypeRef,
        default: Option<Expr>,
        attrs: Vec<Attr>,
        span: Span,
    },
    Field {
        name: String,
        ty: TypeRef,
        default: Option<Expr>,
        kind: RefKind,
        attrs: Vec<Attr>,
        span: Span,
    },
    Method(FnDecl),
    Signal {
        name: String,
        params: Vec<Param>,
        span: Span,
    },
    Init {
        params: Vec<Param>,
        body: Block,
        span: Span,
    },
    Deinit {
        body: Block,
        span: Span,
    },
    On {
        target: Vec<String>,
        args: Option<Vec<String>>,
        context: Option<Expr>,
        body: Block,
        span: Span,
    },
    Tree {
        children: Vec<TreeChild>,
        span: Span,
    },
}

#[derive(Clone, Debug)]
pub struct TreeChild {
    pub ty: String,
    pub name: Option<String>,
    pub entries: Vec<TreeEntry>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum TreeEntry {
    Binding {
        prop: String,
        expr: Expr,
        span: Span,
    },
    Handler {
        target: Vec<String>,
        args: Option<Vec<String>>,
        body: Block,
        span: Span,
    },
    Child(TreeChild),
}

#[derive(Clone, Debug)]
pub struct Block {
    pub stmts: Vec<Stmt>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum Stmt {
    Let {
        mutable: bool,
        name: String,
        ty: Option<TypeRef>,
        init: Expr,
        span: Span,
    },
    Expr {
        expr: Expr,
        span: Span,
    },
    Return {
        value: Option<Expr>,
        span: Span,
    },
    Break(Span),
    Continue(Span),
    For {
        var: String,
        iter: Expr,
        body: Block,
        span: Span,
    },
    While {
        cond: Expr,
        body: Block,
        span: Span,
    },
    On {
        target: Vec<String>,
        args: Option<Vec<String>>,
        context: Option<Expr>,
        body: Block,
        span: Span,
    },
}

#[derive(Clone, Debug)]
pub struct Expr {
    pub kind: ExprKind,
    pub span: Span,
    pub ty: Ty,
}

impl Expr {
    pub fn new(kind: ExprKind, span: Span) -> Expr {
        Expr {
            kind,
            span,
            ty: Ty::Unknown,
        }
    }
}

#[derive(Clone, Debug)]
pub enum StringPart {
    Lit(String),
    Expr(Expr),
}

#[derive(Clone, Debug)]
pub struct CallArg {
    pub name: Option<String>,
    pub value: Expr,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum ExprKind {
    IntLit(i64),
    FloatLit(f64),
    BoolLit(bool),
    Null,
    StringLit(Vec<StringPart>),
    Ident(String),
    SelfExpr,
    Member {
        obj: Box<Expr>,
        name: String,
        optional: bool,
    },
    Index {
        obj: Box<Expr>,
        idx: Box<Expr>,
    },
    Call {
        callee: Box<Expr>,
        args: Vec<CallArg>,
    },
    Unary {
        op: String,
        expr: Box<Expr>,
    },
    Binary {
        op: String,
        lhs: Box<Expr>,
        rhs: Box<Expr>,
    },
    Range {
        lhs: Box<Expr>,
        rhs: Box<Expr>,
        inclusive: bool,
    },
    Coalesce {
        lhs: Box<Expr>,
        rhs: Box<Expr>,
    },
    If {
        cond: Box<Expr>,
        then_block: Block,
        else_expr: Option<Box<Expr>>,
    },
    IfLet {
        name: String,
        expr: Box<Expr>,
        then_block: Block,
        else_expr: Option<Box<Expr>>,
    },
    Match {
        scrutinee: Box<Expr>,
        arms: Vec<MatchArm>,
    },
    Block(Block),
    Closure {
        params: Vec<ClosureParam>,
        body: Box<Expr>,
    },
    Array(Vec<Expr>),
    MapLit(Vec<(Expr, Expr)>),
    Assign {
        target: Box<Expr>,
        op: String,
        value: Box<Expr>,
    },
    Try(Box<Expr>),
    Force(Box<Expr>),
    Await(Box<Expr>),
    Else {
        expr: Box<Expr>,
        fallback: Block,
    },
}

#[derive(Clone, Debug)]
pub struct ClosureParam {
    pub name: String,
    pub ty: Option<TypeRef>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct MatchArm {
    pub pattern: Pattern,
    pub body: Expr,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct Pattern {
    pub kind: PatternKind,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum PatternKind {
    Wildcard,
    Literal(LiteralPat),
    Name(Vec<String>),
    Variant { path: Vec<String>, args: Vec<PatternArg> },
}

#[derive(Clone, Debug)]
pub enum LiteralPat {
    Int(i64),
    Float(f64),
    Bool(bool),
    String(String),
    Null,
}

#[derive(Clone, Debug)]
pub struct PatternArg {
    pub field: Option<String>,
    pub pattern: Pattern,
}
