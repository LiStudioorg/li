//! 抽象语法树定义（M1 语言子集）。

#[derive(Clone, Debug)]
pub struct Program {
    pub items: Vec<Item>,
}

#[derive(Clone, Debug)]
pub enum Item {
    Fn(FnDecl),
    Struct(StructDecl),
    Use(UseDecl),
    Mod(ModDecl),
    /// 常量项：`const 名称 [: 类型] = 常量表达式;`（M2）
    Const(ConstDecl),
    /// 枚举项：`enum 名称 { 变体, ... }`（M2：tag 化为 i64 的最小路径）
    Enum(EnumDecl),
    /// 方法/关联函数块：`impl 类型 { fn ... }`（M2 最小子集）
    Impl(ImplDecl),
}

/// impl 块（M2）：target 为类型路径（如 `Point` 或 `模块::Point`）
#[derive(Clone, Debug)]
pub struct ImplDecl {
    pub target: Vec<String>,
    pub fns: Vec<FnDecl>,
    pub line: u32,
}

/// 方法接收者种类（M2：支持 `self` 按值与 `&self` 只读借用；`&mut self` 仅解析不开放）
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelfKind {
    Value,
    Ref,
    RefMut,
}

/// 枚举声明（M2）：变体可无负载，或带若干负载类型（负载扩展见 todo.md）
#[derive(Clone, Debug)]
pub struct EnumDecl {
    pub name: String,
    pub variants: Vec<EnumVariant>,
    pub is_pub: bool,
    pub line: u32,
}

#[derive(Clone, Debug)]
pub struct EnumVariant {
    pub name: String,
    pub payload: Vec<TypeExpr>,
    pub line: u32,
}

#[derive(Clone, Debug)]
pub struct ConstDecl {
    pub name: String,
    pub ty: Option<TypeExpr>,
    pub expr: Expr,
    pub is_pub: bool,
    pub line: u32,
}

/// 属性：`#[test]` 或 `#[cfg(target_os = "macos")]`
#[derive(Clone, Debug)]
pub struct Attr {
    pub name: String,
    pub args: Vec<(String, String)>,
}

#[derive(Clone, Debug)]
pub struct FnDecl {
    pub name: String,
    /// 若为 impl 内的方法，记录 `self` 接收者种类（params 不含 self，由语义分析补为第 0 个参数）
    pub self_kind: Option<SelfKind>,
    pub params: Vec<Param>,
    pub ret: Option<TypeExpr>,
    pub body: Block,
    pub attrs: Vec<Attr>,
    pub is_pub: bool,
    pub is_unsafe: bool,
    pub line: u32,
}

#[derive(Clone, Debug)]
pub struct Param {
    pub name: String,
    pub ty: TypeExpr,
}

#[derive(Clone, Debug)]
pub struct StructDecl {
    pub name: String,
    pub fields: Vec<(String, TypeExpr)>,
    pub is_pub: bool,
    pub line: u32,
}

#[derive(Clone, Debug)]
pub struct UseDecl {
    pub path: Vec<String>,
    pub line: u32,
}

#[derive(Clone, Debug)]
pub struct ModDecl {
    pub name: String,
    pub line: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub enum TypeExpr {
    Named(Vec<String>),
    Array(Box<TypeExpr>),
    Ref(Box<TypeExpr>),
    /// 可变借用类型 `&mut T`（M2）
    RefMut(Box<TypeExpr>),
    Unit,
}

#[derive(Clone, Debug)]
pub struct Block {
    pub stmts: Vec<Stmt>,
    pub tail: Option<Box<Expr>>,
    pub line: u32,
}

#[derive(Clone, Debug)]
pub enum Stmt {
    Let {
        name: String,
        mutable: bool,
        ty: Option<TypeExpr>,
        init: Expr,
        line: u32,
    },
    Assign {
        target: Expr,
        op: AssignOp,
        value: Expr,
        line: u32,
    },
    /// `for 变量 in 可迭代对象 { ... }`（数组或整数区间 `a..b`）
    For {
        var: String,
        iterable: Expr,
        body: Block,
        line: u32,
    },
    ExprStmt(Expr),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AssignOp {
    Set,
    Add,
    Sub,
    Mul,
    Div,
    Rem,
}

#[derive(Clone, Debug)]
pub struct Expr {
    pub kind: ExprKind,
    pub line: u32,
}

#[derive(Clone, Debug)]
pub enum ExprKind {
    Int(i64),
    Float(f64, String),
    Str(String),
    Bool(bool),
    Ident(String),
    Path(Vec<String>),
    Unary(UnOp, Box<Expr>),
    Binary(BinOp, Box<Expr>, Box<Expr>),
    Cast(Box<Expr>, TypeExpr),
    Call { callee: Vec<String>, args: Vec<Expr> },
    MethodCall { recv: Box<Expr>, name: String, args: Vec<Expr> },
    Index(Box<Expr>, Box<Expr>),
    Field(Box<Expr>, String),
    ArrayLit(Vec<Expr>),
    StructLit { path: Vec<String>, fields: Vec<(String, Expr)> },
    Block(Block),
    If { cond: Box<Expr>, then_branch: Block, else_branch: Option<Box<Expr>> },
    While { cond: Box<Expr>, body: Block },
    Loop { body: Block },
    Break,
    Continue,
    Return(Option<Box<Expr>>),
    Unsafe { id: Option<String>, reason: Option<String>, invariant: Option<String>, body: Block },
    Ref(Box<Expr>),
    /// 可变借用 `&mut expr`（M2：仅允许借用 let mut 局部变量）
    RefMut(Box<Expr>),
    /// 解引用 `*expr`（M2：用于读取 &i64/&f64/&bool/&str）
    Deref(Box<Expr>),
    /// 整数区间 `a..b`（仅用于 for 循环的迭代对象）
    Range(Box<Expr>, Box<Expr>),
    /// 模式匹配 `match 表达式 { 模式 => 结果, ... }`（M2：降级为 if/else 比较链）
    Match { scrutinee: Box<Expr>, arms: Vec<MatchArm> },
}

/// match 分支：一个分支可用 `|` 列出多个模式（多个模式时不得含绑定）
#[derive(Clone, Debug)]
pub struct MatchArm {
    pub pats: Vec<Pattern>,
    pub body: Expr,
    pub line: u32,
}

/// match 模式
#[derive(Clone, Debug)]
pub enum Pattern {
    /// 通配 `_`
    Wildcard,
    /// 变量绑定 `name`（总匹配，绑定一个与 scrutinee 同类型的不可变局部变量）
    Binding(String),
    /// 字面量模式：整数/负数/布尔/字符串
    Lit(PatLit),
    /// 枚举变体模式 `枚举::变体`（M2 仅支持无负载变体；`subs` 为负载子模式，留给后续扩展）
    Variant { path: Vec<String>, subs: Vec<Pattern> },
}

#[derive(Clone, Debug, PartialEq)]
pub enum PatLit {
    Int(i64),
    Bool(bool),
    Str(String),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum UnOp {
    Neg,
    Not,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
    BitAnd,
    BitOr,
    BitXor,
    Shl,
    Shr,
}

impl Expr {
    pub fn new(kind: ExprKind, line: u32) -> Expr {
        Expr { kind, line }
    }
}