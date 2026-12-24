//! The syntax tree the parser produces. Every node that can be the subject of an error carries the
//! index of its first token.

#[derive(Debug, Clone)]
pub(crate) enum AttrArg {
    Ident(String),
    Int(u64),
}

#[derive(Debug, Clone)]
pub(crate) struct Attr {
    pub name: String,
    pub args: Vec<AttrArg>,
    pub tok: usize,
}

#[derive(Debug, Clone)]
pub(crate) enum ArrayLen {
    Lit(u32),
    Named(String),
}

#[derive(Debug, Clone)]
pub(crate) enum TypeExpr {
    Named(String, usize),
    Array(Box<TypeExpr>, ArrayLen, usize),
    RuntimeArray(Box<TypeExpr>, usize),
}

#[derive(Debug, Clone)]
pub(crate) struct FieldDef {
    pub attrs: Vec<Attr>,
    pub name: String,
    pub ty: TypeExpr,
    pub tok: usize,
}

#[derive(Debug, Clone)]
pub(crate) struct StructDef {
    pub public: bool,
    pub name: String,
    pub fields: Vec<FieldDef>,
    pub tok: usize,
}

#[derive(Debug, Clone)]
pub(crate) struct StaticDef {
    pub attrs: Vec<Attr>,
    pub name: String,
    pub ty: TypeExpr,
    pub tok: usize,
}

#[derive(Debug, Clone)]
pub(crate) struct ConstDef {
    pub name: String,
    pub ty: TypeExpr,
    pub value: Expr,
}

#[derive(Debug, Clone)]
pub(crate) struct Param {
    pub attrs: Vec<Attr>,
    pub name: String,
    pub ty: TypeExpr,
    pub tok: usize,
}

#[derive(Debug, Clone)]
pub(crate) struct FnDef {
    pub attrs: Vec<Attr>,
    pub name: String,
    pub params: Vec<Param>,
    pub ret: Option<TypeExpr>,
    pub body: Block,
    pub tok: usize,
}

#[derive(Debug, Clone)]
pub(crate) enum Item {
    Struct(StructDef),
    Static(StaticDef),
    Const(ConstDef),
    Fn(FnDef),
}

#[derive(Debug, Clone)]
pub(crate) struct Module {
    pub public: bool,
    pub name: String,
    pub items: Vec<Item>,
}

#[derive(Debug, Clone)]
pub(crate) struct Block {
    pub stmts: Vec<Stmt>,
    pub tail: Option<Box<Expr>>,
    pub tok: usize,
}

#[derive(Debug, Clone)]
pub(crate) enum Stmt {
    Let {
        name: String,
        mutable: bool,
        ty: Option<TypeExpr>,
        value: Expr,
        tok: usize,
    },
    Assign {
        target: Expr,
        op: Option<BinOp>,
        value: Expr,
        tok: usize,
    },
    Expr(Expr),
    While {
        cond: Expr,
        body: Block,
    },
    Loop(Block),
    For {
        var: String,
        from: Expr,
        to: Expr,
        inclusive: bool,
        body: Block,
        tok: usize,
    },
    Break(usize),
    Continue(usize),
    Return(Option<Expr>, usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    BitAnd,
    BitOr,
    BitXor,
    Shl,
    Shr,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UnOp {
    Neg,
    Not,
}

#[derive(Debug, Clone)]
pub(crate) struct Expr {
    pub kind: ExprKind,
    pub tok: usize,
}

#[derive(Debug, Clone)]
pub(crate) enum ExprKind {
    Int(u64, Option<String>),
    Float(f64),
    Bool(bool),
    Ident(String),
    Unary(UnOp, Box<Expr>),
    Binary(BinOp, Box<Expr>, Box<Expr>),
    Call(String, Vec<Expr>),
    Field(Box<Expr>, String),
    Index(Box<Expr>, Box<Expr>),
    StructLit(String, Vec<(String, Expr)>),
    Cast(Box<Expr>, TypeExpr),
    If(Box<Expr>, Block, Option<Box<Expr>>),
    Block(Block),
}
