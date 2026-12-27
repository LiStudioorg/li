//! 低层中间表示（LIR）：类型检查后的线性三地址指令，所有后端（字节码 / AArch64）共用同一份 LIR。

pub type VReg = u32;

/// li 语言的语义类型（M1 子集）
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Ty {
    I64,
    F64,
    Bool,
    Str,
    Unit,
    Array(Box<Ty>),
    Struct(String),
    /// 枚举类型（M2：规范名；值以 i64 tag 表示，按 Copy 处理）
    Enum(String),
    Ref(Box<Ty>),
    /// 可变借用 `&mut T`（M2：借用检查为独占；局部借用经静态解析写回源变量）
    RefMut(Box<Ty>),
    Never,
}

impl Ty {
    /// 可复制类型：赋值/传参不触发移动语义
    pub fn is_copy(&self) -> bool {
        matches!(self, Ty::I64 | Ty::F64 | Ty::Bool | Ty::Unit | Ty::Enum(_) | Ty::Ref(_) | Ty::RefMut(_) | Ty::Never)
    }

    /// 用于诊断输出的类型名
    pub fn display(&self) -> String {
        match self {
            Ty::I64 => "i64".into(),
            Ty::F64 => "f64".into(),
            Ty::Bool => "bool".into(),
            Ty::Str => "str".into(),
            Ty::Unit => "()".into(),
            Ty::Array(t) => format!("[{}]", t.display()),
            Ty::Struct(s) => s.clone(),
            Ty::Enum(s) => s.clone(),
            Ty::Ref(t) => format!("&{}", t.display()),
            Ty::RefMut(t) => format!("&mut {}", t.display()),
            Ty::Never => "!".into(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct StructLayout {
    pub name: String, // 规范名，例如 core::base::error::Error
    pub fields: Vec<(String, Ty)>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ConstVal {
    I64(i64),
    F64(f64),
    Bool(bool),
    Str(String),
    Unit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LBinOp {
    AddI,
    SubI,
    MulI,
    DivI,
    RemI,
    AddF,
    SubF,
    MulF,
    DivF,
    AddStr,
    EqI,
    NeI,
    LtI,
    LeI,
    GtI,
    GeI,
    EqF,
    NeF,
    LtF,
    LeF,
    GtF,
    GeF,
    EqStr,
    NeStr,
    EqBool,
    NeBool,
    AndBool,
    OrBool,
    BitAnd,
    BitOr,
    BitXor,
    Shl,
    Shr,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LUnOp {
    NegI,
    NegF,
    NotBool,
}

#[derive(Clone, Debug)]
pub enum LInst {
    /// 常量装载
    Const { dst: VReg, val: ConstVal },
    /// 寄存器复制（赋值、借用传递）
    Copy { dst: VReg, src: VReg },
    /// 二元运算
    Bin { op: LBinOp, dst: VReg, a: VReg, b: VReg },
    /// 一元运算
    Un { op: LUnOp, dst: VReg, a: VReg },
    /// 数值类型转换：to_f64=true 表示 i64→f64，否则 f64→i64
    Cast { dst: VReg, src: VReg, to_f64: bool },
    /// 调用 li 函数
    Call { dst: Option<VReg>, ret: Ty, func: String, args: Vec<VReg> },
    /// 调用编译器内建原语
    Builtin { dst: Option<VReg>, id: u32, name: String, args: Vec<VReg>, ret: Ty },
    /// 创建长度为 len 的数组（元素为默认值）
    ArrNew { dst: VReg, len: VReg },
    /// 数组字面量
    ArrLit { dst: VReg, items: Vec<VReg> },
    ArrGet { dst: VReg, arr: VReg, idx: VReg },
    ArrSet { arr: VReg, idx: VReg, val: VReg },
    ArrLen { dst: VReg, arr: VReg },
    ArrPush { arr: VReg, val: VReg },
    ArrPop { dst: VReg, arr: VReg },
    ArrClone { dst: VReg, arr: VReg },
    StrClone { dst: VReg, s: VReg },
    StrLen { dst: VReg, s: VReg },
    StrByte { dst: VReg, s: VReg, idx: VReg },
    StrSlice { dst: VReg, s: VReg, start: VReg, end: VReg },
    StructNew { dst: VReg, sty: String, fields: Vec<VReg> },
    FieldGet { dst: VReg, st: VReg, sty: String, idx: u32 },
    FieldSet { st: VReg, sty: String, idx: u32, val: VReg },
    Label(u32),
    Jump(u32),
    JumpIfFalse { cond: VReg, target: u32 },
    JumpIfTrue { cond: VReg, target: u32 },
    Return(Option<VReg>),
    Nop,
}

#[derive(Clone, Debug)]
pub struct LirFunc {
    pub sym: String,          // 规范符号名（含模块路径）
    pub params: Vec<Ty>,      // 参数类型（vreg 0..params.len() 固定对应参数）
    pub ret: Ty,
    pub vreg_count: u32,      // 全部虚拟寄存器数量（含参数与局部变量）
    pub insts: Vec<LInst>,
    pub is_test: bool,
    pub file: String,
    pub line: u32,
}

/// 不安全块审计记录（写入编译期不安全使用报告）
#[derive(Clone, Debug)]
pub struct UnsafeEntry {
    pub file: String,
    pub module: String,
    pub func: String,
    pub line: u32,
    pub id: String,
    pub reason: String,
    pub invariant: String,
    pub operations: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct CheckedProgram {
    pub funcs: Vec<LirFunc>,
    pub structs: Vec<StructLayout>,
    pub tests: Vec<String>,
    pub audits: Vec<UnsafeEntry>,
    pub warnings: Vec<String>,
    /// 主函数符号（若存在）
    pub entry: Option<String>,
    /// 是否为测试构建（入口由测试链接器合成）
    pub test_build: bool,
}

/// 从 LIR 符号名派生入口名（用于错误提示）
pub fn short_name(sym: &str) -> &str {
    sym.rsplit("::").next().unwrap_or(sym)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 类型属性_复制性与显示名() {
        for t in [Ty::I64, Ty::F64, Ty::Bool, Ty::Unit, Ty::Enum("main::E".into()), Ty::Ref(Box::new(Ty::I64)), Ty::RefMut(Box::new(Ty::I64)), Ty::Never] {
            assert!(t.is_copy(), "{} 应为 Copy", t.display());
        }
        assert!(!Ty::Str.is_copy());
        assert!(!Ty::Array(Box::new(Ty::I64)).is_copy());
        assert!(!Ty::Struct("main::P".into()).is_copy());
        assert_eq!(Ty::RefMut(Box::new(Ty::I64)).display(), "&mut i64");
        assert_eq!(Ty::Array(Box::new(Ty::Str)).display(), "[str]");
    }

    #[test]
    fn 符号短名_取最后一段() {
        assert_eq!(short_name("main::Point::sum"), "sum");
        assert_eq!(short_name("main"), "main");
    }
}
