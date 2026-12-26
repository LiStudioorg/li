//! AST 定义。
//!
//! M2 在保留 M1 公开 AST 形状（`Program`、`Item::Func`、`FuncDecl`、
//! `Block`、`Stmt::Let/Const/Expr`、`Expr` 既有变体与字段）的基础上扩展：
//! 结构体、枚举、实现、常量/静态、属性与条件编译、匹配模式、赋值语句、
//! 字段/方法/元组/结构体/枚举构造以及复杂类型表达式。

use li_lexer::Span;

/// 一个完整的源文件。
#[derive(Debug, Clone, PartialEq)]
pub struct Program {
    /// 顶层项列表。
    pub items: Vec<Item>,
    /// 整个源码文件的区间。
    pub span: Span,
}

/// 属性取值。
#[derive(Debug, Clone, PartialEq)]
pub enum AttrValue {
    /// 无参数标志属性，如 `#[有序]`、`#[恐慌处理器]`。
    Flag,
    /// `名字 = "字符串"`，如 `#[目标系统 = "linux"]`、`#[特性 = "foo"]`。
    Str(String),
    /// `#[条件(...)]` 的条件表达式。
    Cond(CondExpr),
    /// 其它括号参数原文，如 `#[repr(C)]` 解析为 `Raw(["C"])`。
    Raw(Vec<String>),
}

/// 条件编译条件表达式。
#[derive(Debug, Clone, PartialEq)]
pub enum CondExpr {
    /// 谓词：`目标系统 = "linux"`、`目标架构 = "x86_64"`、`目标格式 = "elf"`、`特性 = "foo"`。
    Predicate {
        /// 谓词名。
        name: String,
        /// 比较值。
        value: String,
        /// 区间。
        span: Span,
    },
    /// 逻辑与 `且` / `and`。
    And(Box<CondExpr>, Box<CondExpr>),
    /// 逻辑或 `或` / `or`。
    Or(Box<CondExpr>, Box<CondExpr>),
    /// 逻辑非 `非` / `not`。
    Not(Box<CondExpr>),
}

/// 顶层项或字段上的属性：`#[名字]` / `#[名字 = "值"]` / `#[名字(...)]`。
#[derive(Debug, Clone, PartialEq)]
pub struct Attribute {
    /// 属性名，如 `有序`、`repr`、`条件`、`目标系统`、`特性`、`测试`、`导出`、`恐慌处理器`。
    pub name: String,
    /// 属性取值。
    pub value: AttrValue,
    /// 区间。
    pub span: Span,
}

/// 顶层项。
#[derive(Debug, Clone, PartialEq)]
pub enum Item {
    /// 函数声明（M1 唯一支持的顶层项）。
    Func(FuncDecl),
    /// 结构体声明。
    Struct(StructDecl),
    /// 枚举声明。
    Enum(EnumDecl),
    /// 实现块（固有方法或内建 trait `复制`/`克隆`/`析构`）。
    Impl(ImplDecl),
    /// 顶层常量：`常量 名字 : 类型 = 常量表达式;`
    Const(ConstDecl),
    /// 顶层静态项：`静态 名字 : 类型 = 常量表达式;`
    Static(StaticDecl),
    /// 模块声明/内联模块。
    Mod(ModDecl),
    /// 使用声明：`使用 路径::名字;`
    Use(UseDecl),
    /// 接口声明（M2 解析后给出 `Mx 支持` 诊断）。
    Trait(TraitDecl),
}

/// 泛型参数声明：`T` 或 `T: 显示 + 比较`。
#[derive(Debug, Clone, PartialEq)]
pub struct GenericParam {
    /// 参数名。
    pub name: String,
    /// 内建接口约束名列表（显示/比较/哈希/默认/复制/克隆/析构）。
    pub bounds: Vec<String>,
    /// 区间。
    pub span: Span,
}

/// 函数声明：`函数 名字 [<T: 约束>] ( 参数列表 ) [ -> 返回类型 ] { 块 }`。
#[derive(Debug, Clone, PartialEq)]
pub struct FuncDecl {
    /// 泛型参数列表（M3）。
    pub generics: Vec<GenericParam>,
    /// 函数名。
    pub name: String,
    /// 参数列表。
    pub params: Vec<Param>,
    /// 返回类型；省略时为 `None`。
    pub ret_type: Option<TypeExpr>,
    /// 函数体块。
    pub body: Block,
    /// 从 `函数` 关键字到函数体右花括号的区间。
    pub span: Span,
    /// 是否带 `公开`/`pub`。
    pub is_pub: bool,
    /// 属性列表。
    pub attrs: Vec<Attribute>,
}

/// 函数参数：`名字 : 类型`，方法接收者写作 `self` / `&self` / `&可变 self` / `引用 self`。
#[derive(Debug, Clone, PartialEq)]
pub struct Param {
    /// 参数名（接收者为 `self`）。
    pub name: String,
    /// 参数类型。
    pub ty: TypeExpr,
    /// 从参数名到类型结束的区间。
    pub span: Span,
}

/// 类型表达式的结构形式。
#[derive(Debug, Clone, PartialEq)]
pub enum TypeForm {
    /// 命名类型路径（基础类型、结构体、枚举）。
    Named,
    /// 引用类型：`&T`、`&可变 T`、`引用<T>`、`可变引用<T>`。
    Ref {
        /// 被引用类型。
        inner: Box<TypeExpr>,
        /// 是否可变引用。
        mutable: bool,
    },
    /// 元组类型：`(T1, T2, ...)`；空元组 `()` 为单元类型。
    Tuple(Vec<TypeExpr>),
    /// 切片类型：`切片<T>`（不可变）或 `可变切片<T>`。
    Slice {
        /// 元素类型。
        inner: Box<TypeExpr>,
        /// 是否可变切片。
        mutable: bool,
    },
}

/// 类型表达式。
///
/// `path` 保留 M1 的命名路径表示；复杂类型（引用/元组/切片）由 `form` 表示。
#[derive(Debug, Clone, PartialEq)]
pub struct TypeExpr {
    /// 路径段，例如 `["整数"]` 或 `["核心", "整数"]`。
    pub path: Vec<String>,
    /// 泛型实参（M3；`列表<整数>` 的 `[整数]`）。
    pub generic_args: Vec<TypeExpr>,
    /// 结构形式（M2 新增）。
    pub form: TypeForm,
    /// 类型表达式的源码区间。
    pub span: Span,
}

/// 代码块：`{ 语句* 尾表达式? }`。
#[derive(Debug, Clone, PartialEq)]
pub struct Block {
    /// 以分号结尾的普通语句。
    pub stmts: Vec<Stmt>,
    /// 块末尾不带分号的尾表达式。
    ///
    /// Rust 需要为递归类型提供间接层，因此这里用 `Box<Expr>`；
    /// 语义上仍对应规格中的 `tail: Option<Expr>`。
    pub tail: Option<Box<Expr>>,
    /// 从 `{` 到 `}` 的区间。
    pub span: Span,
}

/// 赋值运算符（含复合赋值）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssignOp {
    /// `=`
    Assign,
    /// `+=`（检查溢出）
    Add,
    /// `-=`
    Sub,
    /// `*=`
    Mul,
    /// `/=`
    Div,
    /// `%=`
    Rem,
}

/// 块内的普通语句（均以分号结尾）。
#[derive(Debug, Clone, PartialEq)]
pub enum Stmt {
    /// 变量定义：`[可变] 定义 名字 [ : 类型 ] = 表达式 ;`
    Let {
        /// 变量名。
        name: String,
        /// 是否显式声明为 `可变`（可变借用/可变接收者需要）。
        mutable: bool,
        /// 可选的类型标注。
        ty: Option<TypeExpr>,
        /// 初始化表达式。
        init: Expr,
        /// 整条语句的区间（含分号）。
        span: Span,
    },
    /// 常量定义：`常量 名字 : 类型 = 表达式 ;`
    Const {
        /// 常量名。
        name: String,
        /// 必填的类型标注。
        ty: TypeExpr,
        /// 初始化表达式。
        init: Expr,
        /// 整条语句的区间（含分号）。
        span: Span,
    },
    /// 赋值语句：`左值 = 右值;`（含 `+=` 等复合赋值）。
    Assign {
        /// 左值表达式（变量、字段、解引用）。
        target: Expr,
        /// 赋值运算符。
        op: AssignOp,
        /// 右值表达式。
        value: Expr,
        /// 区间。
        span: Span,
    },
    /// 带分号的表达式语句。
    Expr(Expr),
}

/// 一元前缀运算符。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnaryOp {
    /// 负号 `-`
    Neg,
    /// 逻辑非 `非` / `not`
    Not,
    /// 引用前缀 `&`
    Ref,
    /// 可变引用前缀 `&可变` / `&mut`
    MutRef,
    /// 解引用前缀 `*`
    Deref,
}

/// 二元运算符。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryOp {
    /// 逻辑或 `或者` / `or`
    Or,
    /// 逻辑与 `并且` / `and`
    And,
    /// 相等 `==`
    Eq,
    /// 不等 `!=`
    Ne,
    /// 小于 `<`
    Lt,
    /// 大于 `>`
    Gt,
    /// 小于等于 `<=`
    Le,
    /// 大于等于 `>=`
    Ge,
    /// 按位或 `|`
    BitOr,
    /// 按位异或 `^`
    BitXor,
    /// 按位与 `&`
    BitAnd,
    /// 左移 `<<`
    Shl,
    /// 右移 `>>`
    Shr,
    /// 放宽溢出的左移 `<<%`
    ShlPercent,
    /// 加法 `+`
    Add,
    /// 减法 `-`
    Sub,
    /// 放宽溢出的加法 `+%`
    AddPercent,
    /// 饱和加法 `+|`
    AddPipe,
    /// 放宽溢出的减法 `-%`
    SubPercent,
    /// 饱和减法 `-|`
    SubPipe,
    /// 乘法 `*`
    Mul,
    /// 除法 `/`
    Div,
    /// 取模 `%`
    Rem,
    /// 放宽溢出的乘法 `*%`
    MulPercent,
    /// 饱和乘法 `*|`
    MulPipe,
}

/// 结构体字面量字段初始化。
#[derive(Debug, Clone, PartialEq)]
pub struct FieldInit {
    /// 字段名。
    pub name: String,
    /// 字段值表达式。
    pub value: Expr,
    /// 区间。
    pub span: Span,
}

/// 匹配分支。
#[derive(Debug, Clone, PartialEq)]
pub struct MatchArm {
    /// 模式。
    pub pattern: Pattern,
    /// 分支体（表达式或块）。
    pub body: Expr,
    /// 区间。
    pub span: Span,
}

/// 模式。
#[derive(Debug, Clone, PartialEq)]
pub enum Pattern {
    /// 通配符 `_`。
    Wild,
    /// 标识符绑定。
    Ident(String),
    /// 字面量模式。
    Literal(LiteralPattern),
    /// 路径模式：`枚举::变体` 或 `枚举::变体(...)` 或 `枚举::变体{...}`。
    Variant {
        /// 枚举名（单段路径）或路径最后两段；`segments` 长度 >= 2。
        segments: Vec<String>,
        /// 载荷字段模式。
        fields: PatternFields,
        /// 区间。
        span: Span,
    },
    /// 仅由 `名字::` 前缀构成的路径模式（解析阶段由 `segments` 区分）。
    Struct {
        /// 结构体名（可能带模块前缀，最后一段为类型名）。
        name: String,
        /// 字段模式列表。
        fields: Vec<(String, Pattern)>,
        /// 区间。
        span: Span,
    },
    /// 元组模式 `(a, b)`。
    Tuple(Vec<Pattern>, Span),
    /// 或模式 `p1 | p2`。
    Or(Vec<Pattern>, Span),
    /// 引用模式 `&pat` / `&可变 pat`。
    Ref {
        /// 子模式。
        inner: Box<Pattern>,
        /// 是否可变引用。
        mutable: bool,
        /// 区间。
        span: Span,
    },
}

/// 变体/路径模式载荷。
#[derive(Debug, Clone, PartialEq)]
pub enum PatternFields {
    /// 无载荷：`枚举::变体`。
    Unit,
    /// 元组载荷：`枚举::变体(p1, p2)`。
    Tuple(Vec<Pattern>),
    /// 结构载荷：`枚举::变体 { 字段: pat }`。
    Struct(Vec<(String, Pattern)>),
}

/// 字面量模式。
#[derive(Debug, Clone, PartialEq)]
pub enum LiteralPattern {
    /// 整数（可带负号）。
    Int(i64),
    /// 浮点（可带负号）。
    Float(f64),
    /// 布尔。
    Bool(bool),
    /// 字符。
    Char(char),
    /// 字符串。
    String(String),
    /// 空。
    Null,
}

/// 表达式。
#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    /// 整数字面量。
    IntLit(i64),
    /// 浮点字面量。
    FloatLit(f64),
    /// 字符串字面量。
    StringLit(String),
    /// 字符字面量。
    CharLit(char),
    /// 布尔字面量（`真`/`假`、`true`/`false`）。
    BoolLit(bool),
    /// 空字面量（`空`/`null`）。
    Null,
    /// 标识符。
    Ident(String),
    /// 路径表达式：`名字::名字...`（关联函数、枚举单元变体等）。
    Path {
        /// 路径段。
        segments: Vec<String>,
        /// 区间。
        span: Span,
    },
    /// 一元前缀表达式。
    Unary {
        /// 运算符。
        op: UnaryOp,
        /// 操作数。
        expr: Box<Expr>,
        /// 区间。
        span: Span,
    },
    /// 二元表达式。
    Binary {
        /// 运算符。
        op: BinaryOp,
        /// 左操作数。
        lhs: Box<Expr>,
        /// 右操作数。
        rhs: Box<Expr>,
        /// 区间。
        span: Span,
    },
    /// 函数调用：`表达式 ( 参数列表 )`
    Call {
        /// 被调用表达式。
        callee: Box<Expr>,
        /// 实参列表。
        args: Vec<Expr>,
        /// 区间。
        span: Span,
    },
    /// 方法调用：`接收者.方法(参数列表)`
    MethodCall {
        /// 接收者。
        receiver: Box<Expr>,
        /// 方法名。
        method: String,
        /// 实参列表。
        args: Vec<Expr>,
        /// 区间。
        span: Span,
    },
    /// 字段访问：`表达式.字段`
    Field {
        /// 基表达式。
        base: Box<Expr>,
        /// 字段名。
        field: String,
        /// 区间（字段名位置）。
        span: Span,
    },
    /// 元组字段访问：`表达式.0`
    TupleIndex {
        /// 基表达式。
        base: Box<Expr>,
        /// 字段下标。
        index: u32,
        /// 区间。
        span: Span,
    },
    /// 元组表达式：`(e1, e2, ...)`；`()` 表示空元组。
    Tuple {
        /// 元素表达式。
        elems: Vec<Expr>,
        /// 区间。
        span: Span,
    },
    /// 结构体字面量：`名字 { 字段: 表达式, ... }`
    StructLit {
        /// 结构体名。
        name: String,
        /// 字段初始化列表。
        fields: Vec<FieldInit>,
        /// 区间。
        span: Span,
    },
    /// 泛型路径表达式：`恒等::<整数>`、`列表<整数>::新建`、`列表::<整数>::新建`。
    Generic {
        /// 路径段（最后一段可能是关联函数/方法名）。
        segments: Vec<String>,
        /// 泛型实参。
        type_args: Vec<TypeExpr>,
        /// 区间。
        span: Span,
    },
    /// 宏命名实参：`名字 = 表达式`（仅宏调用参数列表内解析）。
    NamedArg {
        /// 参数名。
        name: String,
        /// 值表达式。
        value: Box<Expr>,
        /// 区间。
        span: Span,
    },
    /// 宏调用：`标识符 ! ( 参数列表 )`
    MacroCall {
        /// 宏名。
        name: String,
        /// 实参列表。
        args: Vec<Expr>,
        /// 区间。
        span: Span,
    },
    /// 括号表达式：`( 表达式 )`
    Paren {
        /// 括号内表达式。
        inner: Box<Expr>,
        /// 区间（含括号）。
        span: Span,
    },
    /// 块表达式：`{ ... }`
    Block(Block),
    /// 条件表达式：`如果 条件 块 [否则 ...]`
    If {
        /// 条件表达式。
        cond: Box<Expr>,
        /// 条件为真时执行的块。
        then_block: Block,
        /// `否则` 分支：另一条 `如果` 表达式或块表达式。
        else_branch: Option<Box<Expr>>,
        /// 区间。
        span: Span,
    },
    /// 当循环：`当 条件 块`
    While {
        /// 循环条件。
        cond: Box<Expr>,
        /// 循环体。
        body: Block,
        /// 区间。
        span: Span,
    },
    /// 对于循环：`对于 变量 在 表达式 块`
    For {
        /// 循环变量名。
        var: String,
        /// 被遍历表达式（M2 仅 `范围(start, end)`）。
        iter: Box<Expr>,
        /// 循环体。
        body: Block,
        /// 区间。
        span: Span,
    },
    /// 匹配表达式：`匹配 表达式 { 分支... }`
    Match {
        /// 被匹配表达式。
        scrutinee: Box<Expr>,
        /// 分支列表。
        arms: Vec<MatchArm>,
        /// 区间。
        span: Span,
    },
    /// 返回表达式：`返回 [表达式]`
    Return {
        /// 可选的返回值。
        value: Option<Box<Expr>>,
        /// 区间。
        span: Span,
    },
    /// 跳出表达式：`跳出 [表达式]`
    Break {
        /// 可选的跳出值。
        value: Option<Box<Expr>>,
        /// 区间。
        span: Span,
    },
    /// 继续表达式：`继续`
    Continue {
        /// 区间。
        span: Span,
    },
}

/// 结构体字段声明。
#[derive(Debug, Clone, PartialEq)]
pub struct FieldDecl {
    /// 字段名。
    pub name: String,
    /// 字段类型。
    pub ty: TypeExpr,
    /// 是否公开。
    pub is_pub: bool,
    /// 字段属性。
    pub attrs: Vec<Attribute>,
    /// 区间。
    pub span: Span,
}

/// 结构体声明。
#[derive(Debug, Clone, PartialEq)]
pub struct StructDecl {
    /// 名字。
    pub name: String,
    /// 泛型参数列表（M3）。
    pub generics: Vec<GenericParam>,
    /// 字段列表。
    pub fields: Vec<FieldDecl>,
    /// 是否公开。
    pub is_pub: bool,
    /// 属性。
    pub attrs: Vec<Attribute>,
    /// 区间。
    pub span: Span,
}

/// 枚举变体声明。
#[derive(Debug, Clone, PartialEq)]
pub struct VariantDecl {
    /// 变体名。
    pub name: String,
    /// 载荷字段。
    pub fields: Vec<FieldDecl>,
    /// 是否为元组变体。
    pub is_tuple: bool,
    /// 区间。
    pub span: Span,
}

/// 枚举声明。
#[derive(Debug, Clone, PartialEq)]
pub struct EnumDecl {
    /// 名字。
    pub name: String,
    /// 泛型参数列表（M3）。
    pub generics: Vec<GenericParam>,
    /// 变体列表。
    pub variants: Vec<VariantDecl>,
    /// 是否公开。
    pub is_pub: bool,
    /// 属性。
    pub attrs: Vec<Attribute>,
    /// 区间。
    pub span: Span,
}

/// 实现块。
#[derive(Debug, Clone, PartialEq)]
pub struct ImplDecl {
    /// 泛型参数列表（M3，如 `实现<T: 克隆> 克隆 对于 列表<T>`）。
    pub generics: Vec<GenericParam>,
    /// 实现的 trait 名（`Some("复制")`/`Some("克隆")`/`Some("析构")` 等）；固有实现为 None。
    pub trait_name: Option<String>,
    /// 目标类型名/类型表达式。
    pub target: TypeExpr,
    /// 方法列表。
    pub funcs: Vec<FuncDecl>,
    /// 是否公开。
    pub is_pub: bool,
    /// 属性。
    pub attrs: Vec<Attribute>,
    /// 区间。
    pub span: Span,
}

/// 顶层常量声明。
#[derive(Debug, Clone, PartialEq)]
pub struct ConstDecl {
    /// 名字。
    pub name: String,
    /// 类型。
    pub ty: TypeExpr,
    /// 初始化常量表达式。
    pub init: Expr,
    /// 是否公开。
    pub is_pub: bool,
    /// 属性。
    pub attrs: Vec<Attribute>,
    /// 区间。
    pub span: Span,
}

/// 顶层静态声明。
#[derive(Debug, Clone, PartialEq)]
pub struct StaticDecl {
    /// 名字。
    pub name: String,
    /// 类型。
    pub ty: TypeExpr,
    /// 初始化常量表达式。
    pub init: Expr,
    /// 是否 `可变`（M2 报 M7 支持）。
    pub mutable: bool,
    /// 是否公开。
    pub is_pub: bool,
    /// 属性。
    pub attrs: Vec<Attribute>,
    /// 区间。
    pub span: Span,
}

/// 模块声明。
#[derive(Debug, Clone, PartialEq)]
pub struct ModDecl {
    /// 模块名。
    pub name: String,
    /// 内联模块的顶层项（`模块 名字;` 为空）。
    pub items: Vec<Item>,
    /// 区间。
    pub span: Span,
}

/// 使用声明。
#[derive(Debug, Clone, PartialEq)]
pub struct UseDecl {
    /// 路径段。
    pub path: Vec<String>,
    /// 区间。
    pub span: Span,
}

/// 接口声明（M2 只解析，类型检查报 `Mx 支持`）。
#[derive(Debug, Clone, PartialEq)]
pub struct TraitDecl {
    /// 名字。
    pub name: String,
    /// 区间。
    pub span: Span,
}
