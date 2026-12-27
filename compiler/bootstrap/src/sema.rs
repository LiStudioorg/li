//! 语义分析：名称解析 → 类型检查 → 所有权/借用检查 → 不安全策略 → 生成 LIR。 | EN: Semantic analysis: name resolution -> type checking -> ownership/borrow checking -> unsafe policy -> LIR generation.
//!
//! M1 的所有权规则（默认开启，unsafe 块不会关闭这些检查）： | EN: M1 ownership rules (enabled by default; unsafe blocks do not disable these checks):
//! 1. `str`、`[T]`、含所有字段的结构体是“所有权类型”，赋值、传参、返回、放入容器都会触发移动； | EN: 1. `str`, `[T]`, and structs with any fields are ownership types; assignment, argument passing, return, and container insertion move them;
//! 2. 变量被移动后不可再使用，但可变绑定可重新赋值恢复； | EN: 2. A moved variable cannot be used again, but assigning to a mutable binding restores it;
//! 3. `&T` 为共享借用：`let r = &x;` 在 r 所在词法作用域结束前，禁止移动或修改 x； | EN: 3. `&T` is a shared borrow: after `let r = &x;`, x cannot be moved or mutated until r's lexical scope ends;
//! 4. `&T` 参数不转移所有权；`&expr` 仅允许借用局部变量、字段或数组元素。 | EN: 4. `&T` parameters do not transfer ownership; `&expr` may only borrow locals, fields, or array elements.
//! M1 暂不支持：可变借用 `&mut T`、返回借用、用户自定义泛型（见 todo.md）。 | EN: M1 not yet supported: mutable borrows `&mut T`, returning borrows, user-defined generics (see todo.md).

use crate::ast::*;
use crate::builtin::{builtin_unsafe_kind, Builtin};
use crate::lir::*;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Policy {
    Forbid,
    Warn,
    Allow,
}

impl Policy {
    pub fn parse(s: &str) -> Option<Policy> {
        match s {
            "forbid" => Some(Policy::Forbid),
            "warn" => Some(Policy::Warn),
            "allow" => Some(Policy::Allow),
            _ => None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Diag {
    pub file: String,
    pub line: u32,
    pub msg: String,
}

impl std::fmt::Display for Diag {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}:{}: {}", self.file, self.line, self.msg)
    }
}

#[derive(Clone, Debug)]
pub struct ModuleAst {
    /// 规范模块路径，例如 ["core","base"] 或 ["core","base","shape"]；二进制根模块为 ["main"] | EN: Canonical module path, e.g. ["core","base"] or ["core","base","shape"]; binary root module is ["main"]
    pub path: Vec<String>,
    /// 所属包根模块路径（子模块为其包根，测试文件为被测包根） | EN: Owning package root module path (package root for submodules, tested package root for test files)
    pub root: Vec<String>,
    /// 展示用文件路径（相对工程根） | EN: Display file path (relative to project root)
    pub file: String,
    pub ast: Program,
}

#[derive(Clone, Debug)]
pub struct SemaOptions {
    pub policy: Policy,
    pub target_os: String,
    pub target_arch: String,
    pub features: Vec<String>,
    pub test_build: bool,
    /// 库构建模式：允许没有入口函数 | EN: Library build mode: entry function may be absent
    pub lib_mode: bool,
    /// 已登记的公开不安全函数规范符号集合 | EN: Set of canonical symbols of registered public unsafe functions
    pub unsafe_registry: HashSet<String>,
    /// 隐式别名：包末段名 → 包根模块路径（便于测试文件与同包代码引用自身） | EN: Implicit alias: package leaf name -> package root module path (for test files and same-package self references)
    pub implicit_alias: Option<(String, Vec<String>)>,
}

#[derive(Clone, Debug)]
pub struct FnSig {
    pub sym: String,
    pub params: Vec<Ty>,
    pub ret: Ty,
    pub is_unsafe: bool,
    pub is_pub: bool,
    pub is_test: bool,
    pub module_path: Vec<String>,
    pub name: String,
    pub file: String,
    pub line: u32,
    pub param_names: Vec<String>,
    pub decl: FnDecl,
    pub module_key: String,
    /// impl 内方法的 self 接收者（普通函数为 None） | EN: self receiver of an impl method (None for plain functions)
    pub self_kind: Option<SelfKind>,
    /// impl 所属类型规范名（普通函数为 None） | EN: Canonical type name owning the impl (None for plain functions)
    pub impl_type: Option<String>,
}

/// 枚举定义（M2：无负载变体 → 连续 i64 tag；带负载变体在收集阶段如实拒绝） | EN: Enum definitions (M2: payload-free variants -> consecutive i64 tags; payload variants rejected truthfully during collection)
#[derive(Clone, Debug)]
struct EnumDef {
    variants: Vec<(String, i64)>,
    payloads: Vec<Vec<Ty>>,
}

struct Tables {
    structs: Vec<StructLayout>,
    struct_idx: HashMap<String, usize>,
    enums: HashMap<String, EnumDef>,
    fns: HashMap<String, FnSig>,
    fn_order: Vec<String>,
    aliases: HashMap<String, HashMap<String, Vec<String>>>,
    mod_root: HashMap<String, Vec<String>>,
    mod_exists: HashSet<String>,
    mod_keys: Vec<String>,
    /// 已求值的常量项：规范名 `模块::常量` → (类型, 常量值)（M2） | EN: Evaluated constant items: canonical name `module::CONST` -> (type, value) (M2)
    consts: HashMap<String, (Ty, ConstVal)>,
    /// 方法/关联函数索引：类型规范名 → (方法名 → 符号)（M2） | EN: Method/associated-function index: canonical type name -> (method name -> symbol) (M2)
    methods: HashMap<String, HashMap<String, String>>,
}

fn mkey(p: &[String]) -> String {
    p.join("::")
}

impl Tables {
    fn root_of(&self, module_key: &str) -> Vec<String> {
        self.mod_root.get(module_key).cloned().unwrap_or_else(|| vec!["main".into()])
    }

    /// 解析限定模块段 → 规范模块键 | EN: Resolve qualified module segment -> canonical module key
    fn resolve_module(&self, cur_mod: &str, segs: &[String]) -> Option<String> {
        if segs.is_empty() {
            return if self.mod_exists.contains(cur_mod) { Some(cur_mod.to_string()) } else { None };
        }
        let first = &segs[0];
        if let Some(alias_map) = self.aliases.get(cur_mod) {
            if let Some(base) = alias_map.get(first) {
                let mut p = base.clone();
                p.extend_from_slice(&segs[1..]);
                let k = mkey(&p);
                return if self.mod_exists.contains(&k) { Some(k) } else { None };
            }
        }
        // 当前模块下的子模块（仅第一段） | EN: Submodules under the current module (first segment only)
        if segs.len() == 1 {
            let mut p: Vec<String> = cur_mod.split("::").map(|s| s.to_string()).collect();
            p.push(first.clone());
            let k = mkey(&p);
            if self.mod_exists.contains(&k) {
                return Some(k);
            }
            // 包根下的同级/根模块 | EN: Sibling/root modules under the package root
            let mut rp = self.root_of(cur_mod);
            rp.push(first.clone());
            let rk = mkey(&rp);
            if self.mod_exists.contains(&rk) {
                return Some(rk);
            }
            return None;
        }
        None
    }

    fn resolve_fn(&self, cur_mod: &str, path: &[String]) -> Option<&FnSig> {
        if path.is_empty() {
            return None;
        }
        if path.len() == 1 {
            let name = &path[0];
            let cand = format!("{}::{}", cur_mod, name);
            if let Some(s) = self.fns.get(&cand) {
                return Some(s);
            }
            let root = mkey(&self.root_of(cur_mod));
            let cand2 = format!("{}::{}", root, name);
            if let Some(s) = self.fns.get(&cand2) {
                return Some(s);
            }
            return None;
        }
        let mk = self.resolve_module(cur_mod, &path[..path.len() - 1])?;
        let sym = format!("{}::{}", mk, path[path.len() - 1]);
        self.fns.get(&sym)
    }

    fn resolve_struct(&self, cur_mod: &str, path: &[String]) -> Option<String> {
        if path.is_empty() {
            return None;
        }
        if path.len() == 1 {
            let name = &path[0];
            let cand = format!("{}::{}", cur_mod, name);
            if self.struct_idx.contains_key(&cand) {
                return Some(cand);
            }
            let root = mkey(&self.root_of(cur_mod));
            let cand2 = format!("{}::{}", root, name);
            if self.struct_idx.contains_key(&cand2) {
                return Some(cand2);
            }
            return None;
        }
        let mk = self.resolve_module(cur_mod, &path[..path.len() - 1])?;
        let canon = format!("{}::{}", mk, path[path.len() - 1]);
        if self.struct_idx.contains_key(&canon) {
            Some(canon)
        } else {
            None
        }
    }

    fn resolve_enum(&self, cur_mod: &str, path: &[String]) -> Option<String> {
        if path.is_empty() {
            return None;
        }
        if path.len() == 1 {
            let name = &path[0];
            let cand = format!("{}::{}", cur_mod, name);
            if self.enums.contains_key(&cand) {
                return Some(cand);
            }
            let root = mkey(&self.root_of(cur_mod));
            let cand2 = format!("{}::{}", root, name);
            if self.enums.contains_key(&cand2) {
                return Some(cand2);
            }
            return None;
        }
        let mk = self.resolve_module(cur_mod, &path[..path.len() - 1])?;
        let canon = format!("{}::{}", mk, path[path.len() - 1]);
        if self.enums.contains_key(&canon) {
            Some(canon)
        } else {
            None
        }
    }

    /// 解析常量引用：同模块 → 包根 → `别名::路径`（M2） | EN: Resolve constant reference: same module -> package root -> `alias::path` (M2)
    fn resolve_const(&self, cur_mod: &str, path: &[String]) -> Option<(Ty, ConstVal)> {
        if path.is_empty() {
            return None;
        }
        if path.len() == 1 {
            let name = &path[0];
            let cand = format!("{}::{}", cur_mod, name);
            if let Some(c) = self.consts.get(&cand) {
                return Some(c.clone());
            }
            let root = mkey(&self.root_of(cur_mod));
            return self.consts.get(&format!("{}::{}", root, name)).cloned();
        }
        let mk = self.resolve_module(cur_mod, &path[..path.len() - 1])?;
        self.consts.get(&format!("{}::{}", mk, path[path.len() - 1])).cloned()
    }

    fn resolve_type(&self, cur_mod: &str, te: &TypeExpr) -> Result<Ty, String> {
        match te {
            TypeExpr::Unit => Ok(Ty::Unit),
            TypeExpr::Array(inner) => Ok(Ty::Array(Box::new(self.resolve_type(cur_mod, inner)?))),
            TypeExpr::Ref(inner) => {
                let t = self.resolve_type(cur_mod, inner)?;
                if matches!(t, Ty::Ref(_) | Ty::RefMut(_)) {
                    return Err("不支持嵌套借用类型 &&T".into());
                }
                Ok(Ty::Ref(Box::new(t)))
            }
            TypeExpr::RefMut(inner) => {
                let t = self.resolve_type(cur_mod, inner)?;
                if matches!(t, Ty::Ref(_) | Ty::RefMut(_)) {
                    return Err("不支持嵌套借用类型 &mut &T".into());
                }
                Ok(Ty::RefMut(Box::new(t)))
            }
            TypeExpr::Named(path) => {
                if path.len() == 1 {
                    match path[0].as_str() {
                        "i64" => return Ok(Ty::I64),
                        "f64" => return Ok(Ty::F64),
                        "bool" => return Ok(Ty::Bool),
                        "str" => return Ok(Ty::Str),
                        other => {
                            if matches!(other, "i32" | "u8" | "u32" | "usize" | "isize") {
                                return Err(format!("M1 子集仅支持 i64 整数类型，不支持 `{}`", other));
                            }
                        }
                    }
                }
                if let Some(canon) = self.resolve_struct(cur_mod, path) {
                    return Ok(Ty::Struct(canon));
                }
                if let Some(canon) = self.resolve_enum(cur_mod, path) {
                    return Ok(Ty::Enum(canon));
                }
                Err(format!("未知类型 `{}`", path.join("::")))
            }
        }
    }
}

fn cfg_enabled(attrs: &[Attr], opts: &SemaOptions) -> bool {
    for a in attrs {
        if a.name == "cfg" {
            let mut ok = true;
            for (k, v) in &a.args {
                let matched = match k.as_str() {
                    "target_os" => opts.target_os == *v,
                    "target_arch" => opts.target_arch == *v,
                    "feature" => opts.features.iter().any(|f| f == v),
                    _ => false,
                };
                if !matched {
                    ok = false;
                }
            }
            if !ok {
                return false;
            }
        }
    }
    true
}

/// 常量表达式求值（M2 `const`）：支持字面量、引用其他常量、一元/二元运算、类型转换。 | EN: Constant expression evaluation (M2 `const`): literals, references to other constants, unary/binary ops, casts.
/// 返回 (类型, 常量值)；错误返回 (行号, 中文诊断)。 | EN: Return (type, constant value); on error return (line number, Chinese diagnostic).
fn eval_const_expr(e: &Expr, cur_mod: &str, t: &Tables) -> Result<(Ty, ConstVal), (u32, String)> {
    let line = e.line;
    let err = |msg: String| (line, msg);
    match &e.kind {
        ExprKind::Int(v) => Ok((Ty::I64, ConstVal::I64(*v))),
        ExprKind::Float(v, _) => Ok((Ty::F64, ConstVal::F64(*v))),
        ExprKind::Bool(b) => Ok((Ty::Bool, ConstVal::Bool(*b))),
        ExprKind::Str(x) => Ok((Ty::Str, ConstVal::Str(x.clone()))),
        ExprKind::Ident(name) => t
            .resolve_const(cur_mod, &[name.clone()])
            .ok_or_else(|| err(format!("未定义的常量 `{}`", name))),
        ExprKind::Path(p) => t
            .resolve_const(cur_mod, p)
            .ok_or_else(|| err(format!("未定义的常量 `{}`", p.join("::")))),
        ExprKind::Unary(op, inner) => {
            let (ty, v) = eval_const_expr(inner, cur_mod, t)?;
            match (op, v) {
                (UnOp::Neg, ConstVal::I64(a)) => Ok((Ty::I64, ConstVal::I64(a.wrapping_neg()))),
                (UnOp::Neg, ConstVal::F64(a)) => Ok((Ty::F64, ConstVal::F64(-a))),
                (UnOp::Not, ConstVal::Bool(a)) => Ok((Ty::Bool, ConstVal::Bool(!a))),
                _ => Err(err(format!("常量一元运算类型不匹配（{}）", ty.display()))),
            }
        }
        ExprKind::Binary(op, l, r) => {
            let (lt, lv) = eval_const_expr(l, cur_mod, t)?;
            let (rt, rv) = eval_const_expr(r, cur_mod, t)?;
            eval_const_bin(*op, lv, rv)
                .map_err(|m| err(format!("{}（左 {}，右 {}）", m, lt.display(), rt.display())))
        }
        ExprKind::Cast(inner, te) => {
            let want = t.resolve_type(cur_mod, te).map_err(|m| err(m))?;
            let (ty, v) = eval_const_expr(inner, cur_mod, t)?;
            if ty == want {
                return Ok((want, v));
            }
            match (ty, want, v) {
                (Ty::I64, Ty::F64, ConstVal::I64(a)) => Ok((Ty::F64, ConstVal::F64(a as f64))),
                (Ty::F64, Ty::I64, ConstVal::F64(a)) => Ok((Ty::I64, ConstVal::I64(a as i64))),
                (a, b, _) => Err(err(format!("常量类型转换不支持 {} → {}", a.display(), b.display()))),
            }
        }
        _ => Err(err("常量表达式仅支持字面量、其他常量引用、一元/二元运算与数值类型转换".into())),
    }
}

/// 常量二元运算（整数溢出采用回绕语义，与运行时 i64 算术一致；除零/移位为常量期错误） | EN: Constant binary operations (integer overflow wraps like runtime i64 arithmetic; division by zero/shift errors are compile-time errors)
fn eval_const_bin(op: BinOp, l: ConstVal, r: ConstVal) -> Result<(Ty, ConstVal), String> {
    let m = "常量二元运算类型不匹配".to_string();
    match (op, l, r) {
        (BinOp::Add, ConstVal::I64(a), ConstVal::I64(b)) => Ok((Ty::I64, ConstVal::I64(a.wrapping_add(b)))),
        (BinOp::Sub, ConstVal::I64(a), ConstVal::I64(b)) => Ok((Ty::I64, ConstVal::I64(a.wrapping_sub(b)))),
        (BinOp::Mul, ConstVal::I64(a), ConstVal::I64(b)) => Ok((Ty::I64, ConstVal::I64(a.wrapping_mul(b)))),
        (BinOp::Div, ConstVal::I64(a), ConstVal::I64(b)) => {
            if b == 0 {
                return Err("常量除法除数为 0".into());
            }
            Ok((Ty::I64, ConstVal::I64(a.wrapping_div(b))))
        }
        (BinOp::Rem, ConstVal::I64(a), ConstVal::I64(b)) => {
            if b == 0 {
                return Err("常量取余除数为 0".into());
            }
            Ok((Ty::I64, ConstVal::I64(a.wrapping_rem(b))))
        }
        (BinOp::Add, ConstVal::F64(a), ConstVal::F64(b)) => Ok((Ty::F64, ConstVal::F64(a + b))),
        (BinOp::Sub, ConstVal::F64(a), ConstVal::F64(b)) => Ok((Ty::F64, ConstVal::F64(a - b))),
        (BinOp::Mul, ConstVal::F64(a), ConstVal::F64(b)) => Ok((Ty::F64, ConstVal::F64(a * b))),
        (BinOp::Div, ConstVal::F64(a), ConstVal::F64(b)) => Ok((Ty::F64, ConstVal::F64(a / b))),
        (BinOp::Add, ConstVal::Str(a), ConstVal::Str(b)) => {
            let mut s = a;
            s.push_str(&b);
            Ok((Ty::Str, ConstVal::Str(s)))
        }
        (BinOp::BitAnd, ConstVal::I64(a), ConstVal::I64(b)) => Ok((Ty::I64, ConstVal::I64(a & b))),
        (BinOp::BitOr, ConstVal::I64(a), ConstVal::I64(b)) => Ok((Ty::I64, ConstVal::I64(a | b))),
        (BinOp::BitXor, ConstVal::I64(a), ConstVal::I64(b)) => Ok((Ty::I64, ConstVal::I64(a ^ b))),
        (BinOp::Shl, ConstVal::I64(a), ConstVal::I64(b)) => {
            if !(0..64).contains(&b) {
                return Err("常量移位位数必须在 0..63 之间".into());
            }
            Ok((Ty::I64, ConstVal::I64(a.wrapping_shl(b as u32))))
        }
        (BinOp::Shr, ConstVal::I64(a), ConstVal::I64(b)) => {
            if !(0..64).contains(&b) {
                return Err("常量移位位数必须在 0..63 之间".into());
            }
            Ok((Ty::I64, ConstVal::I64(a.wrapping_shr(b as u32))))
        }
        (BinOp::Eq, ConstVal::I64(a), ConstVal::I64(b)) => Ok((Ty::Bool, ConstVal::Bool(a == b))),
        (BinOp::Ne, ConstVal::I64(a), ConstVal::I64(b)) => Ok((Ty::Bool, ConstVal::Bool(a != b))),
        (BinOp::Lt, ConstVal::I64(a), ConstVal::I64(b)) => Ok((Ty::Bool, ConstVal::Bool(a < b))),
        (BinOp::Le, ConstVal::I64(a), ConstVal::I64(b)) => Ok((Ty::Bool, ConstVal::Bool(a <= b))),
        (BinOp::Gt, ConstVal::I64(a), ConstVal::I64(b)) => Ok((Ty::Bool, ConstVal::Bool(a > b))),
        (BinOp::Ge, ConstVal::I64(a), ConstVal::I64(b)) => Ok((Ty::Bool, ConstVal::Bool(a >= b))),
        (BinOp::Eq, ConstVal::F64(a), ConstVal::F64(b)) => Ok((Ty::Bool, ConstVal::Bool(a == b))),
        (BinOp::Ne, ConstVal::F64(a), ConstVal::F64(b)) => Ok((Ty::Bool, ConstVal::Bool(a != b))),
        (BinOp::Lt, ConstVal::F64(a), ConstVal::F64(b)) => Ok((Ty::Bool, ConstVal::Bool(a < b))),
        (BinOp::Le, ConstVal::F64(a), ConstVal::F64(b)) => Ok((Ty::Bool, ConstVal::Bool(a <= b))),
        (BinOp::Gt, ConstVal::F64(a), ConstVal::F64(b)) => Ok((Ty::Bool, ConstVal::Bool(a > b))),
        (BinOp::Ge, ConstVal::F64(a), ConstVal::F64(b)) => Ok((Ty::Bool, ConstVal::Bool(a >= b))),
        (BinOp::Eq, ConstVal::Bool(a), ConstVal::Bool(b)) => Ok((Ty::Bool, ConstVal::Bool(a == b))),
        (BinOp::Ne, ConstVal::Bool(a), ConstVal::Bool(b)) => Ok((Ty::Bool, ConstVal::Bool(a != b))),
        (BinOp::Eq, ConstVal::Str(a), ConstVal::Str(b)) => Ok((Ty::Bool, ConstVal::Bool(a == b))),
        (BinOp::Ne, ConstVal::Str(a), ConstVal::Str(b)) => Ok((Ty::Bool, ConstVal::Bool(a != b))),
        (BinOp::And, ConstVal::Bool(a), ConstVal::Bool(b)) => Ok((Ty::Bool, ConstVal::Bool(a && b))),
        (BinOp::Or, ConstVal::Bool(a), ConstVal::Bool(b)) => Ok((Ty::Bool, ConstVal::Bool(a || b))),
        _ => Err(m),
    }
}

pub fn builtin_ty_sig(id: Builtin) -> (Vec<Ty>, Ty) {
    match id {
        Builtin::Print | Builtin::Println => (vec![Ty::Str], Ty::Unit),
        Builtin::PrintI64 | Builtin::PrintlnI64 => (vec![Ty::I64], Ty::Unit),
        Builtin::PrintlnF64 => (vec![Ty::F64], Ty::Unit),
        Builtin::Panic => (vec![Ty::Str], Ty::Never),
        Builtin::Target => (vec![], Ty::Str),
        Builtin::Stage => (vec![], Ty::I64),
        Builtin::Env => (vec![Ty::Str], Ty::Str),
        Builtin::StrFromI64 => (vec![Ty::I64], Ty::Str),
        Builtin::StrFromF64 => (vec![Ty::F64], Ty::Str),
        Builtin::SysExit => (vec![Ty::I64], Ty::Unit),
        Builtin::ReadFile => (vec![Ty::Str], Ty::Str),
        Builtin::WriteFile => (vec![Ty::Str, Ty::Str], Ty::I64),
        Builtin::TimeMs => (vec![], Ty::I64),
        Builtin::TcpConnect => (vec![Ty::Str, Ty::I64], Ty::I64),
        Builtin::TcpSend => (vec![Ty::I64, Ty::Str], Ty::I64),
        Builtin::TcpRecv => (vec![Ty::I64, Ty::I64], Ty::Str),
        Builtin::TcpClose => (vec![Ty::I64], Ty::I64),
        Builtin::TestBegin => (vec![Ty::Str], Ty::Unit),
        Builtin::TestEnd => (vec![], Ty::Unit),
        Builtin::StrByte => (vec![Ty::Str, Ty::I64], Ty::I64),
        Builtin::StrSlice => (vec![Ty::Str, Ty::I64, Ty::I64], Ty::Str),
        Builtin::StrOrd => (vec![Ty::Str, Ty::I64], Ty::I64),
    }
}

/// 语义分析入口 | EN: Semantic analysis entry point
pub fn check(modules: Vec<ModuleAst>, opts: &SemaOptions) -> Result<CheckedProgram, Vec<Diag>> {
    let mut errors: Vec<Diag> = Vec::new();
    let mut tables = Tables {
        structs: Vec::new(),
        struct_idx: HashMap::new(),
        enums: HashMap::new(),
        fns: HashMap::new(),
        fn_order: Vec::new(),
        aliases: HashMap::new(),
        mod_root: HashMap::new(),
        mod_exists: HashSet::new(),
        mod_keys: Vec::new(),
        consts: HashMap::new(),
        methods: HashMap::new(),
    };
    for m in &modules {
        let k = mkey(&m.path);
        tables.mod_exists.insert(k.clone());
        tables.mod_root.insert(k.clone(), m.root.clone());
        tables.mod_keys.push(k);
    }

    // 1. 处理 use 别名 | EN: 1. Process use aliases
    for m in &modules {
        let cur = mkey(&m.path);
        let amap = tables.aliases.entry(cur.clone()).or_default();
        if let Some((alias, target)) = &opts.implicit_alias {
            amap.insert(alias.clone(), target.clone());
        }
        for item in &m.ast.items {
            if let Item::Use(u) = item {
                if u.path.len() < 2 {
                    errors.push(Diag {
                        file: m.file.clone(),
                        line: u.line,
                        msg: format!("use 路径 `{}` 非法：需要 `use 分类::库名;` 形式", u.path.join("::")),
                    });
                    continue;
                }
                let target_key = mkey(&u.path);
                if !tables.mod_exists.contains(&target_key) {
                    errors.push(Diag {
                        file: m.file.clone(),
                        line: u.line,
                        msg: format!("use 引用了不存在的库 `{}`（请检查 li.toml 的 [deps] 与路径）", target_key),
                    });
                    continue;
                }
                let alias = u.path.last().unwrap().clone();
                if amap.contains_key(&alias) {
                    errors.push(Diag {
                        file: m.file.clone(),
                        line: u.line,
                        msg: format!("别名 `{}` 重复导入", alias),
                    });
                }
                amap.insert(alias, u.path.clone());
            }
        }
    }

    // 2. 收集结构体名称（先注册再解析字段类型，支持跨库引用） | EN: 2. Collect struct names (register first, then resolve field types; supports cross-library references)
    let mut struct_defs: Vec<(String, String, String, StructDecl)> = Vec::new(); // (canon, file, module_key, decl)
    let mut enum_defs: Vec<(String, String, String, EnumDecl)> = Vec::new(); // (canon, file, module_key, decl)
    // 2.0 先登记枚举规范名（结构体字段可以引用枚举，故须在字段类型解析前入表） | EN: 2.0 Register canonical enum names first (struct fields may reference enums, so they must enter the table before field type resolution)
    for m in &modules {
        let cur = mkey(&m.path);
        for item in &m.ast.items {
            if let Item::Enum(ed) = item {
                let canon = format!("{}::{}", cur, ed.name);
                if tables.enums.contains_key(&canon) || tables.struct_idx.contains_key(&canon) {
                    errors.push(Diag { file: m.file.clone(), line: ed.line, msg: format!("枚举 `{}` 重复定义", canon) });
                    continue;
                }
                tables.enums.insert(canon.clone(), EnumDef { variants: vec![], payloads: vec![] });
                enum_defs.push((canon, m.file.clone(), cur.clone(), ed.clone()));
            }
        }
    }
    for m in &modules {
        let cur = mkey(&m.path);
        for item in &m.ast.items {
            if let Item::Struct(sd) = item {
                if !cfg_enabled(&[], opts) {
                    continue;
                }
                let canon = format!("{}::{}", cur, sd.name);
                if tables.struct_idx.contains_key(&canon) {
                    errors.push(Diag { file: m.file.clone(), line: sd.line, msg: format!("结构体 `{}` 重复定义", canon) });
                    continue;
                }
                let idx = tables.structs.len();
                tables.structs.push(StructLayout { name: canon.clone(), fields: vec![] });
                tables.struct_idx.insert(canon.clone(), idx);
                struct_defs.push((canon, m.file.clone(), cur.clone(), sd.clone()));
            }
        }
    }
    // 解析字段类型 | EN: Resolve field type
    for (canon, file, cur, sd) in &struct_defs {
        let idx = tables.struct_idx[canon];
        let mut fields = Vec::new();
        let mut seen = HashSet::new();
        for (fname, fte) in &sd.fields {
            if !seen.insert(fname.clone()) {
                errors.push(Diag { file: file.clone(), line: sd.line, msg: format!("结构体 `{}` 字段 `{}` 重复", canon, fname) });
            }
            match tables.resolve_type(cur, fte) {
                Ok(t) => {
                    if let Ty::Struct(inner) = &t {
                        if inner == canon {
                            errors.push(Diag {
                                file: file.clone(),
                                line: sd.line,
                                msg: format!("结构体 `{}` 不能直接递归包含自身（M1 不支持无限大小类型）", canon),
                            });
                        }
                    }
                    fields.push((fname.clone(), t));
                }
                Err(e) => errors.push(Diag { file: file.clone(), line: sd.line, msg: e }),
            }
        }
        tables.structs[idx].fields = fields;
    }
    // 2.6 解析枚举变体与负载类型（M2：仅支持无负载变体，带负载变体如实拒绝） | EN: 2.6 Resolve enum variants and payload types (M2: payload-free variants only; reject payload variants truthfully)
    for (canon, file, cur, ed) in &enum_defs {
        if ed.variants.is_empty() {
            errors.push(Diag { file: file.clone(), line: ed.line, msg: format!("枚举 `{}` 至少需要一个变体", canon) });
            continue;
        }
        let mut variants: Vec<(String, i64)> = Vec::new();
        let mut payloads: Vec<Vec<Ty>> = Vec::new();
        let mut seen = HashSet::new();
        for (i, v) in ed.variants.iter().enumerate() {
            if !seen.insert(v.name.clone()) {
                errors.push(Diag { file: file.clone(), line: v.line, msg: format!("枚举 `{}` 变体 `{}` 重复", canon, v.name) });
            }
            if !v.payload.is_empty() {
                errors.push(Diag {
                    file: file.clone(),
                    line: v.line,
                    msg: format!("枚举 `{}` 的带负载变体 `{}` 尚未支持（M2 当前仅支持无负载变体，tag 化最小路径）", canon, v.name),
                });
                payloads.push(vec![]);
            } else {
                payloads.push(vec![]);
            }
            let _ = cur;
            variants.push((v.name.clone(), i as i64));
        }
        tables.enums.insert(canon.clone(), EnumDef { variants, payloads });
    }

    // 3. 收集函数签名 | EN: 3. Collect function signatures
    for m in &modules {
        let cur = mkey(&m.path);
        for item in &m.ast.items {
            if let Item::Fn(fd) = item {
                if !cfg_enabled(&fd.attrs, opts) {
                    continue;
                }
                let sym = format!("{}::{}", cur, fd.name);
                if tables.fns.contains_key(&sym) {
                    errors.push(Diag { file: m.file.clone(), line: fd.line, msg: format!("函数 `{}` 重复定义", sym) });
                    continue;
                }
                let mut params = Vec::new();
                let mut param_names = Vec::new();
                let mut seen = HashSet::new();
                for p in &fd.params {
                    if !seen.insert(p.name.clone()) {
                        errors.push(Diag { file: m.file.clone(), line: fd.line, msg: format!("函数 `{}` 参数 `{}` 重复", sym, p.name) });
                    }
                    match tables.resolve_type(&cur, &p.ty) {
                        Ok(t) => params.push(t),
                        Err(e) => {
                            errors.push(Diag { file: m.file.clone(), line: fd.line, msg: e });
                            params.push(Ty::Unit);
                        }
                    }
                    param_names.push(p.name.clone());
                }
                let ret = match &fd.ret {
                    None => Ty::Unit,
                    Some(te) => match tables.resolve_type(&cur, te) {
                        Ok(t) => {
                            if matches!(t, Ty::Ref(_) | Ty::RefMut(_)) {
                                errors.push(Diag {
                                    file: m.file.clone(),
                                    line: fd.line,
                                    msg: format!("函数 `{}` 不能返回借用类型（M1 不支持生命周期标注）", sym),
                                });
                            }
                            t
                        }
                        Err(e) => {
                            errors.push(Diag { file: m.file.clone(), line: fd.line, msg: e });
                            Ty::Unit
                        }
                    },
                };
                let is_test = fd.attrs.iter().any(|a| a.name == "test");
                if is_test {
                    if !params.is_empty() || ret != Ty::Unit {
                        errors.push(Diag {
                            file: m.file.clone(),
                            line: fd.line,
                            msg: format!("测试函数 `{}` 必须无参数且返回 ()", fd.name),
                        });
                    }
                }
                if fd.is_unsafe && fd.is_pub && !opts.unsafe_registry.contains(&sym) {
                    errors.push(Diag {
                        file: m.file.clone(),
                        line: fd.line,
                        msg: format!(
                            "公开不安全函数 `{}` 未在 audit/unsafe_registry.toml 登记（规范要求：公开不安全函数必须登记）",
                            sym
                        ),
                    });
                }
                tables.fn_order.push(sym.clone());
                tables.fns.insert(
                    sym.clone(),
                    FnSig {
                        sym: sym.clone(),
                        params,
                        ret,
                        is_unsafe: fd.is_unsafe,
                        is_pub: fd.is_pub,
                        is_test,
                        module_path: m.path.clone(),
                        name: fd.name.clone(),
                        file: m.file.clone(),
                        line: fd.line,
                        param_names,
                        decl: fd.clone(),
                        module_key: cur.clone(),
                        self_kind: None,
                        impl_type: None,
                    },
                );
            }
        }
    }
    // 3.2 收集 impl 块内的方法与关联函数（M2） | EN: 3.2 Collect methods and associated functions in impl blocks (M2)
    let mut impl_entries: Vec<(String, String, String, ImplDecl)> = Vec::new();
    for m in &modules {
        let cur = mkey(&m.path);
        for item in &m.ast.items {
            if let Item::Impl(id) = item {
                impl_entries.push((m.file.clone(), cur.clone(), m.path.iter().cloned().collect::<Vec<_>>().join("::"), id.clone()));
            }
        }
    }
    for (file, cur, _mk, id) in &impl_entries {
        let target_canon = match tables.resolve_struct(cur, &id.target) {
            Some(c) => c,
            None => match tables.resolve_enum(cur, &id.target) {
                Some(c) => c,
                None => {
                    errors.push(Diag {
                        file: file.clone(),
                        line: id.line,
                        msg: format!("impl 的目标类型 `{}` 不存在（必须是本工程已声明的结构体或枚举）", id.target.join("::")),
                    });
                    continue;
                }
            },
        };
        let self_ty = if tables.struct_idx.contains_key(&target_canon) {
            Ty::Struct(target_canon.clone())
        } else {
            Ty::Enum(target_canon.clone())
        };
        for fd in &id.fns {
            let sym = format!("{}::{}", target_canon, fd.name);
            if tables.fns.contains_key(&sym) {
                errors.push(Diag { file: file.clone(), line: fd.line, msg: format!("方法/关联函数 `{}` 重复定义", sym) });
                continue;
            }
            if !cfg_enabled(&fd.attrs, opts) {
                continue;
            }
            let mut params = Vec::new();
            let mut param_names = Vec::new();
            if let Some(sk) = fd.self_kind {
                if fd.attrs.iter().any(|a| a.name == "test") {
                    errors.push(Diag { file: file.clone(), line: fd.line, msg: format!("方法 `{}` 不支持 #[test]", sym) });
                }
                if sk == SelfKind::RefMut {
                    errors.push(Diag {
                        file: file.clone(),
                        line: fd.line,
                        msg: format!("暂不支持 `&mut self` 方法 `{}`（M2 仅支持 `self` 按值与 `&self` 只读借用）", sym),
                    });
                    continue;
                }
                let pty = match sk {
                    SelfKind::Value => self_ty.clone(),
                    SelfKind::Ref => Ty::Ref(Box::new(self_ty.clone())),
                    SelfKind::RefMut => Ty::RefMut(Box::new(self_ty.clone())),
                };
                params.push(pty);
                param_names.push("self".to_string());
            }
            let mut seen = HashSet::new();
            for p in &fd.params {
                if !seen.insert(p.name.clone()) {
                    errors.push(Diag { file: file.clone(), line: fd.line, msg: format!("函数 `{}` 参数 `{}` 重复", sym, p.name) });
                }
                match tables.resolve_type(cur, &p.ty) {
                    Ok(t) => params.push(t),
                    Err(e) => {
                        errors.push(Diag { file: file.clone(), line: fd.line, msg: e });
                        params.push(Ty::Unit);
                    }
                }
                param_names.push(p.name.clone());
            }
            let ret = match &fd.ret {
                None => Ty::Unit,
                Some(te) => match tables.resolve_type(cur, te) {
                    Ok(t) => {
                        if matches!(t, Ty::Ref(_) | Ty::RefMut(_)) {
                            errors.push(Diag {
                                file: file.clone(),
                                line: fd.line,
                                msg: format!("方法 `{}` 不能返回借用类型（M1 不支持生命周期标注）", sym),
                            });
                        }
                        t
                    }
                    Err(e) => {
                        errors.push(Diag { file: file.clone(), line: fd.line, msg: e });
                        Ty::Unit
                    }
                },
            };
            if fd.is_unsafe && fd.is_pub && !opts.unsafe_registry.contains(&sym) {
                errors.push(Diag {
                    file: file.clone(),
                    line: fd.line,
                    msg: format!("公开不安全函数 `{}` 未在 audit/unsafe_registry.toml 登记（规范要求：公开不安全函数必须登记）", sym),
                });
            }
            tables.methods.entry(target_canon.clone()).or_default().insert(fd.name.clone(), sym.clone());
            tables.fn_order.push(sym.clone());
            tables.fns.insert(
                sym.clone(),
                FnSig {
                    sym: sym.clone(),
                    params,
                    ret,
                    is_unsafe: fd.is_unsafe,
                    is_pub: fd.is_pub,
                    is_test: false,
                    module_path: Vec::new(),
                    name: fd.name.clone(),
                    file: file.clone(),
                    line: fd.line,
                    param_names,
                    decl: fd.clone(),
                    module_key: cur.clone(),
                    self_kind: fd.self_kind,
                    impl_type: Some(target_canon.clone()),
                },
            );
        }
    }
    // 3.5 收集并求值常量项（M2 `const`） | EN: 3.5 Collect and evaluate constant items (M2 `const`)
    let mut pending_consts: Vec<(String, String, String, ConstDecl)> = Vec::new();
    for m in &modules {
        let cur = mkey(&m.path);
        for item in &m.ast.items {
            if let Item::Const(cd) = item {
                let canon = format!("{}::{}", cur, cd.name);
                if tables.consts.contains_key(&canon) || pending_consts.iter().any(|(c, ..)| c == &canon) {
                    errors.push(Diag { file: m.file.clone(), line: cd.line, msg: format!("常量 `{}` 重复定义", canon) });
                    continue;
                }
                pending_consts.push((canon, m.file.clone(), cur.clone(), cd.clone()));
            }
        }
    }
    // 固定点迭代：允许常量互相引用（不依赖定义顺序），循环依赖在收敛后报错 | EN: Fixed-point iteration: allow constants to reference each other regardless of definition order; report cycles after convergence fails
    loop {
        let mut progressed = false;
        let mut rest: Vec<(String, String, String, ConstDecl)> = Vec::new();
        for (canon, file, cur, cd) in pending_consts {
            match eval_const_expr(&cd.expr, &cur, &tables) {
                Ok((ty, val)) => {
                    let final_ty = match &cd.ty {
                        Some(te) => match tables.resolve_type(&cur, te) {
                            Ok(want) => {
                                if want != ty {
                                    errors.push(Diag {
                                        file: file.clone(),
                                        line: cd.line,
                                        msg: format!(
                                            "常量 `{}` 的类型标注 `{}` 与初值类型 `{}` 不一致",
                                            cd.name, want.display(), ty.display()
                                        ),
                                    });
                                }
                                want
                            }
                            Err(e) => {
                                errors.push(Diag { file: file.clone(), line: cd.line, msg: e });
                                ty
                            }
                        },
                        None => ty,
                    };
                    tables.consts.insert(canon, (final_ty, val));
                    progressed = true;
                }
                Err((_line, msg)) if msg.starts_with("未定义") => rest.push((canon, file, cur, cd)),
                Err((line, msg)) => {
                    errors.push(Diag { file: file.clone(), line, msg: format!("常量 `{}` 求值失败：{}", cd.name, msg) });
                }
            }
        }
        pending_consts = rest;
        if !progressed {
            break;
        }
    }
    for (canon, file, _cur, cd) in pending_consts {
        errors.push(Diag {
            file,
            line: cd.line,
            msg: format!("常量 `{}` 求值失败：引用了未定义或循环依赖的常量（{}）", cd.name, canon),
        });
    }
    if !errors.is_empty() {
        return Err(errors);
    }

    // 4. 逐函数检查函数体并生成 LIR | EN: 4. Check each function body and generate LIR
    let mut funcs: Vec<LirFunc> = Vec::new();
    let mut audits: Vec<UnsafeEntry> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();
    let mut tests: Vec<String> = Vec::new();
    for sym in tables.fn_order.clone() {
        let sig = tables.fns.get(&sym).unwrap().clone();
        let mut fc = FnChecker::new(&tables, opts, &sig);
        match fc.check_body() {
            Ok(mut out) => {
                funcs.push(out.func);
                audits.append(&mut out.audits);
                warnings.append(&mut out.warnings);
                if sig.is_test {
                    tests.push(sym.clone());
                }
            }
            Err(d) => errors.push(d),
        }
    }
    if !errors.is_empty() {
        return Err(errors);
    }

    // 5. 确定入口 | EN: 5. Determine the entry point
    let mut entry = None;
    let main_key = mkey(&["main".to_string()]);
    let main_sym = format!("{}::main", main_key);
    if let Some(s) = tables.fns.get(&main_sym) {
        if s.module_key == main_key && s.name == "main" {
            if !s.params.is_empty() {
                return Err(vec![Diag { file: s.file.clone(), line: s.line, msg: "main 函数不能有参数".into() }]);
            }
            if s.ret != Ty::I64 && s.ret != Ty::Unit {
                return Err(vec![Diag { file: s.file.clone(), line: s.line, msg: "main 函数只能返回 () 或 i64".into() }]);
            }
            entry = Some(main_sym.clone());
        }
    }
    if !opts.test_build && !opts.lib_mode && entry.is_none() {
        return Err(vec![Diag { file: "main.li".into(), line: 1, msg: "找不到入口函数 `fn main()`".into() }]);
    }
    if opts.test_build && tests.is_empty() {
        return Err(vec![Diag {
            file: modules.first().map(|m| m.file.clone()).unwrap_or_default(),
            line: 1,
            msg: "测试构建中没有任何 `#[test]` 函数".into(),
        }]);
    }

    Ok(CheckedProgram {
        funcs,
        structs: tables.structs,
        tests,
        audits,
        warnings,
        entry,
        test_build: opts.test_build,
    })
}

// ============================ 单函数检查与降级 ============================ | EN: per-function checking and lowering

struct LocalVar {
    name: String,
    ty: Ty,
    mutable: bool,
    vreg: VReg,
    moved: bool,
    depth: u32,
    #[allow(dead_code)] // 参数标记保留用于后续借用/移动诊断扩展 | EN: Parameter flags retained for future borrow/move diagnostics
    is_param: bool,
    /// 若该局部是 `let r = &mut x;` 的可变借用绑定，记录源局部下标（用于 `*r` 读/写静态解析） | EN: If the local is a mutable-borrow binding `let r = &mut x;`, record the source local index (for static `*r` read/write resolution)
    ref_source: Option<usize>,
}

struct Loan {
    source: usize,
    borrower: usize,
    depth: u32,
    /// 是否为独占可变借用（`&mut`） | EN: Whether this is an exclusive mutable borrow (`&mut`)
    mutable: bool,
}

struct LoopCtx {
    break_label: u32,
    continue_label: u32,
    break_used: bool,
}

#[derive(Clone)]
struct Val {
    vreg: VReg,
    ty: Ty,
}

struct FnOut {
    func: LirFunc,
    audits: Vec<UnsafeEntry>,
    warnings: Vec<String>,
}

struct FnChecker<'a> {
    t: &'a Tables,
    opts: &'a SemaOptions,
    sig: &'a FnSig,
    module: String,
    file: String,
    ret: Ty,
    locals: Vec<LocalVar>,
    loans: Vec<Loan>,
    depth: u32,
    next_vreg: u32,
    next_label: u32,
    insts: Vec<LInst>,
    loop_stack: Vec<LoopCtx>,
    terminated: bool,
    unsafe_depth: u32,
    unsafe_ops: Vec<Vec<String>>,
    audits: Vec<UnsafeEntry>,
    warnings: Vec<String>,
}

impl<'a> FnChecker<'a> {
    fn new(t: &'a Tables, opts: &'a SemaOptions, sig: &'a FnSig) -> FnChecker<'a> {
        FnChecker {
            t,
            opts,
            sig,
            module: sig.module_key.clone(),
            file: sig.file.clone(),
            ret: sig.ret.clone(),
            locals: Vec::new(),
            loans: Vec::new(),
            depth: 1,
            next_vreg: 0,
            next_label: 0,
            insts: Vec::new(),
            loop_stack: Vec::new(),
            terminated: false,
            unsafe_depth: 0,
            unsafe_ops: Vec::new(),
            audits: Vec::new(),
            warnings: Vec::new(),
        }
    }

    fn err(&self, line: u32, msg: impl Into<String>) -> Diag {
        Diag { file: self.file.clone(), line, msg: msg.into() }
    }

    /// 把常量值装载到新的虚拟寄存器（M2 `const` 内联展开，每次使用都独立装载，str 常量可安全重复使用） | EN: Load a constant value into a fresh vreg (M2 `const` inline expansion; each use loads independently so str constants can be reused safely)
    fn emit_const_val(&mut self, ty: Ty, val: ConstVal) -> Val {
        let dst = self.temp();
        self.emit(LInst::Const { dst, val });
        Val { vreg: dst, ty }
    }

    fn temp(&mut self) -> VReg {
        let v = self.next_vreg;
        self.next_vreg += 1;
        v
    }

    fn label(&mut self) -> u32 {
        let l = self.next_label;
        self.next_label += 1;
        l
    }

    fn emit(&mut self, i: LInst) {
        self.insts.push(i);
    }

    fn find_local(&self, name: &str) -> Option<usize> {
        self.locals.iter().rposition(|v| v.name == name)
    }

    fn enter_scope(&mut self) {
        self.depth += 1;
    }

    fn exit_scope(&mut self) {
        self.depth -= 1;
        let d = self.depth;
        while let Some(last) = self.locals.last() {
            if last.depth > d {
                self.locals.pop();
            } else {
                break;
            }
        }
        let n = self.locals.len();
        self.loans.retain(|l| l.borrower < n && l.source < n);
    }

    /// 若 local 正被有效借用则报错（借用作用域 = 借用者所在词法作用域） | EN: Error if local is actively borrowed (borrow scope = lexical scope of the borrower)
    fn check_not_borrowed(&self, idx: usize, line: u32, action: &str) -> Result<(), Diag> {
        if let Some(l) = self.loans.iter().find(|l| l.source == idx) {
            return Err(self.err(
                line,
                format!(
                    "借用检查失败：变量 `{}` 正被 `{}` 借用（作用域深度 {}），借用期间不能{}",
                    self.locals[idx].name, self.locals[l.borrower].name, l.depth, action
                ),
            ));
        }
        Ok(())
    }

    /// 若 local 正被独占可变借用则报错（可变借用期间禁止直接读/写源变量） | EN: Error if local is under an active exclusive mutable borrow (source cannot be directly read/written while borrowed mutably)
    fn check_not_mut_borrowed(&self, idx: usize, line: u32, action: &str) -> Result<(), Diag> {
        if let Some(l) = self.loans.iter().find(|l| l.source == idx && l.mutable) {
            return Err(self.err(
                line,
                format!(
                    "借用检查失败：变量 `{}` 正被 `{}` 可变借用（作用域深度 {}），独占借用期间不能{}（请通过引用 `*{}` 访问）",
                    self.locals[idx].name, self.locals[l.borrower].name, l.depth, action, self.locals[l.borrower].name
                ),
            ));
        }
        Ok(())
    }

    /// 共享借用 `&x` 的源检查：可变借用存活期间禁止再取共享借用 | EN: Source check for shared borrow `&x`: taking another shared borrow while a mutable borrow is live is forbidden
    fn check_share_borrow_allowed(&self, idx: usize, line: u32) -> Result<(), Diag> {
        if let Some(l) = self.loans.iter().find(|l| l.source == idx && l.mutable) {
            return Err(self.err(
                line,
                format!(
                    "借用检查失败：变量 `{}` 正被 `{}` 可变借用（作用域深度 {}），可变借用期间不能取共享借用",
                    self.locals[idx].name, self.locals[l.borrower].name, l.depth
                ),
            ));
        }
        Ok(())
    }

    /// 可变借用 `&mut x` 的源检查：要求 let mut、未移动、当前没有任何活跃借用 | EN: Source check for mutable borrow `&mut x`: requires let mut, not moved, and no active borrows
    fn check_mut_borrow_allowed(&self, idx: usize, line: u32, action: &str) -> Result<(), Diag> {
        let name = &self.locals[idx].name;
        if self.locals[idx].moved {
            return Err(self.err(line, format!("所有权错误：变量 `{}` 已被移动，不能{}", name, action)));
        }
        if matches!(self.locals[idx].ty, Ty::Ref(_) | Ty::RefMut(_)) {
            return Err(self.err(line, "不支持对借用变量再次取借用"));
        }
        if !self.locals[idx].mutable {
            return Err(self.err(line, format!("不可变变量 `{}` 不能取 `&mut`（需要 let mut）", name)));
        }
        if let Some(l) = self.loans.iter().find(|l| l.source == idx) {
            let kind = if l.mutable { "可变借用" } else { "共享借用" };
            return Err(self.err(
                line,
                format!(
                    "借用检查失败：变量 `{}` 正被 `{}` {}（作用域深度 {}），借用存活期间不能{}（独占借用要求无其他活跃借用）",
                    name, self.locals[l.borrower].name, kind, l.depth, action
                ),
            ));
        }
        Ok(())
    }

    /// 移动状态快照与恢复（M2：分支敏感移动分析） | EN: Move-state snapshot and restore (M2: branch-sensitive move analysis)
    fn snapshot_moved(&self) -> Vec<bool> {
        self.locals.iter().map(|l| l.moved).collect()
    }

    fn restore_moved(&mut self, snap: &[bool]) {
        for (l, m) in self.locals.iter_mut().zip(snap.iter()) {
            l.moved = *m;
        }
    }

    /// 合并多个非终结分支的移动状态（保守并集：任一分支移动即标记移动） | EN: Merge move states of multiple non-terminating branches (conservative union: moved in any branch means moved)
    fn merge_moved_union(&mut self, states: &[Vec<bool>]) {
        if states.is_empty() {
            return;
        }
        let mut merged = states[0].clone();
        for st in &states[1..] {
            for (m, v) in merged.iter_mut().zip(st.iter()) {
                *m = *m || *v;
            }
        }
        self.restore_moved(&merged);
    }

    fn check_body(&mut self) -> Result<FnOut, Diag> {
        // 参数占用 vreg 0..n | EN: Parameters occupy vreg 0..n
        for (i, t) in self.sig.params.iter().enumerate() {
            let v = self.next_vreg;
            self.next_vreg += 1;
            debug_assert_eq!(v as usize, i);
            self.locals.push(LocalVar { ref_source: None,
                name: self.sig.param_names[i].clone(),
                ty: t.clone(),
                mutable: false,
                vreg: v,
                moved: false,
                depth: self.depth,
                is_param: true,
            });
        }
        let body = &self.sig.decl.body;
        let val = self.block(body)?;
        if !self.terminated {
            match &val.ty {
                Ty::Unit => self.emit(LInst::Return(None)),
                t if *t == self.ret => self.emit(LInst::Return(Some(val.vreg))),
                Ty::Never => {}
                other => {
                    return Err(self.err(
                        self.sig.line,
                        format!(
                            "函数 `{}` 返回类型不匹配：期望 {}，实际 {}",
                            self.sig.name,
                            self.ret.display(),
                            other.display()
                        ),
                    ))
                }
            }
        }
        let insts = std::mem::take(&mut self.insts);
        Ok(FnOut {
            func: LirFunc {
                sym: self.sig.sym.clone(),
                params: self.sig.params.clone(),
                ret: self.ret.clone(),
                vreg_count: self.next_vreg,
                insts,
                is_test: self.sig.is_test,
                file: self.file.clone(),
                line: self.sig.line,
            },
            audits: std::mem::take(&mut self.audits),
            warnings: std::mem::take(&mut self.warnings),
        })
    }

    fn block(&mut self, b: &Block) -> Result<Val, Diag> {
        self.enter_scope();
        for st in &b.stmts {
            if self.terminated {
                break;
            }
            self.stmt(st)?;
        }
        let val = if let Some(tail) = &b.tail {
            if self.terminated {
                Val { vreg: 0, ty: Ty::Never }
            } else {
                self.expr(tail)?
            }
        } else if self.terminated {
            Val { vreg: 0, ty: Ty::Never }
        } else {
            Val { vreg: 0, ty: Ty::Unit }
        };
        self.exit_scope();
        Ok(val)
    }

    fn stmt(&mut self, st: &Stmt) -> Result<(), Diag> {
        match st {
            Stmt::Let { name, mutable, ty, init, line } => {
                let annotated = match ty {
                    Some(te) => Some(self.t.resolve_type(&self.module, te).map_err(|e| self.err(*line, e))?),
                    None => None,
                };
                // 借用绑定：`let r = &x;` / `let r: &T = &x;` | EN: borrow binding: `let r = &x;` / `let r: &T = &x;`
                if let ExprKind::Ref(inner) = &init.kind {
                    let v = self.lower_ref_operand(inner)?;
                    if matches!(v.ty, Ty::Ref(_) | Ty::RefMut(_)) {
                        return Err(self.err(*line, "不支持对借用再次取借用"));
                    }
                    let rty = Ty::Ref(Box::new(v.ty.clone()));
                    if let Some(a) = &annotated {
                        if *a != rty {
                            return Err(self.err(
                                *line,
                                format!("let 类型不匹配：标注 {}，实际 {}", a.display(), rty.display()),
                            ));
                        }
                    }
                    let dst = self.temp();
                    self.emit(LInst::Copy { dst, src: v.vreg });
                    // 记录借用：源必须是局部变量 | EN: Record borrow: source must be a local variable
                    let source_idx = match &inner.kind {
                        ExprKind::Ident(n) => self.find_local(n),
                        _ => None,
                    };
                    let borrower_idx = self.locals.len();
                    self.locals.push(LocalVar { ref_source: None,
                        name: name.clone(),
                        ty: rty,
                        mutable: *mutable,
                        vreg: dst,
                        moved: false,
                        depth: self.depth,
                        is_param: false,
                    });
                    if let Some(si) = source_idx {
                        self.loans.push(Loan { source: si, borrower: borrower_idx, depth: self.depth, mutable: false });
                    }
                    return Ok(());
                }
                // 可变借用绑定：`let r = &mut x;`（M2：独占借用，仅支持直接借用可变局部变量） | EN: Mutable borrow binding: `let r = &mut x;` (M2: exclusive borrow, only direct borrow of mutable locals)
                if let ExprKind::RefMut(inner) = &init.kind {
                    let src_idx = match &inner.kind {
                        ExprKind::Ident(n) => self
                            .find_local(n)
                            .ok_or_else(|| self.err(*line, format!("未定义的变量 `{}`", n)))?,
                        _ => return Err(self.err(*line, "可变借用 `&mut` 目前仅支持直接借用局部变量")),
                    };
                    self.check_mut_borrow_allowed(src_idx, *line, "取可变借用")?;
                    let vty = self.locals[src_idx].ty.clone();
                    let src_vreg = self.locals[src_idx].vreg;
                    let rty = Ty::RefMut(Box::new(vty));
                    if let Some(a) = &annotated {
                        if *a != rty {
                            return Err(self.err(
                                *line,
                                format!("let 类型不匹配：标注 {}，实际 {}", a.display(), rty.display()),
                            ));
                        }
                    }
                    let dst = self.temp();
                    self.emit(LInst::Copy { dst, src: src_vreg });
                    let borrower_idx = self.locals.len();
                    self.locals.push(LocalVar { ref_source: Some(src_idx),
                        name: name.clone(),
                        ty: rty,
                        mutable: *mutable,
                        vreg: dst,
                        moved: false,
                        depth: self.depth,
                        is_param: false,
                    });
                    self.loans.push(Loan { source: src_idx, borrower: borrower_idx, depth: self.depth, mutable: true });
                    return Ok(());
                }
                let v = self.expr(init)?;
                if let Some(a) = &annotated {
                    if v.ty != Ty::Never && *a != v.ty {
                        return Err(self.err(
                            *line,
                            format!("let 类型不匹配：标注 {}，实际 {}", a.display(), v.ty.display()),
                        ));
                    }
                }
                let dst = self.temp();
                if v.ty != Ty::Never {
                    self.emit(LInst::Copy { dst, src: v.vreg });
                }
                let final_ty = annotated.unwrap_or(v.ty.clone());
                self.locals.push(LocalVar { ref_source: None,
                    name: name.clone(),
                    ty: final_ty,
                    mutable: *mutable,
                    vreg: dst,
                    moved: false,
                    depth: self.depth,
                    is_param: false,
                });
                Ok(())
            }
            Stmt::Assign { target, op, value, line } => self.assign(target, *op, value, *line),
            Stmt::For { var, iterable, body, line } => self.for_stmt(var, iterable, body, *line),
            Stmt::ExprStmt(e) => {
                let v = self.expr(e)?;
                if v.ty == Ty::Never {
                    self.terminated = true;
                }
                Ok(())
            }
        }
    }

    /// `for x in 数组 { ... }`（移动数组进入循环，按索引遍历）与 `for i in a..b { ... }`（左闭右开） | EN: `for x in array { ... }` (moves array into loop, iterates by index) and `for i in a..b { ... }` (half-open range)
    fn for_stmt(&mut self, var: &str, iterable: &Expr, body: &Block, line: u32) -> Result<(), Diag> {
        if let ExprKind::Range(se, ee) = &iterable.kind {
            let sv = self.expr(se)?;
            let ev = self.expr(ee)?;
            if sv.ty != Ty::I64 && sv.ty != Ty::Never {
                return Err(self.err(line, "for 区间起点必须是 i64"));
            }
            if ev.ty != Ty::I64 && ev.ty != Ty::Never {
                return Err(self.err(line, "for 区间终点必须是 i64"));
            }
            let cur = self.temp();
            self.emit(LInst::Copy { dst: cur, src: sv.vreg });
            let cond_l = self.label();
            let step_l = self.label();
            let end_l = self.label();
            self.emit(LInst::Label(cond_l));
            let cmp = self.temp();
            self.emit(LInst::Bin { op: LBinOp::LtI, dst: cmp, a: cur, b: ev.vreg });
            self.emit(LInst::JumpIfFalse { cond: cmp, target: end_l });
            self.enter_scope();
            let xv = self.temp();
            self.emit(LInst::Copy { dst: xv, src: cur });
            self.locals.push(LocalVar { ref_source: None,
                name: var.to_string(),
                ty: Ty::I64,
                mutable: false,
                vreg: xv,
                moved: false,
                depth: self.depth,
                is_param: false,
            });
            self.loop_stack.push(LoopCtx { break_label: end_l, continue_label: step_l, break_used: true });
            self.terminated = false;
            let pre = self.snapshot_moved();
            let _ = self.block(body)?;
            let post = self.snapshot_moved();
            self.merge_moved_union(&[pre, post]);
            self.loop_stack.pop();
            self.exit_scope();
            if !self.terminated {
                self.emit(LInst::Jump(step_l));
            }
            self.emit(LInst::Label(step_l));
            let one = self.temp();
            self.emit(LInst::Const { dst: one, val: ConstVal::I64(1) });
            let nxt = self.temp();
            self.emit(LInst::Bin { op: LBinOp::AddI, dst: nxt, a: cur, b: one });
            self.emit(LInst::Copy { dst: cur, src: nxt });
            self.emit(LInst::Jump(cond_l));
            self.emit(LInst::Label(end_l));
            self.terminated = false;
            return Ok(());
        }
        let it = self.expr(iterable)?;
        let elem = match &it.ty {
            Ty::Array(t) => (**t).clone(),
            other => {
                return Err(self.err(
                    line,
                    format!("for 循环的迭代对象必须是数组或 `a..b` 区间，实际为 {}", other.display()),
                ))
            }
        };
        let idx = self.temp();
        self.emit(LInst::Const { dst: idx, val: ConstVal::I64(0) });
        let len = self.temp();
        self.emit(LInst::ArrLen { dst: len, arr: it.vreg });
        let cond_l = self.label();
        let step_l = self.label();
        let end_l = self.label();
        self.emit(LInst::Label(cond_l));
        let cmp = self.temp();
        self.emit(LInst::Bin { op: LBinOp::LtI, dst: cmp, a: idx, b: len });
        self.emit(LInst::JumpIfFalse { cond: cmp, target: end_l });
        self.enter_scope();
        let xv = self.temp();
        self.emit(LInst::ArrGet { dst: xv, arr: it.vreg, idx });
        self.locals.push(LocalVar { ref_source: None,
            name: var.to_string(),
            ty: elem,
            mutable: false,
            vreg: xv,
            moved: false,
            depth: self.depth,
            is_param: false,
        });
        self.loop_stack.push(LoopCtx { break_label: end_l, continue_label: step_l, break_used: true });
        self.terminated = false;
        let pre = self.snapshot_moved();
        let _ = self.block(body)?;
        let post = self.snapshot_moved();
        self.merge_moved_union(&[pre, post]);
        self.loop_stack.pop();
        self.exit_scope();
        if !self.terminated {
            self.emit(LInst::Jump(step_l));
        }
        self.emit(LInst::Label(step_l));
        let one = self.temp();
        self.emit(LInst::Const { dst: one, val: ConstVal::I64(1) });
        let nxt = self.temp();
        self.emit(LInst::Bin { op: LBinOp::AddI, dst: nxt, a: idx, b: one });
        self.emit(LInst::Copy { dst: idx, src: nxt });
        self.emit(LInst::Jump(cond_l));
        self.emit(LInst::Label(end_l));
        self.terminated = false;
        Ok(())
    }

    fn assign(&mut self, target: &Expr, op: AssignOp, value: &Expr, line: u32) -> Result<(), Diag> {
        match &target.kind {
            ExprKind::Ident(name) => {
                let idx = self.find_local(name).ok_or_else(|| self.err(line, format!("赋值目标 `{}` 未定义", name)))?;
                if !self.locals[idx].mutable {
                    return Err(self.err(line, format!("不可变变量 `{}` 不能被赋值", name)));
                }
                if matches!(self.locals[idx].ty, Ty::Ref(_) | Ty::RefMut(_)) {
                    return Err(self.err(line, "借用变量不能被重新赋值"));
                }
                self.check_not_borrowed(idx, line, "重新赋值")?;
                let lty = self.locals[idx].ty.clone();
                let lv = self.locals[idx].vreg;
                let rhs = if op == AssignOp::Set {
                    let v = self.expr(value)?;
                    if v.ty != Ty::Never && v.ty != lty {
                        return Err(self.err(
                            line,
                            format!("赋值类型不匹配：变量 `{}` 为 {}，右侧为 {}", name, lty.display(), v.ty.display()),
                        ));
                    }
                    v.vreg
                } else {
                    let cur = Val { vreg: lv, ty: lty.clone() };
                    let bin = self.compound_binop(cur, op, value, line)?;
                    bin
                };
                self.emit(LInst::Copy { dst: lv, src: rhs });
                self.locals[idx].moved = false;
                Ok(())
            }
            ExprKind::Field(base, fname) => {
                let (idx, sty) = self.assign_base_local(base, line, "修改字段")?;
                let si = match &sty {
                    Ty::Struct(s) => *self.t.struct_idx.get(s).ok_or_else(|| self.err(line, "未知结构体"))?,
                    _ => return Err(self.err(line, "只有结构体变量可以修改字段")),
                };
                let (fidx, fty) = self.t.structs[si]
                    .fields
                    .iter()
                    .enumerate()
                    .find(|(_, (n, _))| n == fname)
                    .map(|(i, (_, t))| (i as u32, t.clone()))
                    .ok_or_else(|| self.err(line, format!("结构体 `{}` 没有字段 `{}`", self.t.structs[si].name, fname)))?;
                let st_ty = self.t.structs[si].name.clone();
                let base_vreg = self.locals[idx].vreg;
                let rhs = if op == AssignOp::Set {
                    let v = self.expr(value)?;
                    if v.ty != Ty::Never && v.ty != fty {
                        return Err(self.err(line, format!("字段 `{}` 类型不匹配：期望 {}，实际 {}", fname, fty.display(), v.ty.display())));
                    }
                    v.vreg
                } else {
                    let tmp = self.temp();
                    self.emit(LInst::FieldGet { dst: tmp, st: base_vreg, sty: st_ty.clone(), idx: fidx });
                    let cur = Val { vreg: tmp, ty: fty.clone() };
                    self.compound_binop(cur, op, value, line)?
                };
                self.emit(LInst::FieldSet { st: base_vreg, sty: st_ty, idx: fidx, val: rhs });
                Ok(())
            }
            ExprKind::Index(base, idxe) => {
                let (idx, aty) = self.assign_base_local(base, line, "修改数组元素")?;
                let elem = match &aty {
                    Ty::Array(t) => (**t).clone(),
                    _ => return Err(self.err(line, "只有数组变量可以按索引赋值")),
                };
                let iv = self.expr(idxe)?;
                if iv.ty != Ty::I64 && iv.ty != Ty::Never {
                    return Err(self.err(line, "数组下标必须是 i64"));
                }
                let arr_vreg = self.locals[idx].vreg;
                let rhs = if op == AssignOp::Set {
                    let v = self.expr(value)?;
                    if v.ty != Ty::Never && v.ty != elem {
                        return Err(self.err(line, format!("数组元素类型不匹配：期望 {}，实际 {}", elem.display(), v.ty.display())));
                    }
                    v.vreg
                } else {
                    let tmp = self.temp();
                    self.emit(LInst::ArrGet { dst: tmp, arr: arr_vreg, idx: iv.vreg });
                    let cur = Val { vreg: tmp, ty: elem.clone() };
                    self.compound_binop(cur, op, value, line)?
                };
                self.emit(LInst::ArrSet { arr: arr_vreg, idx: iv.vreg, val: rhs });
                Ok(())
            }
            ExprKind::Deref(inner) => {
                // `*r = v` / `*r += v`：仅支持函数内 `let r = &mut x;` 的局部可变借用，静态解析到源局部变量写回 | EN: `*r = v` / `*r += v`: only local mutable borrows from `let r = &mut x;` inside a function, statically resolved and written back to the source local
                let ridx = match &inner.kind {
                    ExprKind::Ident(n) => self.find_local(n),
                    _ => None,
                };
                let Some(ridx) = ridx else {
                    return Err(self.err(line, "通过解引用赋值仅支持 `let r = &mut x;` 形式的局部引用，例如 `*r = 1;`"));
                };
                if !matches!(self.locals[ridx].ty, Ty::RefMut(_)) {
                    return Err(self.err(line, format!("不能通过不可变借用 `{}` 写入（需要 `&mut`）", self.locals[ridx].name)));
                }
                let Some(src_idx) = self.locals[ridx].ref_source else {
                    return Err(self.err(line, "暂不支持通过函数形参 `&mut` 写回（当前仅支持函数内局部可变借用写回）"));
                };
                if self.locals[ridx].moved {
                    return Err(self.err(line, format!("所有权错误：借用变量 `{}` 已被移动", self.locals[ridx].name)));
                }
                if let Some(l) = self.loans.iter().find(|l| l.source == src_idx && l.borrower != ridx) {
                    return Err(self.err(
                        line,
                        format!(
                            "借用检查失败：变量 `{}` 正被 `{}` 借用（作用域深度 {}），借用期间不能通过可变引用写入",
                            self.locals[src_idx].name, self.locals[l.borrower].name, l.depth
                        ),
                    ));
                }
                let lty = self.locals[src_idx].ty.clone();
                let lv = self.locals[src_idx].vreg;
                let rhs = if op == AssignOp::Set {
                    let v = self.expr(value)?;
                    if v.ty != Ty::Never && v.ty != lty {
                        return Err(self.err(
                            line,
                            format!(
                                "通过引用赋值类型不匹配：目标为 {}，右侧为 {}",
                                lty.display(),
                                v.ty.display()
                            ),
                        ));
                    }
                    v.vreg
                } else {
                    let cur = Val { vreg: lv, ty: lty.clone() };
                    self.compound_binop(cur, op, value, line)?
                };
                self.emit(LInst::Copy { dst: lv, src: rhs });
                self.locals[src_idx].moved = false;
                Ok(())
            }
            _ => Err(self.err(line, "赋值目标必须是局部变量、字段访问、数组下标或可变引用解引用 `*r`")),
        }
    }

    fn assign_base_local(&self, base: &Expr, line: u32, action: &str) -> Result<(usize, Ty), Diag> {
        match &base.kind {
            ExprKind::Ident(n) => {
                let idx = self.find_local(n).ok_or_else(|| self.err(line, format!("变量 `{}` 未定义", n)))?;
                if self.locals[idx].moved {
                    return Err(self.err(line, format!("变量 `{}` 已被移动，不能{}", n, action)));
                }
                if !self.locals[idx].mutable {
                    return Err(self.err(line, format!("不可变变量 `{}` 不能{}（需要 let mut）", n, action)));
                }
                self.check_not_borrowed(idx, line, action)?;
                Ok((idx, self.locals[idx].ty.clone()))
            }
            _ => Err(self.err(line, format!("{}仅支持直接针对局部变量，例如 `x.field = ...`", action))),
        }
    }

    fn compound_binop(&mut self, cur: Val, op: AssignOp, value: &Expr, line: u32) -> Result<VReg, Diag> {
        let rhs = self.expr(value)?;
        if rhs.ty == Ty::Never {
            return Ok(rhs.vreg);
        }
        let (bop, rty) = match (&cur.ty, op) {
            (Ty::I64, AssignOp::Add) => (LBinOp::AddI, Ty::I64),
            (Ty::I64, AssignOp::Sub) => (LBinOp::SubI, Ty::I64),
            (Ty::I64, AssignOp::Mul) => (LBinOp::MulI, Ty::I64),
            (Ty::I64, AssignOp::Div) => (LBinOp::DivI, Ty::I64),
            (Ty::I64, AssignOp::Rem) => (LBinOp::RemI, Ty::I64),
            (Ty::F64, AssignOp::Add) => (LBinOp::AddF, Ty::F64),
            (Ty::F64, AssignOp::Sub) => (LBinOp::SubF, Ty::F64),
            (Ty::F64, AssignOp::Mul) => (LBinOp::MulF, Ty::F64),
            (Ty::F64, AssignOp::Div) => (LBinOp::DivF, Ty::F64),
            (Ty::Str, AssignOp::Add) => (LBinOp::AddStr, Ty::Str),
            (t, _) => {
                return Err(self.err(line, format!("类型 {} 不支持该复合赋值运算", t.display())));
            }
        };
        if rhs.ty != rty {
            return Err(self.err(line, format!("复合赋值右侧类型不匹配：期望 {}，实际 {}", rty.display(), rhs.ty.display())));
        }
        let dst = self.temp();
        self.emit(LInst::Bin { op: bop, dst, a: cur.vreg, b: rhs.vreg });
        Ok(dst)
    }

    fn expect_bool(&self, v: &Val, line: u32) -> Result<(), Diag> {
        if v.ty != Ty::Bool && v.ty != Ty::Never {
            return Err(self.err(line, format!("条件表达式必须是 bool，实际是 {}", v.ty.display())));
        }
        Ok(())
    }

    fn expr(&mut self, e: &Expr) -> Result<Val, Diag> {
        let line = e.line;
        match &e.kind {
            ExprKind::Int(v) => {
                let dst = self.temp();
                self.emit(LInst::Const { dst, val: ConstVal::I64(*v) });
                Ok(Val { vreg: dst, ty: Ty::I64 })
            }
            ExprKind::Float(v, _) => {
                let dst = self.temp();
                self.emit(LInst::Const { dst, val: ConstVal::F64(*v) });
                Ok(Val { vreg: dst, ty: Ty::F64 })
            }
            ExprKind::Str(s) => {
                let dst = self.temp();
                self.emit(LInst::Const { dst, val: ConstVal::Str(s.clone()) });
                Ok(Val { vreg: dst, ty: Ty::Str })
            }
            ExprKind::Bool(b) => {
                let dst = self.temp();
                self.emit(LInst::Const { dst, val: ConstVal::Bool(*b) });
                Ok(Val { vreg: dst, ty: Ty::Bool })
            }
            ExprKind::Ident(name) => {
                let Some(idx) = self.find_local(name) else {
                    // M2：局部变量未命中时尝试解析常量项 | EN: M2: when a local variable is not found, try resolving a constant item
                    if let Some((ty, val)) = self.t.resolve_const(&self.module, &[name.clone()]) {
                        return Ok(self.emit_const_val(ty, val));
                    }
                    return Err(self.err(line, format!("未定义的变量 `{}`", name)));
                };
                if self.locals[idx].moved {
                    return Err(self.err(line, format!("所有权错误：变量 `{}` 已被移动，不能再次使用", name)));
                }
                let ty = self.locals[idx].ty.clone();
                let vreg = self.locals[idx].vreg;
                if !ty.is_copy() {
                    self.check_not_borrowed(idx, line, "移动")?;
                    self.locals[idx].moved = true;
                } else {
                    self.check_not_mut_borrowed(idx, line, "直接读取")?;
                }
                Ok(Val { vreg, ty })
            }
            ExprKind::Path(p) => {
                // M2：`模块别名::常量名` 作为值使用 | EN: M2: `module_alias::CONST_NAME` used as a value
                if let Some((ty, val)) = self.t.resolve_const(&self.module, p) {
                    return Ok(self.emit_const_val(ty, val));
                }
                // M2：`枚举::变体` 求值为 i64 tag 常量（Enum 类型） | EN: M2: `Enum::Variant` evaluates to an i64 tag constant (Enum type)
                if let Some((canon, tag)) = self.resolve_enum_variant(&self.module, p, line)? {
                    let dst = self.temp();
                    self.emit(LInst::Const { dst, val: ConstVal::I64(tag) });
                    return Ok(Val { vreg: dst, ty: Ty::Enum(canon) });
                }
                Err(self.err(line, format!("路径 `{}` 不能直接作为值使用（只能用于调用、引用常量或枚举变体）", p.join("::"))))
            }
            ExprKind::Unary(op, inner) => {
                let v = self.expr(inner)?;
                if v.ty == Ty::Never {
                    return Ok(v);
                }
                match op {
                    UnOp::Neg => match v.ty {
                        Ty::I64 => {
                            let dst = self.temp();
                            self.emit(LInst::Un { op: LUnOp::NegI, dst, a: v.vreg });
                            Ok(Val { vreg: dst, ty: Ty::I64 })
                        }
                        Ty::F64 => {
                            let dst = self.temp();
                            self.emit(LInst::Un { op: LUnOp::NegF, dst, a: v.vreg });
                            Ok(Val { vreg: dst, ty: Ty::F64 })
                        }
                        other => Err(self.err(line, format!("一元负号不支持类型 {}", other.display()))),
                    },
                    UnOp::Not => {
                        if v.ty != Ty::Bool {
                            return Err(self.err(line, format!("逻辑非 `!` 需要 bool，实际是 {}", v.ty.display())));
                        }
                        let dst = self.temp();
                        self.emit(LInst::Un { op: LUnOp::NotBool, dst, a: v.vreg });
                        Ok(Val { vreg: dst, ty: Ty::Bool })
                    }
                }
            }
            ExprKind::Binary(op, l, r) => self.binary(*op, l, r, line),
            ExprKind::Cast(inner, te) => {
                let v = self.expr(inner)?;
                let target = self.t.resolve_type(&self.module, te).map_err(|m| self.err(line, m))?;
                if v.ty == Ty::Never {
                    return Ok(v);
                }
                let dst = self.temp();
                match (&v.ty, &target) {
                    (Ty::I64, Ty::F64) => {
                        self.emit(LInst::Cast { dst, src: v.vreg, to_f64: true });
                        Ok(Val { vreg: dst, ty: Ty::F64 })
                    }
                    (Ty::F64, Ty::I64) => {
                        self.emit(LInst::Cast { dst, src: v.vreg, to_f64: false });
                        Ok(Val { vreg: dst, ty: Ty::I64 })
                    }
                    (a, b) if a == b => Ok(Val { vreg: v.vreg, ty: target }),
                    (a, b) => Err(self.err(line, format!("不支持从 {} 到 {} 的转换", a.display(), b.display()))),
                }
            }
            ExprKind::Call { callee, args } => self.call(callee, args, line),
            ExprKind::MethodCall { recv, name, args } => self.method_call(recv, name, args, line),
            ExprKind::Index(base, idx) => {
                let bv = self.expr_borrowed(base)?;
                let iv = self.expr(idx)?;
                if iv.ty != Ty::I64 && iv.ty != Ty::Never {
                    return Err(self.err(line, "数组下标必须是 i64"));
                }
                let elem = match &bv.ty {
                    Ty::Array(t) => (**t).clone(),
                    Ty::Ref(inner) | Ty::RefMut(inner) => match &**inner {
                        Ty::Array(t) => (**t).clone(),
                        other => return Err(self.err(line, format!("类型 {} 不能下标访问", other.display()))),
                    },
                    other => return Err(self.err(line, format!("类型 {} 不能下标访问", other.display()))),
                };
                let dst = self.temp();
                self.emit(LInst::ArrGet { dst, arr: bv.vreg, idx: iv.vreg });
                Ok(Val { vreg: dst, ty: elem })
            }
            ExprKind::Field(base, fname) => self.field_get(base, fname, line),
            ExprKind::ArrayLit(items) => {
                if items.is_empty() {
                    return Err(self.err(line, "M1 不支持空数组字面量 `[]`，请使用 `[默认值]` 或数组变量"));
                }
                let mut vregs = Vec::new();
                let mut ety: Option<Ty> = None;
                for it in items {
                    let v = self.expr(it)?;
                    if v.ty == Ty::Never {
                        return Ok(Val { vreg: 0, ty: Ty::Never });
                    }
                    match &ety {
                        None => ety = Some(v.ty.clone()),
                        Some(t) if *t == v.ty => {}
                        Some(t) => {
                            return Err(self.err(line, format!("数组字面量元素类型不一致：{} 与 {}", t.display(), v.ty.display())))
                        }
                    }
                    vregs.push(v.vreg);
                }
                let dst = self.temp();
                self.emit(LInst::ArrLit { dst, items: vregs });
                Ok(Val { vreg: dst, ty: Ty::Array(Box::new(ety.unwrap())) })
            }
            ExprKind::StructLit { path, fields } => {
                let canon = self
                    .t
                    .resolve_struct(&self.module, path)
                    .ok_or_else(|| self.err(line, format!("未知结构体 `{}`", path.join("::"))))?;
                let si = self.t.struct_idx[&canon];
                let layout = self.t.structs[si].clone();
                if fields.len() != layout.fields.len() {
                    return Err(self.err(
                        line,
                        format!("结构体 `{}` 需要 {} 个字段，实际提供 {} 个", canon, layout.fields.len(), fields.len()),
                    ));
                }
                let mut ordered: Vec<Option<VReg>> = vec![None; layout.fields.len()];
                for (fname, fexpr) in fields {
                    let fidx = layout
                        .fields
                        .iter()
                        .position(|(n, _)| n == fname)
                        .ok_or_else(|| self.err(line, format!("结构体 `{}` 没有字段 `{}`", canon, fname)))?;
                    if ordered[fidx].is_some() {
                        return Err(self.err(line, format!("结构体 `{}` 字段 `{}` 重复初始化", canon, fname)));
                    }
                    let v = self.expr(fexpr)?;
                    let expect = &layout.fields[fidx].1;
                    if v.ty != Ty::Never && v.ty != *expect {
                        return Err(self.err(
                            line,
                            format!("字段 `{}` 类型不匹配：期望 {}，实际 {}", fname, expect.display(), v.ty.display()),
                        ));
                    }
                    ordered[fidx] = Some(v.vreg);
                }
                let dst = self.temp();
                self.emit(LInst::StructNew {
                    dst,
                    sty: canon.clone(),
                    fields: ordered.into_iter().map(|x| x.unwrap_or(0)).collect(),
                });
                Ok(Val { vreg: dst, ty: Ty::Struct(canon) })
            }
            ExprKind::Block(b) => self.block(b),
            ExprKind::If { cond, then_branch, else_branch } => self.if_expr(cond, then_branch, else_branch, line),
            ExprKind::Match { scrutinee, arms } => self.match_expr(scrutinee, arms, line),
            ExprKind::While { cond, body } => {
                let cond_l = self.label();
                let end_l = self.label();
                self.emit(LInst::Label(cond_l));
                let cv = self.expr(cond)?;
                self.expect_bool(&cv, line)?;
                self.emit(LInst::JumpIfFalse { cond: cv.vreg, target: end_l });
                self.loop_stack.push(LoopCtx { break_label: end_l, continue_label: cond_l, break_used: true });
                self.terminated = false;
                // 分支敏感移动分析：循环可能执行 0 次或多次 → 循环前后状态取并集 | EN: Branch-sensitive move analysis: a loop may run zero or more times -> union states before and after the loop
                let pre = self.snapshot_moved();
                self.block(body)?;
                let post = self.snapshot_moved();
                self.merge_moved_union(&[pre, post]);
                self.loop_stack.pop();
                if !self.terminated {
                    self.emit(LInst::Jump(cond_l));
                }
                self.emit(LInst::Label(end_l));
                self.terminated = false;
                Ok(Val { vreg: 0, ty: Ty::Unit })
            }
            ExprKind::Loop { body } => {
                let start_l = self.label();
                let end_l = self.label();
                self.emit(LInst::Label(start_l));
                self.loop_stack.push(LoopCtx { break_label: end_l, continue_label: start_l, break_used: false });
                self.terminated = false;
                let pre = self.snapshot_moved();
                self.block(body)?;
                let post = self.snapshot_moved();
                self.merge_moved_union(&[pre, post]);
                let ctx = self.loop_stack.pop().unwrap();
                if !self.terminated {
                    self.emit(LInst::Jump(start_l));
                }
                if ctx.break_used {
                    self.emit(LInst::Label(end_l));
                    self.terminated = false;
                } else {
                    // `loop` 没有 break：其后代码不可达 | EN: `loop` with no break: code after it is unreachable
                    self.terminated = true;
                }
                Ok(Val { vreg: 0, ty: Ty::Unit })
            }
            ExprKind::Break => {
                let target = match self.loop_stack.last_mut() {
                    Some(ctx) => {
                        ctx.break_used = true;
                        ctx.break_label
                    }
                    None => return Err(self.err(line, "`break` 只能出现在循环体内")),
                };
                self.emit(LInst::Jump(target));
                self.terminated = true;
                Ok(Val { vreg: 0, ty: Ty::Never })
            }
            ExprKind::Continue => {
                let target = match self.loop_stack.last() {
                    Some(ctx) => ctx.continue_label,
                    None => return Err(self.err(line, "`continue` 只能出现在循环体内")),
                };
                self.emit(LInst::Jump(target));
                self.terminated = true;
                Ok(Val { vreg: 0, ty: Ty::Never })
            }
            ExprKind::Return(val) => {
                match val {
                    Some(ve) => {
                        let v = self.expr(ve)?;
                        if v.ty != Ty::Never && v.ty != self.ret {
                            return Err(self.err(
                                line,
                                format!("return 类型不匹配：期望 {}，实际 {}", self.ret.display(), v.ty.display()),
                            ));
                        }
                        if v.ty == Ty::Never {
                            // 例如 return __panic(...)：被调表达式已终止 | EN: e.g. return __panic(...): the callee expression has already terminated
                        } else {
                            self.emit(LInst::Return(Some(v.vreg)));
                        }
                    }
                    None => {
                        if self.ret != Ty::Unit {
                            return Err(self.err(line, format!("return 缺少返回值：函数返回 {}", self.ret.display())));
                        }
                        self.emit(LInst::Return(None));
                    }
                }
                self.terminated = true;
                Ok(Val { vreg: 0, ty: Ty::Never })
            }
            ExprKind::Unsafe { id, reason, invariant, body } => {
                let reason_s = reason.clone().unwrap_or_default();
                let invariant_s = invariant.clone().unwrap_or_default();
                if reason_s.trim().is_empty() {
                    return Err(self.err(line, "unsafe 块必须声明非空的 `reason`（为什么需要不安全）"));
                }
                if invariant_s.trim().is_empty() {
                    return Err(self.err(line, "unsafe 块必须声明非空的 `invariant`（必须维持的不变式）"));
                }
                match self.opts.policy {
                    Policy::Forbid => {
                        return Err(self.err(line, "不安全策略为 forbid（禁止）：项目配置禁止任何 unsafe 块"));
                    }
                    Policy::Warn => {
                        self.warnings.push(format!("{}:{}: 警告：使用了 unsafe 块（策略 warn）", self.file, line));
                    }
                    Policy::Allow => {}
                }
                let id_s = id.clone().unwrap_or_else(|| format!("{}@L{}", self.sig.sym, line));
                let audit_idx = self.audits.len();
                self.audits.push(UnsafeEntry {
                    file: self.file.clone(),
                    module: self.module.clone(),
                    func: self.sig.sym.clone(),
                    line,
                    id: id_s,
                    reason: reason_s,
                    invariant: invariant_s,
                    operations: vec![],
                });
                self.unsafe_depth += 1;
                self.unsafe_ops.push(Vec::new());
                let res = self.block(body);
                let ops = self.unsafe_ops.pop().unwrap_or_default();
                self.unsafe_depth -= 1;
                self.audits[audit_idx].operations = ops;
                res
            }
            ExprKind::Ref(inner) => {
                // 函数实参等临时借用上下文中的 &expr | EN: `&expr` in temporary borrow contexts such as function arguments
                let v = self.lower_ref_operand(inner)?;
                Ok(Val { vreg: v.vreg, ty: Ty::Ref(Box::new(v.ty)) })
            }
            ExprKind::RefMut(inner) => {
                // 函数实参等临时可变借用上下文中的 &mut expr | EN: `&mut expr` in temporary mutable borrow contexts such as function arguments
                let v = self.lower_mut_ref_operand(inner)?;
                Ok(Val { vreg: v.vreg, ty: Ty::RefMut(Box::new(v.ty)) })
            }
            ExprKind::Deref(inner) => {
                // 解引用：r: &T / &mut T 读作 T（仅数值/布尔/字符串；数组、结构体请直接用引用访问方法/字段） | EN: Dereference: r: &T / &mut T reads as T (numbers/bool/strings only; access arrays and structs through reference methods/fields)
                // 局部可变借用绑定 `let r = &mut x;` 的 `*r` 读取源变量当前值（而不是借用时的快照） | EN: Reading `*r` from local mutable-borrow binding `let r = &mut x;` reads the source variable's current value (not a snapshot at borrow time)
                if let ExprKind::Ident(n) = &inner.kind {
                    if let Some(ridx) = self.find_local(n) {
                        if let Some(src_idx) = self.locals[ridx].ref_source {
                            if self.locals[ridx].moved {
                                return Err(self.err(line, format!("所有权错误：借用变量 `{}` 已被移动", n)));
                            }
                            let st = self.locals[src_idx].ty.clone();
                            match st {
                                Ty::I64 | Ty::F64 | Ty::Bool | Ty::Str => {
                                    return Ok(Val { vreg: self.locals[src_idx].vreg, ty: st });
                                }
                                other => {
                                    return Err(self.err(
                                        line,
                                        format!("不支持直接解引用 {} 的借用（请直接通过引用访问字段/方法）", other.display()),
                                    ))
                                }
                            }
                        }
                    }
                }
                let v = self.expr_borrowed(inner)?;
                match v.ty {
                    Ty::Ref(t) | Ty::RefMut(t) => match &*t {
                        Ty::I64 | Ty::F64 | Ty::Bool | Ty::Str => Ok(Val { vreg: v.vreg, ty: (*t).clone() }),
                        other => Err(self.err(
                            line,
                            format!("不支持直接解引用 {} 的借用（请直接通过引用访问字段/方法）", other.display()),
                        )),
                    },
                    other => Err(self.err(line, format!("不能解引用非借用类型 {}", other.display()))),
                }
            }
            ExprKind::Range(..) => Err(self.err(line, "区间表达式 `a..b` 只能用于 for 循环的迭代对象")),
        }
    }

    #[allow(dead_code)] // 供后续数值转换降级复用 | EN: reused by subsequent numeric-conversion lowering
    fn emit_cast(&mut self, dst: VReg, src: VReg, to_f64: bool) {
        // LIR 用 Un 表达转换，具体由原生降级阶段处理：这里用 Builtin 之外的专用方式—— | EN: LIR uses Un for conversions, handled by native lowering; here use a dedicated path outside Builtin —
        // 为了保持 LIR 简单，使用 LInst::Cast。 | EN: Use LInst::Cast to keep LIR simple.
        self.insts.push(LInst::Cast { dst, src, to_f64 });
    }

    fn binary(&mut self, op: BinOp, l: &Expr, r: &Expr, line: u32) -> Result<Val, Diag> {
        // 短路逻辑 | EN: Short-circuit logic
        if matches!(op, BinOp::And | BinOp::Or) {
            let lv = self.expr(l)?;
            self.expect_bool(&lv, line)?;
            if lv.ty == Ty::Never {
                return Ok(Val { vreg: 0, ty: Ty::Never });
            }
            let dst = self.temp();
            let l_end = self.label();
            let l_short = self.label();
            if op == BinOp::And {
                self.emit(LInst::JumpIfFalse { cond: lv.vreg, target: l_short });
            } else {
                self.emit(LInst::JumpIfTrue { cond: lv.vreg, target: l_short });
            }
            let rv = self.expr(r)?;
            self.expect_bool(&rv, line)?;
            if rv.ty != Ty::Never {
                self.emit(LInst::Copy { dst, src: rv.vreg });
                self.emit(LInst::Jump(l_end));
            } else {
                self.emit(LInst::Label(l_end));
                return Ok(Val { vreg: dst, ty: Ty::Bool });
            }
            self.emit(LInst::Label(l_short));
            self.emit(LInst::Const { dst, val: ConstVal::Bool(op == BinOp::Or) });
            self.emit(LInst::Label(l_end));
            return Ok(Val { vreg: dst, ty: Ty::Bool });
        }

        let lv = self.expr(l)?;
        if lv.ty == Ty::Never {
            return Ok(Val { vreg: 0, ty: Ty::Never });
        }
        let rv = self.expr(r)?;
        if rv.ty == Ty::Never {
            return Ok(Val { vreg: 0, ty: Ty::Never });
        }
        let (bop, rty) = match (&lv.ty, &rv.ty, op) {
            (Ty::I64, Ty::I64, BinOp::Add) => (LBinOp::AddI, Ty::I64),
            (Ty::I64, Ty::I64, BinOp::Sub) => (LBinOp::SubI, Ty::I64),
            (Ty::I64, Ty::I64, BinOp::Mul) => (LBinOp::MulI, Ty::I64),
            (Ty::I64, Ty::I64, BinOp::Div) => (LBinOp::DivI, Ty::I64),
            (Ty::I64, Ty::I64, BinOp::Rem) => (LBinOp::RemI, Ty::I64),
            (Ty::I64, Ty::I64, BinOp::Eq) => (LBinOp::EqI, Ty::Bool),
            (Ty::I64, Ty::I64, BinOp::Ne) => (LBinOp::NeI, Ty::Bool),
            (Ty::I64, Ty::I64, BinOp::Lt) => (LBinOp::LtI, Ty::Bool),
            (Ty::I64, Ty::I64, BinOp::Le) => (LBinOp::LeI, Ty::Bool),
            (Ty::I64, Ty::I64, BinOp::Gt) => (LBinOp::GtI, Ty::Bool),
            (Ty::I64, Ty::I64, BinOp::Ge) => (LBinOp::GeI, Ty::Bool),
            (Ty::I64, Ty::I64, BinOp::BitAnd) => (LBinOp::BitAnd, Ty::I64),
            (Ty::I64, Ty::I64, BinOp::BitOr) => (LBinOp::BitOr, Ty::I64),
            (Ty::I64, Ty::I64, BinOp::BitXor) => (LBinOp::BitXor, Ty::I64),
            (Ty::I64, Ty::I64, BinOp::Shl) => (LBinOp::Shl, Ty::I64),
            (Ty::I64, Ty::I64, BinOp::Shr) => (LBinOp::Shr, Ty::I64),
            (Ty::F64, Ty::F64, BinOp::Add) => (LBinOp::AddF, Ty::F64),
            (Ty::F64, Ty::F64, BinOp::Sub) => (LBinOp::SubF, Ty::F64),
            (Ty::F64, Ty::F64, BinOp::Mul) => (LBinOp::MulF, Ty::F64),
            (Ty::F64, Ty::F64, BinOp::Div) => (LBinOp::DivF, Ty::F64),
            (Ty::F64, Ty::F64, BinOp::Eq) => (LBinOp::EqF, Ty::Bool),
            (Ty::F64, Ty::F64, BinOp::Ne) => (LBinOp::NeF, Ty::Bool),
            (Ty::F64, Ty::F64, BinOp::Lt) => (LBinOp::LtF, Ty::Bool),
            (Ty::F64, Ty::F64, BinOp::Le) => (LBinOp::LeF, Ty::Bool),
            (Ty::F64, Ty::F64, BinOp::Gt) => (LBinOp::GtF, Ty::Bool),
            (Ty::F64, Ty::F64, BinOp::Ge) => (LBinOp::GeF, Ty::Bool),
            (Ty::Str, Ty::Str, BinOp::Add) => (LBinOp::AddStr, Ty::Str),
            (Ty::Str, Ty::Str, BinOp::Eq) => (LBinOp::EqStr, Ty::Bool),
            (Ty::Str, Ty::Str, BinOp::Ne) => (LBinOp::NeStr, Ty::Bool),
            (Ty::Bool, Ty::Bool, BinOp::Eq) => (LBinOp::EqBool, Ty::Bool),
            (Ty::Bool, Ty::Bool, BinOp::Ne) => (LBinOp::NeBool, Ty::Bool),
            (a, b, _) => {
                return Err(self.err(
                    line,
                    format!("二元运算类型不匹配：{} 与 {}（运算符 {:?}）", a.display(), b.display(), op),
                ))
            }
        };
        let dst = self.temp();
        self.emit(LInst::Bin { op: bop, dst, a: lv.vreg, b: rv.vreg });
        Ok(Val { vreg: dst, ty: rty })
    }

    fn if_expr(&mut self, cond: &Expr, then_branch: &Block, else_branch: &Option<Box<Expr>>, line: u32) -> Result<Val, Diag> {
        let cv = self.expr(cond)?;
        self.expect_bool(&cv, line)?;
        if cv.ty == Ty::Never {
            return Ok(Val { vreg: 0, ty: Ty::Never });
        }
        let dst = self.temp();
        let l_else = self.label();
        let l_end = self.label();
        self.emit(LInst::JumpIfFalse { cond: cv.vreg, target: l_else });
        // 分支敏感移动分析（M2）：两分支各自从同一入口状态推导（快照恢复），终结分支不参与合并 | EN: Branch-sensitive move analysis (M2): both branches derive from the same entry state (snapshot restore); terminating arms do not merge
        let snap = self.snapshot_moved();

        // then 分支 | EN: then arm
        self.terminated = false;
        let then_val = self.block(then_branch)?;
        let then_term = self.terminated;
        let then_moved = self.snapshot_moved();
        if !then_term {
            if then_val.ty != Ty::Unit {
                self.emit(LInst::Copy { dst, src: then_val.vreg });
            }
            self.emit(LInst::Jump(l_end));
        }

        // else 分支（从入口快照重新出发，避免 then 分支的移动状态泄漏到 else） | EN: else arm (restart from entry snapshot so move state from the then arm does not leak into else)
        self.restore_moved(&snap);
        self.terminated = false;
        self.emit(LInst::Label(l_else));
        let else_val = match else_branch {
            Some(eb) => self.expr(eb)?,
            None => Val { vreg: 0, ty: Ty::Unit },
        };
        let else_term = self.terminated;
        let else_moved = self.snapshot_moved();
        if !else_term && else_val.ty != Ty::Unit {
            self.emit(LInst::Copy { dst, src: else_val.vreg });
        }
        // 汇合：终结分支的移动状态不影响后续；否则取并集（保守：任一分支移动即视为已移动） | EN: Merge: move state from terminating arms does not affect subsequent code; otherwise union (conservative: moved in any arm counts as moved)
        if then_term && !else_term {
            self.restore_moved(&else_moved);
        } else if else_term && !then_term {
            self.restore_moved(&then_moved);
        } else if !then_term && !else_term {
            let merged: Vec<bool> = then_moved.iter().zip(else_moved.iter()).map(|(a, b)| *a || *b).collect();
            self.restore_moved(&merged);
        }

        // 统一结果类型 | EN: Unified result type
        let result_ty = if else_branch.is_none() {
            if then_val.ty != Ty::Unit && then_val.ty != Ty::Never {
                return Err(self.err(
                    line,
                    format!("if 表达式缺少 else 分支，但 then 分支产生值（类型 {}）", then_val.ty.display()),
                ));
            }
            Ty::Unit
        } else {
            match (&then_val.ty, &else_val.ty) {
                (Ty::Never, b) => b.clone(),
                (a, Ty::Never) => a.clone(),
                (a, b) if a == b => a.clone(),
                (a, b) => {
                    return Err(self.err(
                        line,
                        format!("if/else 分支类型不一致：{} 与 {}", a.display(), b.display()),
                    ))
                }
            }
        };

        let both_term = then_term && else_term;
        if !both_term {
            self.emit(LInst::Label(l_end));
        }
        self.terminated = both_term;
        if both_term {
            Ok(Val { vreg: dst, ty: Ty::Never })
        } else {
            Ok(Val { vreg: dst, ty: result_ty })
        }
    }

    /// 解析 `枚举路径::变体`：路径前缀必须解析为已声明枚举；返回 (枚举规范名, tag) | EN: Resolve `enum_path::variant`: prefix must resolve to a declared enum; returns (canonical enum name, tag)
    fn resolve_enum_variant(&self, cur_mod: &str, path: &[String], line: u32) -> Result<Option<(String, i64)>, Diag> {
        if path.len() < 2 {
            return Ok(None);
        }
        let Some(canon) = self.t.resolve_enum(cur_mod, &path[..path.len() - 1]) else {
            return Ok(None);
        };
        let (c, tag, _) = self.lookup_variant(&canon, path, line)?;
        Ok(Some((c, tag)))
    }

    fn lookup_variant(&self, enum_canon: &str, path: &[String], line: u32) -> Result<(String, i64, usize), Diag> {
        let def = self.t.enums.get(enum_canon).ok_or_else(|| self.err(line, format!("未知枚举 `{}`", enum_canon)))?;
        let vname = path.last().cloned().unwrap_or_default();
        for (i, (vn, tag)) in def.variants.iter().enumerate() {
            if *vn == vname {
                let plen = def.payloads.get(i).map(|p| p.len()).unwrap_or(0);
                return Ok((enum_canon.to_string(), *tag, plen));
            }
        }
        Err(self.err(line, format!("未知变体 `{}`：枚举 `{}` 没有该变体", vname, enum_canon)))
    }

    /// 各原生后端通用的模式条件：把单个模式降级为布尔 vreg 比较（仅供非兜底分支使用） | EN: Pattern condition shared by all native backends: lower one pattern to boolean vreg comparisons (for non-wildcard arms only)
    fn pattern_cond(&mut self, pat: &Pattern, sv: VReg, sty: &Ty, line: u32) -> Result<Val, Diag> {
        let dst = self.temp();
        match pat {
            Pattern::Variant { path, .. } => {
                let canon = match sty {
                    Ty::Enum(c) => c.clone(),
                    _ => return Err(self.err(line, "内部错误：非枚举被匹配值不能使用变体模式")),
                };
                let (_, tag, _) = self.lookup_variant(&canon, path, line)?;
                let c = self.temp();
                self.emit(LInst::Const { dst: c, val: ConstVal::I64(tag) });
                self.emit(LInst::Bin { op: LBinOp::EqI, dst, a: sv, b: c });
            }
            Pattern::Lit(PatLit::Int(v)) => {
                let c = self.temp();
                self.emit(LInst::Const { dst: c, val: ConstVal::I64(*v) });
                self.emit(LInst::Bin { op: LBinOp::EqI, dst, a: sv, b: c });
            }
            Pattern::Lit(PatLit::Bool(b)) => {
                let c = self.temp();
                self.emit(LInst::Const { dst: c, val: ConstVal::Bool(*b) });
                self.emit(LInst::Bin { op: LBinOp::EqBool, dst, a: sv, b: c });
            }
            Pattern::Lit(PatLit::Str(s)) => {
                let c = self.temp();
                self.emit(LInst::Const { dst: c, val: ConstVal::Str(s.clone()) });
                self.emit(LInst::Bin { op: LBinOp::EqStr, dst, a: sv, b: c });
            }
            _ => return Err(self.err(line, "内部错误：兜底模式不需要条件")),
        }
        Ok(Val { vreg: dst, ty: Ty::Bool })
    }

    /// `match` 降级（M2）：scrutinee 只求值一次 → 逐分支比较链（if/else 等价物）→ 汇合结果。 | EN: `match` lowering (M2): evaluate scrutinee once -> compare chain per arm (if/else equivalent) -> merge result.
    /// 仅使用 Const/Copy/Bin/JumpIfTrue/Jump/Label，因此 AArch64 与 x86-64 原生后端天然可用。 | EN: Uses only Const/Copy/Bin/JumpIfTrue/Jump/Label, so both native backends (AArch64 and x86-64) can consume it directly.
    fn match_expr(&mut self, scrutinee: &Expr, arms: &[MatchArm], line: u32) -> Result<Val, Diag> {
        if arms.is_empty() {
            return Err(self.err(line, "match 至少需要一个分支"));
        }
        let sv = self.expr_borrowed(scrutinee)?;
        if sv.ty == Ty::Never {
            return Ok(Val { vreg: 0, ty: Ty::Never });
        }
        let sty = sv.ty.clone();
        let enum_name = match &sty {
            Ty::Enum(n) => Some(n.clone()),
            _ => None,
        };

        // ---------- 静态检查：模式合法性 / 重复分支 / 未知变体 / 穷尽性 / 不可达分支 ---------- | EN: static checks: pattern validity / duplicate arms / unknown variants / exhaustiveness / unreachable arms
        let mut covered: HashSet<String> = HashSet::new();
        let mut lit_covered: HashSet<String> = HashSet::new();
        let mut has_catch_all = false;
        for arm in arms {
            if has_catch_all {
                self.warnings.push(format!(
                    "{}:{}: 警告：match 分支不可达（位于通配或变量绑定分支之后）",
                    self.file, arm.line
                ));
            }
            let mut arm_catch = false;
            for pat in &arm.pats {
                match pat {
                    Pattern::Wildcard => arm_catch = true,
                    Pattern::Binding(_) => {
                        if arm.pats.len() > 1 {
                            return Err(self.err(arm.line, "match 分支用 `|` 组合多个模式时不能包含变量绑定"));
                        }
                        arm_catch = true;
                    }
                    Pattern::Variant { path, subs } => {
                        let Some(ename) = &enum_name else {
                            return Err(self.err(
                                arm.line,
                                format!("match 模式 `{}` 是枚举变体，但被匹配值类型是 {}", path.join("::"), sty.display()),
                            ));
                        };
                        let (_, _, plen) = self.lookup_variant(ename, path, arm.line)?;
                        if !subs.is_empty() || plen > 0 {
                            return Err(self.err(
                                arm.line,
                                format!("暂不支持带负载的枚举变体模式 `{}`（M2 当前仅支持无负载变体）", path.join("::")),
                            ));
                        }
                        let vname = path.last().unwrap().clone();
                        if !covered.insert(vname.clone()) {
                            return Err(self.err(
                                arm.line,
                                format!("match 重复分支：变体 `{}` 已在前面的分支中覆盖", vname),
                            ));
                        }
                    }
                    Pattern::Lit(lit) => {
                        let ok = matches!((&sty, lit), (Ty::I64, PatLit::Int(_)) | (Ty::Bool, PatLit::Bool(_)) | (Ty::Str, PatLit::Str(_)));
                        if !ok {
                            return Err(self.err(
                                arm.line,
                                format!("match 字面量模式与被匹配值类型 {} 不匹配", sty.display()),
                            ));
                        }
                        let key = match lit {
                            PatLit::Int(v) => format!("i:{}", v),
                            PatLit::Bool(b) => format!("b:{}", b),
                            PatLit::Str(s) => format!("s:{}", s),
                        };
                        if !lit_covered.insert(key) {
                            return Err(self.err(arm.line, "match 重复分支：相同字面量模式已在前面的分支中覆盖"));
                        }
                    }
                }
            }
            if arm_catch {
                has_catch_all = true;
            }
        }
        if !has_catch_all {
            match &sty {
                Ty::Enum(canon) => {
                    let def = self.t.enums.get(canon).unwrap();
                    let missing: Vec<String> = def
                        .variants
                        .iter()
                        .map(|(n, _)| n.clone())
                        .filter(|n| !covered.contains(n))
                        .collect();
                    if !missing.is_empty() {
                        return Err(self.err(
                            line,
                            format!(
                                "match 非穷尽：枚举 `{}` 的变体 {} 未被覆盖（补全分支或添加通配 `_`）",
                                canon,
                                missing.join(" / ")
                            ),
                        ));
                    }
                }
                Ty::Bool => {
                    // bool 的 true/false 字面量同时覆盖即视为穷尽 | EN: Covering both true/false bool literals counts as exhaustive
                    if !(lit_covered.contains("b:true") && lit_covered.contains("b:false")) {
                        return Err(self.err(line, "match 非穷尽：bool 类型需要同时覆盖 true 与 false，或使用通配 `_`"));
                    }
                }
                other => {
                    return Err(self.err(
                        line,
                        format!("match 非穷尽：{} 类型的 match 需要通配分支 `_` 或变量绑定作为兜底", other.display()),
                    ));
                }
            }
        }

        // ---------- 计算每个分支是否可无条件进入（兜底或补全了剩余全部变体） ---------- | EN: compute whether each arm is unconditionally reachable (wildcard or covers all remaining variants)
        let total_variants = enum_name.as_ref().map(|c| self.t.enums[c].variants.len());
        let mut uncond = vec![false; arms.len()];
        let mut reachable = vec![true; arms.len()];
        let mut cov_now: HashSet<String> = HashSet::new();
        let mut stopped = false;
        for (i, arm) in arms.iter().enumerate() {
            let mut catch = false;
            for pat in &arm.pats {
                match pat {
                    Pattern::Wildcard | Pattern::Binding(_) => catch = true,
                    Pattern::Variant { path, .. } => {
                        cov_now.insert(path.last().unwrap().clone());
                    }
                    Pattern::Lit(_) => {}
                }
            }
            if stopped {
                reachable[i] = false;
                continue;
            }
            if catch || (total_variants.is_some() && cov_now.len() == total_variants.unwrap()) {
                uncond[i] = true;
                stopped = true;
            }
        }

        // ---------- 降级 ---------- | EN: lowering
        let dst = self.temp();
        let l_end = self.label();
        let mut result_ty: Option<Ty> = None;
        let mut all_term = true;
        let snap = self.snapshot_moved();
        let mut arm_states: Vec<Vec<bool>> = Vec::new();
        for (i, arm) in arms.iter().enumerate() {
            if !reachable[i] {
                continue;
            }
            self.restore_moved(&snap);
            self.enter_scope();
            if let Some(Pattern::Binding(bn)) = arm.pats.first() {
                let bv = self.temp();
                self.emit(LInst::Copy { dst: bv, src: sv.vreg });
                let ddepth = self.depth;
                self.locals.push(LocalVar { ref_source: None,
                    name: bn.clone(),
                    ty: sty.clone(),
                    mutable: false,
                    vreg: bv,
                    moved: false,
                    depth: ddepth,
                    is_param: false,
                });
            }
            let l_body = self.label();
            let l_next = self.label();
            if !uncond[i] {
                for pat in &arm.pats {
                    let cond = self.pattern_cond(pat, sv.vreg, &sty, arm.line)?;
                    self.emit(LInst::JumpIfTrue { cond: cond.vreg, target: l_body });
                }
                self.emit(LInst::Jump(l_next));
                self.emit(LInst::Label(l_body));
            }
            self.terminated = false;
            let bv = self.expr(&arm.body)?;
            let arm_term = self.terminated;
            self.exit_scope();
            if !arm_term {
                arm_states.push(self.snapshot_moved());
            }
            if !arm_term {
                if bv.ty != Ty::Never {
                    match &result_ty {
                        None => result_ty = Some(bv.ty.clone()),
                        Some(t) if *t == bv.ty => {}
                        Some(t) => {
                            return Err(self.err(
                                arm.line,
                                format!("match 分支类型不一致：{} 与 {}", t.display(), bv.ty.display()),
                            ))
                        }
                    }
                    if bv.ty != Ty::Unit {
                        self.emit(LInst::Copy { dst, src: bv.vreg });
                    }
                }
                self.emit(LInst::Jump(l_end));
                all_term = false;
            }
            if !uncond[i] {
                self.emit(LInst::Label(l_next));
            }
        }
        if !all_term {
            self.emit(LInst::Label(l_end));
            self.merge_moved_union(&arm_states);
        }
        self.terminated = all_term;
        if all_term {
            return Ok(Val { vreg: dst, ty: Ty::Never });
        }
        let rty = result_ty.unwrap_or(Ty::Unit);
        // 验证器要求：对 Unit 结果的 match，dst 可能未被写入——仍返回 Unit 占位 vreg | EN: Validator requirement: match on Unit result may leave dst unwritten — still return a Unit placeholder vreg
        Ok(Val { vreg: dst, ty: rty })
    }

    fn expr_borrowed(&mut self, e: &Expr) -> Result<Val, Diag> {
        match &e.kind {
            ExprKind::Ident(name) => {
                let Some(idx) = self.find_local(name) else {
                    // M2：常量值可作为内置原语的借用实参（例如 `__println(TAG)`） | EN: M2: constant values can be borrowed arguments to built-in primitives (e.g. `__println(TAG)`)
                    if let Some((ty, val)) = self.t.resolve_const(&self.module, &[name.clone()]) {
                        return Ok(self.emit_const_val(ty, val));
                    }
                    return Err(self.err(e.line, format!("未定义的变量 `{}`", name)));
                };
                if self.locals[idx].moved {
                    return Err(self.err(e.line, format!("所有权错误：变量 `{}` 已被移动，不能使用", name)));
                }
                self.check_not_mut_borrowed(idx, e.line, "直接访问")?;
                Ok(Val { vreg: self.locals[idx].vreg, ty: self.locals[idx].ty.clone() })
            }
            ExprKind::Field(base, fname) => self.field_get(base, fname, e.line),
            ExprKind::Index(base, idx) => {
                let bv = self.expr_borrowed(base)?;
                let iv = self.expr(idx)?;
                let elem = match &bv.ty {
                    Ty::Array(t) => (**t).clone(),
                    Ty::Ref(inner) | Ty::RefMut(inner) => match &**inner {
                        Ty::Array(t) => (**t).clone(),
                        other => return Err(self.err(e.line, format!("类型 {} 不能下标访问", other.display()))),
                    },
                    other => return Err(self.err(e.line, format!("类型 {} 不能下标访问", other.display()))),
                };
                let dst = self.temp();
                self.emit(LInst::ArrGet { dst, arr: bv.vreg, idx: iv.vreg });
                Ok(Val { vreg: dst, ty: elem })
            }
            _ => self.expr(e),
        }
    }

    fn field_get(&mut self, base: &Expr, fname: &str, line: u32) -> Result<Val, Diag> {
        let bv = self.expr_borrowed(base)?;
        let sty = match &bv.ty {
            Ty::Struct(s) => s.clone(),
            Ty::Ref(inner) | Ty::RefMut(inner) => match &**inner {
                Ty::Struct(s) => s.clone(),
                other => {
                    return Err(self.err(line, format!("类型 {} 没有字段 `{}`", other.display(), fname)));
                }
            },
            other => return Err(self.err(line, format!("类型 {} 没有字段 `{}`", other.display(), fname))),
        };
        let si = *self.t.struct_idx.get(&sty).ok_or_else(|| self.err(line, "未知结构体"))?;
        let (fidx, fty) = self.t.structs[si]
            .fields
            .iter()
            .enumerate()
            .find(|(_, (n, _))| n == fname)
            .map(|(i, (_, t))| (i as u32, t.clone()))
            .ok_or_else(|| self.err(line, format!("结构体 `{}` 没有字段 `{}`", sty, fname)))?;
        let dst = self.temp();
        self.emit(LInst::FieldGet { dst, st: bv.vreg, sty: sty.clone(), idx: fidx });
        // 非复制字段以只读借用形式暴露，避免从结构体中意外移出 | EN: Non-copy fields are exposed as read-only borrows to avoid accidentally moving out of a struct
        let rty = if fty.is_copy() { fty } else { Ty::Ref(Box::new(fty)) };
        Ok(Val { vreg: dst, ty: rty })
    }

    fn lower_ref_operand(&mut self, inner: &Expr) -> Result<Val, Diag> {
        match &inner.kind {
            ExprKind::Ident(name) => {
                let idx = self.find_local(name).ok_or_else(|| self.err(inner.line, format!("未定义的变量 `{}`", name)))?;
                if self.locals[idx].moved {
                    return Err(self.err(inner.line, format!("所有权错误：变量 `{}` 已被移动，不能借用", name)));
                }
                if matches!(self.locals[idx].ty, Ty::Ref(_) | Ty::RefMut(_)) {
                    return Err(self.err(inner.line, "不支持对借用变量再次取借用"));
                }
                self.check_share_borrow_allowed(idx, inner.line)?;
                self.check_not_mut_borrowed(idx, inner.line, "取共享借用")?;
                Ok(Val { vreg: self.locals[idx].vreg, ty: self.locals[idx].ty.clone() })
            }
            ExprKind::Field(..) | ExprKind::Index(..) => {
                // 字段/元素借用：返回其“底层类型”（非 Ref 包装） | EN: Field/element borrow: return its underlying type (not the Ref wrapper)
                let v = self.expr_borrowed(inner)?;
                let ty = match v.ty {
                    Ty::Ref(t) | Ty::RefMut(t) => *t,
                    other => other,
                };
                Ok(Val { vreg: v.vreg, ty })
            }
            _ => Err(self.err(inner.line, "借用表达式 `&expr` 只能借用局部变量、字段或数组元素")),
        }
    }

    /// 可变借用操作数（`&mut x` 作为实参等临时借用）：仅允许直接借用 let mut 局部变量，且当前无任何活跃借用 | EN: Mutable-borrow operand (`&mut x` as an argument or other temporary borrow): only direct borrow of a let mut local with no active borrows
    fn lower_mut_ref_operand(&mut self, inner: &Expr) -> Result<Val, Diag> {
        match &inner.kind {
            ExprKind::Ident(name) => {
                let idx = self.find_local(name).ok_or_else(|| self.err(inner.line, format!("未定义的变量 `{}`", name)))?;
                self.check_mut_borrow_allowed(idx, inner.line, "取可变借用")?;
                Ok(Val { vreg: self.locals[idx].vreg, ty: self.locals[idx].ty.clone() })
            }
            _ => Err(self.err(inner.line, "可变借用 `&mut` 目前仅支持直接借用局部变量（字段/数组元素借用见后续扩展）")),
        }
    }

    fn record_unsafe_op(&mut self, op: &str) {
        if let Some(top) = self.unsafe_ops.last_mut() {
            if !top.iter().any(|x| x == op) {
                top.push(op.to_string());
            }
        }
    }

    fn call(&mut self, callee: &[String], args: &[Expr], line: u32) -> Result<Val, Diag> {
        // 1. 编译器内建原语 | EN: 1. Compiler built-in primitives
        if callee.len() == 1 {
            if let Some(bid) = Builtin::from_name(&callee[0]) {
                let (ptys, rty) = builtin_ty_sig(bid);
                if args.len() != ptys.len() {
                    return Err(self.err(
                        line,
                        format!("内建原语 `{}` 需要 {} 个参数，实际 {} 个", callee[0], ptys.len(), args.len()),
                    ));
                }
                if let Some(kind) = builtin_unsafe_kind(bid) {
                    if self.unsafe_depth == 0 {
                        return Err(self.err(
                            line,
                            format!("不安全操作：`{}`（{}）必须位于显式 unsafe(reason=..., invariant=...) 块内", callee[0], kind),
                        ));
                    }
                    self.record_unsafe_op(kind);
                }
                let mut argv = Vec::new();
                for (a, pt) in args.iter().zip(ptys.iter()) {
                    match pt {
                        Ty::Str => {
                            // 内建原语的字符串参数按借用处理，不移动实参 | EN: String parameters of built-in primitives are treated as borrows and do not move the argument
                            let v = self.expr_borrowed(a)?;
                            let ok = v.ty == Ty::Str || v.ty == Ty::Ref(Box::new(Ty::Str));
                            if !ok {
                                return Err(self.err(
                                    a.line,
                                    format!("内建原语 `{}` 参数类型不匹配：期望 str，实际 {}", callee[0], v.ty.display()),
                                ));
                            }
                            argv.push(v.vreg);
                        }
                        other => {
                            let v = self.expr(a)?;
                            if v.ty != Ty::Never && v.ty != *other {
                                return Err(self.err(
                                    a.line,
                                    format!("内建原语 `{}` 参数类型不匹配：期望 {}，实际 {}", callee[0], other.display(), v.ty.display()),
                                ));
                            }
                            argv.push(v.vreg);
                        }
                    }
                }
                let dst = if rty == Ty::Unit || rty == Ty::Never { None } else { Some(self.temp()) };
                self.emit(LInst::Builtin {
                    dst,
                    id: bid as u32,
                    name: callee[0].clone(),
                    args: argv,
                    ret: rty.clone(),
                });
                if bid == Builtin::Panic {
                    // panic 不返回；为保证控制流闭合，补一条不可达的返回路径（运行时不会执行到这里） | EN: panic does not return; append an unreachable return path for control-flow closure (never executed at runtime)
                    self.emit(LInst::Return(None));
                }
                return Ok(Val { vreg: dst.unwrap_or(0), ty: rty });
            }
        }
        // 1.5 枚举变体构造 `枚举::变体(...)`（M2：带负载变体尚未支持，给出明确诊断） | EN: 1.5 Enum variant construction `Enum::Variant(...)` (M2: payload variants unsupported; emit a clear diagnostic)
        if callee.len() >= 2 {
            if let Some(canon) = self.t.resolve_enum(&self.module, &callee[..callee.len() - 1]) {
                let (_, _, plen) = self.lookup_variant(&canon, callee, line)?;
                if plen > 0 {
                    return Err(self.err(
                        line,
                        format!("枚举 `{}` 的带负载变体 `{}` 尚未支持（M2 当前仅支持无负载变体）", canon, callee[callee.len() - 1]),
                    ));
                }
                return Err(self.err(
                    line,
                    format!("无负载枚举变体 `{}` 不能以函数形式调用，请直接写 `{}`", callee.join("::"), callee.join("::")),
                ));
            }
        }
        // 2. 用户函数（含 `类型::关联函数` 回退查找） | EN: 2. User functions (including `Type::associated_fn` fallback lookup)
        let sig = match self.t.resolve_fn(&self.module, callee) {
            Some(s) => s.clone(),
            None => match self.resolve_assoc_fn(callee, line)? {
                Some(s) => s,
                None => return Err(self.err(line, format!("未定义的函数 `{}`", callee.join("::")))),
            },
        };
        if args.len() != sig.params.len() {
            return Err(self.err(
                line,
                format!("函数 `{}` 需要 {} 个参数，实际传入 {} 个", sig.sym, sig.params.len(), args.len()),
            ));
        }
        if sig.is_unsafe {
            if self.unsafe_depth == 0 {
                return Err(self.err(
                    line,
                    format!("不安全操作：调用不安全函数 `{}` 必须位于显式 unsafe 块内", sig.sym),
                ));
            }
            self.record_unsafe_op(&format!("unsafe_fn:{}", sig.sym));
        }
        let argv = self.lower_call_args(&sig.sym, args, &sig.params)?;
        let dst = if sig.ret == Ty::Unit || sig.ret == Ty::Never { None } else { Some(self.temp()) };
        self.emit(LInst::Call { dst, ret: sig.ret.clone(), func: sig.sym.clone(), args: argv });
        Ok(Val { vreg: dst.unwrap_or(0), ty: sig.ret.clone() })
    }

    /// 实参降级（函数调用与方法调用共用）：按形参类型处理借用实参 `&x` / `&mut x` / 标量值 | EN: Argument lowering (shared by calls and method calls): handle borrow args `&x` / `&mut x` / scalar values per parameter type
    fn lower_call_args(&mut self, target: &str, args: &[Expr], params: &[Ty]) -> Result<Vec<VReg>, Diag> {
        let mut argv = Vec::new();
        for (a, pt) in args.iter().zip(params.iter()) {
            match pt {
                Ty::Ref(inner_ty) => match &a.kind {
                    ExprKind::Ref(ie) => {
                        let v = self.lower_ref_operand(ie)?;
                        if v.ty != **inner_ty {
                            return Err(self.err(
                                a.line,
                                format!("借用实参类型不匹配：期望 &{}，实际 &{}", inner_ty.display(), v.ty.display()),
                            ));
                        }
                        argv.push(v.vreg);
                    }
                    _ => {
                        let v = self.expr_borrowed(a)?;
                        if v.ty != *pt {
                            return Err(self.err(
                                a.line,
                                format!(
                                    "函数 `{}` 参数类型不匹配：期望 {}（请显式写 &x 或传入借用变量），实际 {}",
                                    target,
                                    pt.display(),
                                    v.ty.display()
                                ),
                            ));
                        }
                        argv.push(v.vreg);
                    }
                },
                Ty::RefMut(inner_ty) => match &a.kind {
                    ExprKind::RefMut(ie) => {
                        let v = self.lower_mut_ref_operand(ie)?;
                        if v.ty != **inner_ty {
                            return Err(self.err(
                                a.line,
                                format!(
                                    "可变借用实参类型不匹配：期望 &mut {}，实际 &mut {}",
                                    inner_ty.display(),
                                    v.ty.display()
                                ),
                            ));
                        }
                        argv.push(v.vreg);
                    }
                    _ => {
                        // 允许把已有的可变借用绑定转交给形参（不新建借用，源仍被独占） | EN: allow transferring an existing mutable-borrow binding to a parameter (no new borrow; source remains exclusively borrowed)
                        if let ExprKind::Ident(n) = &a.kind {
                            if let Some(idx) = self.find_local(n) {
                                if self.locals[idx].ty == *pt && !self.locals[idx].moved {
                                    let vreg = match self.locals[idx].ref_source {
                                        Some(src) => self.locals[src].vreg,
                                        None => self.locals[idx].vreg,
                                    };
                                    argv.push(vreg);
                                    continue;
                                }
                            }
                        }
                        return Err(self.err(
                            a.line,
                            format!("函数 `{}` 参数类型不匹配：期望 {}（请显式写 `&mut 变量`）", target, pt.display()),
                        ));
                    }
                },
                other => {
                    let v = self.expr(a)?;
                    if v.ty != Ty::Never && v.ty != *other {
                        return Err(self.err(
                            a.line,
                            format!("函数 `{}` 参数类型不匹配：期望 {}，实际 {}", target, other.display(), v.ty.display()),
                        ));
                    }
                    argv.push(v.vreg);
                }
            }
        }
        Ok(argv)
    }

    /// `类型::关联函数(...)` 回退解析：前缀解析为结构体或枚举，再查方法表（要求无 self） | EN: `Type::associated_fn(...)` fallback resolution: resolve prefix as struct or enum, then look up method table (must have no self)
    fn resolve_assoc_fn(&self, callee: &[String], line: u32) -> Result<Option<FnSig>, Diag> {
        if callee.len() < 2 {
            return Ok(None);
        }
        let prefix = &callee[..callee.len() - 1];
        let name = &callee[callee.len() - 1];
        let Some(canon) = self.t.resolve_struct(&self.module, prefix).or_else(|| self.t.resolve_enum(&self.module, prefix)) else {
            return Ok(None);
        };
        let Some(sym) = self.t.methods.get(&canon).and_then(|m| m.get(name)) else {
            return Ok(None);
        };
        let sig = self.t.fns.get(sym).unwrap().clone();
        if sig.self_kind.is_some() {
            return Err(self.err(
                line,
                format!("`{}::{}` 是实例方法（需要 self），不能以关联函数 `::` 形式调用", canon, name),
            ));
        }
        Ok(Some(sig))
    }

    /// 用户自定义方法调用（结构体/枚举的 impl 方法） | EN: User-defined method call (struct/enum impl method)
    fn user_method_call(
        &mut self,
        canon: &str,
        rty: &Ty,
        rv: VReg,
        local_idx: Option<usize>,
        name: &str,
        args: &[Expr],
        line: u32,
    ) -> Result<Val, Diag> {
        let Some(sym) = self.t.methods.get(canon).and_then(|m| m.get(name)).cloned() else {
            let mut avail: Vec<String> = self.t.methods.get(canon).map(|m| m.keys().cloned().collect()).unwrap_or_default();
            avail.sort();
            let hint = if avail.is_empty() { String::new() } else { format!("（可用：{}）", avail.join("/")) };
            return Err(self.err(line, format!("类型 {} 没有方法 `{}`{}", canon, name, hint)));
        };
        let sig = self.t.fns.get(&sym).unwrap().clone();
        let Some(sk) = sig.self_kind else {
            let short = canon.rsplit("::").next().unwrap_or(canon);
            return Err(self.err(
                line,
                format!("`{}::{}` 是关联函数（无 self），请用 `{}::{}` 形式调用", canon, name, short, name),
            ));
        };
        if args.len() + 1 != sig.params.len() {
            return Err(self.err(
                line,
                format!("方法 `{}` 需要 {} 个参数（不含 self），实际 {} 个", sym, sig.params.len() - 1, args.len()),
            ));
        }
        let is_ref_recv = matches!(rty, Ty::Ref(_) | Ty::RefMut(_));
        let recv_vreg = match sk {
            SelfKind::Ref => rv,
            SelfKind::Value => {
                if is_ref_recv {
                    return Err(self.err(
                        line,
                        format!("不能通过借用接收者按值调用方法 `{}`（该方法的 self 未声明为 &self）", sym),
                    ));
                }
                if let Some(idx) = local_idx {
                    if !rty.is_copy() {
                        self.check_not_borrowed(idx, line, "按值传入方法 self")?;
                        self.locals[idx].moved = true;
                    }
                }
                rv
            }
            SelfKind::RefMut => {
                return Err(self.err(line, format!("暂不支持 `&mut self` 方法 `{}`", sym)));
            }
        };
        let argv_tail = self.lower_call_args(&sig.sym, args, &sig.params[1..])?;
        let mut argv = vec![recv_vreg];
        argv.extend(argv_tail);
        if sig.is_unsafe {
            if self.unsafe_depth == 0 {
                return Err(self.err(line, format!("不安全操作：调用不安全方法 `{}` 必须位于显式 unsafe 块内", sig.sym)));
            }
            self.record_unsafe_op(&format!("unsafe_fn:{}", sig.sym));
        }
        let dst = if sig.ret == Ty::Unit || sig.ret == Ty::Never { None } else { Some(self.temp()) };
        self.emit(LInst::Call { dst, ret: sig.ret.clone(), func: sig.sym.clone(), args: argv });
        Ok(Val { vreg: dst.unwrap_or(0), ty: sig.ret.clone() })
    }

    fn method_call(&mut self, recv: &Expr, name: &str, args: &[Expr], line: u32) -> Result<Val, Diag> {
        // 解析接收者：局部变量允许可变方法；临时值只读 | EN: Resolve receiver: mutable methods allowed on locals; temporaries are read-only
        let (rv, rty, local_idx) = match &recv.kind {
            ExprKind::Ident(n) => {
                if let Some(idx) = self.find_local(n) {
                    if self.locals[idx].moved {
                        return Err(self.err(line, format!("所有权错误：变量 `{}` 已被移动", n)));
                    }
                    self.check_not_mut_borrowed(idx, line, "调用方法")?;
                    (self.locals[idx].vreg, self.locals[idx].ty.clone(), Some(idx))
                } else if let Some((ty, val)) = self.t.resolve_const(&self.module, &[n.clone()]) {
                    // M2：常量值作为只读临时接收者（例如 `GREET.clone()`） | EN: M2: constant values serve as read-only temporary receivers (e.g. `GREET.clone()`)
                    let v = self.emit_const_val(ty, val);
                    (v.vreg, v.ty, None)
                } else {
                    return Err(self.err(line, format!("未定义的变量 `{}`", n)));
                }
            }
            _ => {
                let v = self.expr_borrowed(recv)?;
                (v.vreg, v.ty, None)
            }
        };
        let is_ref = matches!(rty, Ty::Ref(_) | Ty::RefMut(_));
        let base_ty = match &rty {
            Ty::Ref(inner) | Ty::RefMut(inner) => (**inner).clone(),
            other => other.clone(),
        };

        // 修改性方法的前置校验 | EN: precondition check for mutating methods
        let require_mutable = |fc: &FnChecker, idx: Option<usize>| -> Result<(), Diag> {
            let idx = idx.ok_or_else(|| fc.err(line, format!("方法 `{}` 需要可变的局部变量接收者", name)))?;
            if is_ref {
                return Err(fc.err(line, format!("不能通过借用调用修改方法 `{}`", name)));
            }
            if !fc.locals[idx].mutable {
                return Err(fc.err(line, format!("变量 `{}` 不可变，不能调用修改方法 `{}`（需要 let mut）", fc.locals[idx].name, name)));
            }
            fc.check_not_borrowed(idx, line, "修改")?;
            Ok(())
        };

        match base_ty {
            Ty::Str => match name {
                "len" => {
                    self.arity(name, args, 0, line)?;
                    let dst = self.temp();
                    self.emit(LInst::StrLen { dst, s: rv });
                    Ok(Val { vreg: dst, ty: Ty::I64 })
                }
                "is_empty" => {
                    self.arity(name, args, 0, line)?;
                    let dst = self.temp();
                    self.emit(LInst::StrLen { dst, s: rv });
                    let z = self.temp();
                    self.emit(LInst::Const { dst: z, val: ConstVal::I64(0) });
                    let res = self.temp();
                    self.emit(LInst::Bin { op: LBinOp::EqI, dst: res, a: dst, b: z });
                    Ok(Val { vreg: res, ty: Ty::Bool })
                }
                "clone" => {
                    self.arity(name, args, 0, line)?;
                    let dst = self.temp();
                    self.emit(LInst::StrClone { dst, s: rv });
                    Ok(Val { vreg: dst, ty: Ty::Str })
                }
                "byte_at" => {
                    self.arity(name, args, 1, line)?;
                    let iv = self.expr(&args[0])?;
                    if iv.ty != Ty::I64 && iv.ty != Ty::Never {
                        return Err(self.err(line, "byte_at 参数必须是 i64"));
                    }
                    let dst = self.temp();
                    self.emit(LInst::StrByte { dst, s: rv, idx: iv.vreg });
                    Ok(Val { vreg: dst, ty: Ty::I64 })
                }
                "slice" => {
                    self.arity(name, args, 2, line)?;
                    let a = self.expr(&args[0])?;
                    let b = self.expr(&args[1])?;
                    if (a.ty != Ty::I64 && a.ty != Ty::Never) || (b.ty != Ty::I64 && b.ty != Ty::Never) {
                        return Err(self.err(line, "slice 参数必须是 i64"));
                    }
                    let dst = self.temp();
                    self.emit(LInst::StrSlice { dst, s: rv, start: a.vreg, end: b.vreg });
                    Ok(Val { vreg: dst, ty: Ty::Str })
                }
                other => Err(self.err(line, format!("str 没有方法 `{}`（可用：len/is_empty/clone/byte_at/slice）", other))),
            },
            Ty::Array(elem) => match name {
                "len" => {
                    self.arity(name, args, 0, line)?;
                    let dst = self.temp();
                    self.emit(LInst::ArrLen { dst, arr: rv });
                    Ok(Val { vreg: dst, ty: Ty::I64 })
                }
                "is_empty" => {
                    self.arity(name, args, 0, line)?;
                    let dst = self.temp();
                    self.emit(LInst::ArrLen { dst, arr: rv });
                    let z = self.temp();
                    self.emit(LInst::Const { dst: z, val: ConstVal::I64(0) });
                    let res = self.temp();
                    self.emit(LInst::Bin { op: LBinOp::EqI, dst: res, a: dst, b: z });
                    Ok(Val { vreg: res, ty: Ty::Bool })
                }
                "clone" => {
                    self.arity(name, args, 0, line)?;
                    let dst = self.temp();
                    self.emit(LInst::ArrClone { dst, arr: rv });
                    Ok(Val { vreg: dst, ty: Ty::Array(elem) })
                }
                "get" => {
                    self.arity(name, args, 1, line)?;
                    let iv = self.expr(&args[0])?;
                    if iv.ty != Ty::I64 && iv.ty != Ty::Never {
                        return Err(self.err(line, "get 参数必须是 i64"));
                    }
                    let dst = self.temp();
                    self.emit(LInst::ArrGet { dst, arr: rv, idx: iv.vreg });
                    Ok(Val { vreg: dst, ty: (*elem).clone() })
                }
                "push" => {
                    self.arity(name, args, 1, line)?;
                    require_mutable(self, local_idx)?;
                    let v = self.expr(&args[0])?;
                    if v.ty != Ty::Never && v.ty != *elem {
                        return Err(self.err(line, format!("push 元素类型不匹配：期望 {}，实际 {}", elem.display(), v.ty.display())));
                    }
                    self.emit(LInst::ArrPush { arr: rv, val: v.vreg });
                    Ok(Val { vreg: 0, ty: Ty::Unit })
                }
                "pop" => {
                    self.arity(name, args, 0, line)?;
                    require_mutable(self, local_idx)?;
                    let dst = self.temp();
                    self.emit(LInst::ArrPop { dst, arr: rv });
                    Ok(Val { vreg: dst, ty: (*elem).clone() })
                }
                "set" => {
                    self.arity(name, args, 2, line)?;
                    require_mutable(self, local_idx)?;
                    let iv = self.expr(&args[0])?;
                    if iv.ty != Ty::I64 && iv.ty != Ty::Never {
                        return Err(self.err(line, "set 下标必须是 i64"));
                    }
                    let v = self.expr(&args[1])?;
                    if v.ty != Ty::Never && v.ty != *elem {
                        return Err(self.err(line, format!("set 元素类型不匹配：期望 {}，实际 {}", elem.display(), v.ty.display())));
                    }
                    self.emit(LInst::ArrSet { arr: rv, idx: iv.vreg, val: v.vreg });
                    Ok(Val { vreg: 0, ty: Ty::Unit })
                }
                other => Err(self.err(line, format!("数组没有方法 `{}`（可用：len/is_empty/clone/get/push/pop/set）", other))),
            },
            Ty::Struct(canon) | Ty::Enum(canon) => {
                self.user_method_call(&canon, &rty, rv, local_idx, name, args, line)
            }
            other => Err(self.err(line, format!("类型 {} 没有方法 `{}`", other.display(), name))),
        }
    }

    fn arity(&self, name: &str, args: &[Expr], want: usize, line: u32) -> Result<(), Diag> {
        if args.len() != want {
            return Err(self.err(line, format!("方法 `{}` 需要 {} 个参数，实际 {}", name, want, args.len())));
        }
        Ok(())
    }
}