//! # li-hir
//!
//! “李 / li”语言 M2 的高层类型化 IR（HIR）。
//!
//! 类型检查器把公开 AST 转换为这里的类型化结构：包含完整基础类型、结构体、
//! 枚举、元组、引用与全局静态项；同时保留 M1 的 `Borrow`、`Move`、
//! `Declare` 等节点，确保既有借用检查测试无需修改语义。

use li_lexer::Span;

/// 类型。
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Ty {
    /// 64 位有符号整数（`整数` / `int` / `i64`）。
    I64,
    /// 64 位 IEEE-754 浮点数（`浮点` / `float` / `f64`）。
    F64,
    /// 布尔值（`布尔` / `bool`）。
    Bool,
    /// Unicode 标量字符（`字符` / `char`，存储为 u32）。
    Char,
    /// 空类型（`空` / `void` / `null`）。
    Void,
    /// 静态字符串切片 / 字符串字面量（`字符串切片`，Copy，无堆分配）。
    String,
    /// 堆字符串占位（M3 使用；M2 前端不会生成）。
    OwnedString,
    /// Never 类型（`返回`/`跳出`/`继续`/`恐慌!` 等发散表达式）。
    Never,
    /// 引用：`引用<T>` / `&T`（第二字段 `true` 表示可变引用）。
    Ref(Box<Ty>, bool),
    /// 具名结构体类型。
    Struct(String),
    /// 具名枚举类型。
    Enum(String),
    /// 元组类型。
    Tuple(Vec<Ty>),
    /// 切片：`切片<T>` 不可变（Copy），`&mut [T]` 风格的可变切片（第二字段 false/true）。
    Slice(Box<Ty>, bool),
}

impl Ty {
    /// 中文类型名。
    pub fn name_zh(&self) -> String {
        match self {
            Ty::I64 => "整数".to_string(),
            Ty::F64 => "浮点".to_string(),
            Ty::Bool => "布尔".to_string(),
            Ty::Char => "字符".to_string(),
            Ty::Void => "空".to_string(),
            Ty::String => "字符串切片".to_string(),
            Ty::OwnedString => "堆字符串".to_string(),
            Ty::Never => "永不返回".to_string(),
            Ty::Ref(inner, false) => format!("引用<{}>", inner.name_zh()),
            Ty::Ref(inner, true) => format!("可变引用<{}>", inner.name_zh()),
            Ty::Struct(name) | Ty::Enum(name) => name.clone(),
            Ty::Tuple(elems) => {
                let names = elems.iter().map(Ty::name_zh).collect::<Vec<_>>().join(", ");
                format!("({names})")
            }
            Ty::Slice(inner, false) => format!("切片<{}>", inner.name_zh()),
            Ty::Slice(inner, true) => format!("可变切片<{}>", inner.name_zh()),
        }
    }

    /// 英文类型名。
    pub fn name_en(&self) -> String {
        match self {
            Ty::I64 => "integer".to_string(),
            Ty::F64 => "float".to_string(),
            Ty::Bool => "bool".to_string(),
            Ty::Char => "char".to_string(),
            Ty::Void => "void".to_string(),
            Ty::String => "string slice".to_string(),
            Ty::OwnedString => "owned string".to_string(),
            Ty::Never => "never".to_string(),
            Ty::Ref(inner, false) => format!("reference<{}>", inner.name_en()),
            Ty::Ref(inner, true) => format!("mutable reference<{}>", inner.name_en()),
            Ty::Struct(name) | Ty::Enum(name) => name.clone(),
            Ty::Tuple(elems) => {
                let names = elems.iter().map(Ty::name_en).collect::<Vec<_>>().join(", ");
                format!("({names})")
            }
            Ty::Slice(inner, false) => format!("slice<{}>", inner.name_en()),
            Ty::Slice(inner, true) => format!("mutable slice<{}>", inner.name_en()),
        }
    }

    /// 内建 Copy 规则（不查询结构体/枚举的 `实现 复制` 标记）。
    ///
    /// 基础标量、静态字符串切片、不可变引用与不可变切片为 Copy；
    /// 可变引用、可变切片与具名结构体/枚举默认不是 Copy（结构体/枚举需显式
    /// 实现 `复制`，由类型检查器与借用检查器通过 [`HirProgram`] 元数据判断）。
    pub fn is_copy_builtin(&self) -> bool {
        match self {
            Ty::I64 | Ty::F64 | Ty::Bool | Ty::Char | Ty::String => true,
            Ty::Ref(_, false) => true,
            Ty::Ref(_, true) => false,
            Ty::Slice(_, false) => true,
            Ty::Slice(_, true) => false,
            Ty::Tuple(elems) => elems.iter().all(Ty::is_copy_builtin),
            Ty::Never | Ty::Void => true,
            Ty::Struct(_) | Ty::Enum(_) | Ty::OwnedString => false,
        }
    }

    /// 兼容 M1 API 的 Copy 判断（不查询用户 `实现 复制`；具名类型返回 false）。
    pub fn is_copy(&self) -> bool {
        self.is_copy_builtin()
    }

    /// 把 Never 合并到期望类型中。
    pub fn unwrap_never(self, fallback: Ty) -> Ty {
        if matches!(self, Ty::Never) {
            fallback
        } else {
            self
        }
    }

    /// 判断类型是否直接包含具名结构体/枚举（布局与析构需要）。
    pub fn is_aggregate_value(&self) -> bool {
        matches!(
            self,
            Ty::String
                | Ty::Struct(_)
                | Ty::Enum(_)
                | Ty::Tuple(_)
                | Ty::Slice(_, _)
                | Ty::OwnedString
        )
    }
}

/// 局部变量/参数的唯一编号（在单个函数内唯一）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct LocalId(pub u32);

/// 一个完整的类型化程序。
#[derive(Debug, Clone, PartialEq)]
pub struct HirProgram {
    /// 顶层函数与方法实现（方法名使用 `类型::方法` 修饰）。
    pub funcs: Vec<HirFunc>,
    /// 结构体定义（字段顺序即声明顺序，布局在 LIR 降级时计算）。
    pub structs: Vec<HirStruct>,
    /// 枚举定义。
    pub enums: Vec<HirEnum>,
    /// 内建 trait 实现标记：`复制`、`克隆`、`析构`。
    pub trait_impls: Vec<HirTraitImpl>,
    /// 顶层常量/静态项（M2 静态不可变，置于只读数据区）。
    pub globals: Vec<HirGlobal>,
    /// 可选的 `#[恐慌处理器]` 函数名。
    pub panic_handler: Option<String>,
    /// 可选的 `#[全局分配器]` 函数名。
    pub global_allocator: Option<String>,
    /// 整个源码区间。
    pub span: Span,
}

/// 结构体字段。
#[derive(Debug, Clone, PartialEq)]
pub struct HirField {
    /// 字段名。
    pub name: String,
    /// 字段类型。
    pub ty: Ty,
    /// 是否公开。
    pub public: bool,
    /// 源码区间。
    pub span: Span,
}

/// 类型化结构体定义。
#[derive(Debug, Clone, PartialEq)]
pub struct HirStruct {
    /// 结构体名。
    pub name: String,
    /// 字段（按声明顺序）。
    pub fields: Vec<HirField>,
    /// 是否带 `#[有序]` / `#[repr(C)]`（M2 所有结构体均按声明顺序布局，
    /// 该标记用于保留源码意图并在 LIR 文本中标注）。
    pub ordered: bool,
    /// 源码区间。
    pub span: Span,
}

/// 枚举变体。
#[derive(Debug, Clone, PartialEq)]
pub struct HirVariant {
    /// 变体名。
    pub name: String,
    /// 载荷字段；单元变体为空，元组变体字段名为 `"0"`, `"1"`, …。
    pub fields: Vec<HirField>,
    /// 是否为元组变体（影响构造与模式匹配语法）。
    pub is_tuple: bool,
    /// 源码区间。
    pub span: Span,
}

/// 类型化枚举定义（固定标签 tagged union）。
#[derive(Debug, Clone, PartialEq)]
pub struct HirEnum {
    /// 枚举名。
    pub name: String,
    /// 变体列表。
    pub variants: Vec<HirVariant>,
    /// 源码区间。
    pub span: Span,
}

/// 内建 trait 实现记录。
#[derive(Debug, Clone, PartialEq)]
pub struct HirTraitImpl {
    /// 目标类型。
    pub target: Ty,
    /// trait 名：`复制`、`克隆` 或 `析构`。
    pub trait_name: String,
    /// 对应的方法函数符号名（`复制` 为 None）。
    pub method: Option<String>,
    /// 源码区间。
    pub span: Span,
}

/// 顶层常量/静态项。
#[derive(Debug, Clone, PartialEq)]
pub struct HirGlobal {
    /// 名字。
    pub name: String,
    /// 类型。
    pub ty: Ty,
    /// 常量初始化表达式。
    pub init: HirExpr,
    /// 是否可变（M2 始终为 false；`静态 可变` 在类型检查前拒绝）。
    pub mutable: bool,
    /// 源码区间。
    pub span: Span,
}

/// 类型化函数。
#[derive(Debug, Clone, PartialEq)]
pub struct HirFunc {
    /// 函数名（方法为 `类型::方法`）。
    pub name: String,
    /// 参数列表；参数局部编号为 `0..params.len()`。
    pub params: Vec<HirParam>,
    /// 返回类型。
    pub ret: Ty,
    /// 所有局部变量（含参数，按 `LocalId` 顺序排列）。
    pub locals: Vec<HirLocal>,
    /// 函数体块。
    pub body: HirBlock,
    /// 声明区间。
    pub span: Span,
}

/// 函数参数。
#[derive(Debug, Clone, PartialEq)]
pub struct HirParam {
    /// 局部变量编号。
    pub id: LocalId,
    /// 参数名。
    pub name: String,
    /// 参数类型。
    pub ty: Ty,
    /// 源码区间。
    pub span: Span,
}

/// 局部变量描述。
#[derive(Debug, Clone, PartialEq)]
pub struct HirLocal {
    /// 局部变量编号。
    pub id: LocalId,
    /// 变量名。
    pub name: String,
    /// 变量类型。
    pub ty: Ty,
    /// 是否可被赋值/可变借用（`定义` 为 true，`常量`、参数与模式绑定为 false）。
    pub mutable: bool,
    /// 源码区间。
    pub span: Span,
}

/// 类型化块。
#[derive(Debug, Clone, PartialEq)]
pub struct HirBlock {
    /// 以分号结尾的语句。
    pub stmts: Vec<HirStmt>,
    /// 可选的尾表达式。
    pub tail: Option<Box<HirExpr>>,
    /// 块的值类型（无尾表达式时为 `Void`）。
    pub ty: Ty,
    /// 源码区间。
    pub span: Span,
}

/// 类型化语句。
#[derive(Debug, Clone, PartialEq)]
pub enum HirStmt {
    /// 已初始化的局部定义（`定义` / `常量`）。
    Let {
        /// 局部编号。
        local: LocalId,
        /// 变量类型。
        ty: Ty,
        /// 初始化表达式。
        init: HirExpr,
        /// 源码区间。
        span: Span,
    },
    /// 赋值语句：`target = value;` 或复合赋值 `target += value;`。
    Assign {
        /// 左值（Local / Field / TupleField / Deref 形式的 HIR）。
        target: HirExpr,
        /// 复合运算符：None 表示 `=`，否则为对应算术运算。
        op: Option<HirBinaryOp>,
        /// 右值。
        value: HirExpr,
        /// 源码区间。
        span: Span,
    },
    /// 表达式语句（结果丢弃）。
    Expr(HirExpr),
    /// 仅声明未初始化的局部（M1 占位，M2 前端不生成）。
    Declare {
        /// 局部编号。
        local: LocalId,
        /// 源码区间。
        span: Span,
    },
}

/// 一元运算符。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HirUnaryOp {
    /// 负号。
    Neg,
    /// 逻辑非。
    Not,
    /// 引用（M1 占位）。
    Ref,
    /// 解引用（M1 占位）。
    Deref,
}

/// 二元运算符。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HirBinaryOp {
    /// 逻辑或。
    Or,
    /// 逻辑与。
    And,
    /// 相等。
    Eq,
    /// 不等。
    Ne,
    /// 小于。
    Lt,
    /// 大于。
    Gt,
    /// 小于等于。
    Le,
    /// 大于等于。
    Ge,
    /// 按位或。
    BitOr,
    /// 按位异或。
    BitXor,
    /// 按位与。
    BitAnd,
    /// 左移（越界检查）。
    Shl,
    /// 算术右移（越界检查）。
    Shr,
    /// 放宽左移（环绕掩码）。
    ShlPercent,
    /// 加法（溢出检查）。
    Add,
    /// 减法（溢出检查）。
    Sub,
    /// 放宽加法（回绕）。
    AddPercent,
    /// 饱和加法。
    AddPipe,
    /// 放宽减法（回绕）。
    SubPercent,
    /// 饱和减法。
    SubPipe,
    /// 乘法（溢出检查）。
    Mul,
    /// 除法（除零/MIN/-1 检查）。
    Div,
    /// 取余（除零/MIN/-1 检查）。
    Rem,
    /// 放宽乘法（回绕）。
    MulPercent,
    /// 饱和乘法。
    MulPipe,
}

impl HirBinaryOp {
    /// 中文运算符符号（用于错误消息）。
    pub const fn symbol(self) -> &'static str {
        match self {
            HirBinaryOp::Or => "或者/or",
            HirBinaryOp::And => "并且/and",
            HirBinaryOp::Eq => "==",
            HirBinaryOp::Ne => "!=",
            HirBinaryOp::Lt => "<",
            HirBinaryOp::Gt => ">",
            HirBinaryOp::Le => "<=",
            HirBinaryOp::Ge => ">=",
            HirBinaryOp::BitOr => "|",
            HirBinaryOp::BitXor => "^",
            HirBinaryOp::BitAnd => "&",
            HirBinaryOp::Shl => "<<",
            HirBinaryOp::Shr => ">>",
            HirBinaryOp::ShlPercent => "<<%",
            HirBinaryOp::Add => "+",
            HirBinaryOp::Sub => "-",
            HirBinaryOp::AddPercent => "+%",
            HirBinaryOp::AddPipe => "+|",
            HirBinaryOp::SubPercent => "-%",
            HirBinaryOp::SubPipe => "-|",
            HirBinaryOp::Mul => "*",
            HirBinaryOp::Div => "/",
            HirBinaryOp::Rem => "%",
            HirBinaryOp::MulPercent => "*%",
            HirBinaryOp::MulPipe => "*|",
        }
    }
}

/// 类型化表达式。
#[derive(Debug, Clone, PartialEq)]
pub struct HirExpr {
    /// 表达式种类。
    pub kind: HirExprKind,
    /// 表达式类型。
    pub ty: Ty,
    /// 源码区间。
    pub span: Span,
}

/// 模式匹配分支。
#[derive(Debug, Clone, PartialEq)]
pub struct HirMatchArm {
    /// 类型化模式。
    pub pattern: HirPattern,
    /// 分支主体表达式（可以带 ``{}` 形成块表达式）。
    pub body: HirExpr,
    /// 源码区间。
    pub span: Span,
}

/// 类型化模式。
#[derive(Debug, Clone, PartialEq)]
pub enum HirPattern {
    /// 通配 `_`。
    Wild,
    /// 标识符绑定到局部变量。
    Bind(LocalId),
    /// 整数字面量模式。
    Int(i64),
    /// 浮点字面量模式。
    Float(f64),
    /// 布尔字面量模式。
    Bool(bool),
    /// 字符字面量模式。
    Char(char),
    /// 字符串字面量模式。
    String(String),
    /// 空字面量模式。
    Null,
    /// 结构体模式（按字段下标解析）。
    Struct {
        /// 结构体名。
        name: String,
        /// 字段下标与子模式。
        fields: Vec<(u32, HirPattern)>,
    },
    /// 元组模式。
    Tuple(Vec<HirPattern>),
    /// 枚举变体模式。
    Enum {
        /// 枚举名。
        enum_name: String,
        /// 变体下标。
        variant_index: u32,
        /// 载荷字段下标与子模式。
        fields: Vec<(u32, HirPattern)>,
    },
    /// 或模式 `p1 | p2`。
    Or(Vec<HirPattern>),
    /// 引用模式 `&pat` / `&可变 pat`。
    Ref {
        /// 子模式。
        inner: Box<HirPattern>,
        /// 是否可变引用。
        mutable: bool,
    },
}

/// 类型化表达式种类。
#[derive(Debug, Clone, PartialEq)]
pub enum HirExprKind {
    /// 整数字面量。
    IntLit(i64),
    /// 浮点字面量。
    FloatLit(f64),
    /// 字符字面量。
    CharLit(char),
    /// 布尔字面量。
    BoolLit(bool),
    /// 字符串字面量（UTF-8 字节，静态切片）。
    StringLit(String),
    /// 空字面量。
    Null,
    /// 局部变量引用（读取/移动由类型与宿主上下文决定）。
    Local(LocalId),
    /// 顶层常量/静态项引用。
    Global(String),
    /// 一元表达式。
    Unary {
        /// 运算符。
        op: HirUnaryOp,
        /// 操作数。
        expr: Box<HirExpr>,
    },
    /// 二元表达式。
    Binary {
        /// 运算符。
        op: HirBinaryOp,
        /// 左操作数。
        lhs: Box<HirExpr>,
        /// 右操作数。
        rhs: Box<HirExpr>,
    },
    /// 直接函数/关联函数/方法调用（方法名为 `类型::方法`）。
    Call {
        /// 被调用函数名。
        func: String,
        /// 实参列表（方法调用的接收者位于首位）。
        args: Vec<HirExpr>,
    },
    /// 块表达式。
    Block(HirBlock),
    /// 条件表达式。
    If {
        /// 条件。
        cond: Box<HirExpr>,
        /// 真分支块。
        then_block: HirBlock,
        /// 否则分支表达式。
        else_branch: Option<Box<HirExpr>>,
    },
    /// 当循环。
    While {
        /// 条件。
        cond: Box<HirExpr>,
        /// 循环体。
        body: HirBlock,
    },
    /// 对于范围循环：`对于 变量 在 范围(start, end) 块`（左闭右开）。
    ForRange {
        /// 循环变量局部编号。
        var: LocalId,
        /// 范围起点。
        start: Box<HirExpr>,
        /// 范围终点（不含）。
        end: Box<HirExpr>,
        /// 循环体。
        body: HirBlock,
    },
    /// 返回表达式。
    Return {
        /// 可选的返回值。
        value: Option<Box<HirExpr>>,
    },
    /// 跳出当前循环。
    Break,
    /// 继续当前循环。
    Continue,
    /// 内建 `打印!` / `print!`。
    Print {
        /// 格式字符串。
        fmt: String,
        /// 替代表达式参数。
        args: Vec<HirExpr>,
    },
    /// 内建 `断言!` / `assert!`。
    Assert {
        /// 布尔条件。
        cond: Box<HirExpr>,
        /// 失败时输出的字符串字面量。
        message: Option<String>,
    },
    /// 内建 `格式!` / `format!`（M2 仅支持无占位静态折叠）。
    Format {
        /// 格式字符串。
        fmt: String,
        /// 替代表达式参数（M2 恒为空）。
        args: Vec<HirExpr>,
    },
    /// 借用局部变量（M1 占位节点，供既有借用检查器测试使用）。
    Borrow {
        /// 被借用的局部变量。
        local: LocalId,
        /// 是否为可变借用。
        mutable: bool,
    },
    /// 移动局部变量（M1 占位节点）。
    Move {
        /// 被移动的局部变量。
        local: LocalId,
    },
    /// `&place` / `&可变 place` 借用表达式（真正接入 M2 借用检查）。
    BorrowExpr {
        /// 被借用的左值表达式（Local / Field / TupleField / Deref）。
        target: Box<HirExpr>,
        /// 是否可变借用。
        mutable: bool,
    },
    /// 解引用表达式 `*expr`。
    Deref {
        /// 引用表达式。
        expr: Box<HirExpr>,
    },
    /// 结构体字段访问。
    Field {
        /// 结构体值（或其引用，类型检查后自动解引用）。
        base: Box<HirExpr>,
        /// 字段名。
        name: String,
        /// 字段下标（声明顺序）。
        index: u32,
    },
    /// 元组字段访问 `.0` / `.1`。
    TupleField {
        /// 元组值。
        base: Box<HirExpr>,
        /// 字段下标。
        index: u32,
    },
    /// 元组表达式 `(a, b, ...)`（单元组为空，等价于 Empty）。
    Tuple {
        /// 元素列表。
        elems: Vec<HirExpr>,
    },
    /// 结构体字面量（字段按声明下标给出）。
    StructLit {
        /// 结构体名。
        name: String,
        /// 字段下标与初始化表达式（按字段下标升序）。
        fields: Vec<(u32, HirExpr)>,
    },
    /// 枚举变体构造（单元/元组/结构变体统一表示）。
    EnumLit {
        /// 枚举名。
        enum_name: String,
        /// 变体名（用于可读 LIR 注释）。
        variant: String,
        /// 变体下标（标签值）。
        variant_index: u32,
        /// 载荷字段下标与表达式。
        fields: Vec<(u32, HirExpr)>,
    },
    /// 模式匹配。
    Match {
        /// 被匹配表达式。
        scrutinee: Box<HirExpr>,
        /// 分支列表。
        arms: Vec<HirMatchArm>,
    },
    /// `.克隆()`：`func` 为 Some 时调用用户 `实现 克隆` 方法，否则按类型隐式深拷贝。
    Clone {
        /// 被克隆表达式（读取但不移动原值）。
        expr: Box<HirExpr>,
        /// 用户克隆方法符号名。
        func: Option<String>,
    },
    /// `忘记(x)`：求值并抑制析构（移动语义）。
    Forget(Box<HirExpr>),
    /// `恐慌!(消息)`：写 stderr（消息+位置）并退出非 0。
    Panic {
        /// 静态消息。
        message: String,
        /// 源码位置（行）。
        line: u32,
        /// 源码位置（列）。
        col: u32,
    },
}

impl HirProgram {
    /// 查询类型的 Copy 能力（基础标量、元组与显式 `实现 复制` 的聚合类型）。
    pub fn ty_is_copy(&self, ty: &Ty) -> bool {
        match ty {
            Ty::Struct(name) => {
                if self.trait_impls.iter().any(|item| {
                    item.trait_name == "复制" && matches!(&item.target, Ty::Struct(n) if n == name)
                }) {
                    self.structs
                        .iter()
                        .find(|s| &s.name == name)
                        .is_some_and(|s| s.fields.iter().all(|f| self.ty_is_copy(&f.ty)))
                } else {
                    false
                }
            }
            Ty::Enum(name) => {
                if self.trait_impls.iter().any(|item| {
                    item.trait_name == "复制" && matches!(&item.target, Ty::Enum(n) if n == name)
                }) {
                    self.enums
                        .iter()
                        .find(|e| &e.name == name)
                        .is_some_and(|e| {
                            e.variants
                                .iter()
                                .all(|v| v.fields.iter().all(|f| self.ty_is_copy(&f.ty)))
                        })
                } else {
                    false
                }
            }
            Ty::Tuple(elems) => elems.iter().all(|elem| self.ty_is_copy(elem)),
            other => other.is_copy_builtin(),
        }
    }

    /// 查询类型是否实现 `析构`，返回方法符号名。
    pub fn drop_method(&self, ty: &Ty) -> Option<&str> {
        self.trait_impls
            .iter()
            .find(|item| item.trait_name == "析构" && &item.target == ty)
            .and_then(|item| item.method.as_deref())
    }

    /// 查询类型是否显式实现 `克隆`，返回方法符号名。
    pub fn clone_method(&self, ty: &Ty) -> Option<&str> {
        self.trait_impls
            .iter()
            .find(|item| item.trait_name == "克隆" && &item.target == ty)
            .and_then(|item| item.method.as_deref())
    }

    /// 查询具名结构体定义。
    pub fn find_struct(&self, name: &str) -> Option<&HirStruct> {
        self.structs.iter().find(|s| s.name == name)
    }

    /// 查询具名枚举定义。
    pub fn find_enum(&self, name: &str) -> Option<&HirEnum> {
        self.enums.iter().find(|e| e.name == name)
    }

    /// 类型在内存中的字节大小（M2 按 8 字节槽对齐，聚合类型内联展开布局）。
    pub fn ty_size(&self, ty: &Ty) -> u64 {
        match ty {
            Ty::I64 | Ty::F64 | Ty::Bool | Ty::Char | Ty::Void | Ty::Never => 8,
            Ty::Ref(_, _) => 8,
            Ty::String | Ty::OwnedString | Ty::Slice(_, _) => 16,
            Ty::Tuple(elems) => elems.iter().map(|elem| self.ty_size(elem)).sum(),
            Ty::Struct(name) => self
                .find_struct(name)
                .map_or(0, |s| s.fields.iter().map(|f| self.ty_size(&f.ty)).sum()),
            Ty::Enum(name) => self.find_enum(name).map_or(8, |e| {
                let max_payload = e
                    .variants
                    .iter()
                    .map(|v| v.fields.iter().map(|f| self.ty_size(&f.ty)).sum::<u64>())
                    .max()
                    .unwrap_or(0);
                8 + max_payload
            }),
        }
    }
}

/// 格式字符串片段。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FormatPart<'a> {
    /// 普通文本。
    Text(&'a str),
    /// `{}` 占位符。
    Placeholder,
    /// 命名占位符 `{名字}`（命名实参或变量捕获）。
    Named(&'a str),
    /// 转义大括号 `{{` → `{` 或 `}}` → `}`。
    Literal(char),
}

/// 解析并校验格式字符串：`{}` 为占位符，`{{` / `}}` 为转义字面量。
///
/// 未配对的单个 `{` 或 `}` 返回双语错误消息（中文, 英文）。
pub fn parse_format(fmt: &str) -> Result<Vec<FormatPart<'_>>, (String, String)> {
    let bytes = fmt.as_bytes();
    let mut parts = Vec::new();
    let mut text_start = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'{' => {
                if i + 1 < bytes.len() && bytes[i + 1] == b'{' {
                    if text_start < i {
                        parts.push(FormatPart::Text(&fmt[text_start..i]));
                    }
                    parts.push(FormatPart::Literal('{'));
                    i += 2;
                    text_start = i;
                } else if i + 1 < bytes.len() && bytes[i + 1] == b'}' {
                    if text_start < i {
                        parts.push(FormatPart::Text(&fmt[text_start..i]));
                    }
                    parts.push(FormatPart::Placeholder);
                    i += 2;
                    text_start = i;
                } else {
                    // 命名占位符 `{名字}`：允许 Unicode 字母/数字/下划线。
                    let mut j = i + 1;
                    let mut found = None;
                    while j < bytes.len() {
                        if bytes[j] == b'}' {
                            found = Some(j);
                            break;
                        }
                        if bytes[j] == b'{' {
                            break;
                        }
                        j += 1;
                    }
                    let Some(end) = found else {
                        return Err((
                            "格式字符串中的 '{' 未配对（占位符写 '{}' 或 '{名字}'，字面大括号写 '{{'）".to_string(),
                            "unmatched '{' in format string (use '{}' or '{name}' for a placeholder and '{{' for a literal brace)".to_string(),
                        ));
                    };
                    let name = &fmt[i + 1..end];
                    let valid = !name.is_empty()
                        && name.chars().all(|c| {
                            c == '_'
                                || c.is_ascii_alphanumeric()
                                || (!c.is_ascii() && (c.is_alphanumeric() || c == '_'))
                        });
                    if !valid {
                        return Err((
                            format!("格式字符串中的命名占位符 '{{{name}}}' 名称非法"),
                            format!("invalid named placeholder '{{{name}}}' in format string"),
                        ));
                    }
                    if text_start < i {
                        parts.push(FormatPart::Text(&fmt[text_start..i]));
                    }
                    parts.push(FormatPart::Named(name));
                    i = end + 1;
                    text_start = i;
                }
            }
            b'}' => {
                if i + 1 < bytes.len() && bytes[i + 1] == b'}' {
                    if text_start < i {
                        parts.push(FormatPart::Text(&fmt[text_start..i]));
                    }
                    parts.push(FormatPart::Literal('}'));
                    i += 2;
                    text_start = i;
                } else {
                    return Err((
                        "格式字符串中的 '}' 未配对（字面大括号写 '}}'）".to_string(),
                        "unmatched '}' in format string (write '}}' for a literal brace)"
                            .to_string(),
                    ));
                }
            }
            _ => {
                i += 1;
            }
        }
    }
    if text_start < bytes.len() {
        parts.push(FormatPart::Text(&fmt[text_start..]));
    }
    Ok(parts)
}

/// 按 `{}` 与转义大括号拆分格式字符串。
///
/// 若格式非法，退化为单个文本片段（调用方应先用 [`parse_format`] 校验）。
pub fn split_format(fmt: &str) -> Vec<FormatPart<'_>> {
    match parse_format(fmt) {
        Ok(parts) => parts,
        Err(_) => vec![FormatPart::Text(fmt)],
    }
}

/// 将格式字符串中的转义与占位（不替换占位）展开为静态文本。
pub fn format_static_text(fmt: &str) -> Option<String> {
    let parts = parse_format(fmt).ok()?;
    let mut out = String::new();
    for part in parts {
        match part {
            FormatPart::Text(t) => out.push_str(t),
            FormatPart::Literal(c) => out.push(c),
            FormatPart::Placeholder | FormatPart::Named(_) => return None,
        }
    }
    Some(out)
}
