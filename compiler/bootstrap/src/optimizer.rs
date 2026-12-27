//! LIR 优化器 v1（M2 施工段） | EN: LIR optimizer v1 (M2 milestone)
//!
//! 优化通道（均在单个 `LirFunc` 的 LIR 上完成，不改变语言语义，各原生后端共享收益）： | EN: Optimization passes (all operate on a single `LirFunc` LIR, preserve language semantics, shared by all native backends):
//!   1. 常量折叠与基本块内常量传播：i64/bool/f64 字面量运算、字符串拼接、比较与逻辑运算； | EN: 1. Constant folding and intra-block constant propagation: i64/bool/f64 literal ops, string concatenation, comparisons and logic;
//!      溢出按回绕语义与运行时一致；除零 / 非法移位 / `i64::MIN / -1` 不折叠（保留运行时陷阱或语义）。 | EN: Overflow wraps like the runtime; division by zero / invalid shift / `i64::MIN / -1` are not folded (keep runtime traps/semantics).
//!   2. 代数化简：`x+0`、`x-0`、`0+x`、`x*1`、`1*x`、`x|0`、`x^0`、`x&-1`、`x<<0`、`x>>0`、`x&&true`、`x||false` 等恒等变换。 | EN: 2. Algebraic simplification: `x+0`, `x-0`, `0+x`, `x*1`, `1*x`, `x|0`, `x^0`, `x&-1`, `x<<0`, `x>>0`, `x&&true`, `x||false`, etc.
//!   3. 跳转简化与不可达代码删除：删除跳转到紧随标签的 `Jump`，串联 `Jump → Label → Jump`， | EN: 3. Jump simplification and unreachable-code elimination: remove `Jump` to the immediately following label, chain `Jump -> Label -> Jump`,
//!      基于标签可达性分析删除永不执行的指令（含死标签）。 | EN: Delete never-executed instructions (including dead labels) based on label reachability analysis.
//!   4. 死代码消除（DCE）：在控制流图（CFG）上做反向活跃变量数据流分析至不动点， | EN: 4. Dead code elimination (DCE): backward liveness dataflow analysis on the CFG to a fixed point,
//!      删除结果永不被使用且无副作用的纯指令（Const/Copy/加减乘/位运算/一元运算/类型转换）； | EN: Delete pure instructions whose results are never used and have no side effects (Const/Copy/add-sub-mul/bit ops/unary ops/casts);
//!      除法、取余因可能产生运行时陷阱而**不删除**。 | EN: Division and remainder are **not deleted** because they may trap at runtime.
//!   5. 虚拟寄存器槽位收缩：按实际引用的最大虚拟寄存器重算 `vreg_count`（不小于参数个数）。 | EN: 5. Shrink virtual-register slots: recompute `vreg_count` from the highest referenced vreg (at least parameter count).
//!
//! 关闭方式：`li build ... -O0`（`BuildCtx.opt_level = 0`）；默认 `-O1`。 | EN: Disable with `li build ... -O0` (`BuildCtx.opt_level = 0`); default `-O1`.

use crate::lir::*;
use std::collections::{HashMap, HashSet};

/// 优化统计（用于 `-v` 报告与测试断言） | EN: Optimization statistics (used for `-v` reports and test assertions)
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub struct OptStats {
    pub folded: u32,
    pub simplified: u32,
    pub dead_removed: u32,
    pub unreachable_removed: u32,
    pub jumps_removed: u32,
}

impl OptStats {
    pub fn total(&self) -> u32 {
        self.folded + self.simplified + self.dead_removed + self.unreachable_removed + self.jumps_removed
    }
    pub fn add(&mut self, o: &OptStats) {
        self.folded += o.folded;
        self.simplified += o.simplified;
        self.dead_removed += o.dead_removed;
        self.unreachable_removed += o.unreachable_removed;
        self.jumps_removed += o.jumps_removed;
    }
}

/// 优化整个已检查程序（入口：前端完成后、写缓存与原生代码生成之前调用） | EN: Optimize the whole checked program (called after front-end completes, before cache write/code generation)
pub fn optimize_program(prog: &mut CheckedProgram) -> OptStats {
    let mut total = OptStats::default();
    for f in prog.funcs.iter_mut() {
        let s = optimize_func(f);
        total.add(&s);
    }
    total
}

/// 优化单个函数；循环执行各通道直到不再变化（最多 8 轮，保证终止） | EN: Optimize one function; iterate all passes until nothing changes (at most 8 rounds to guarantee termination)
pub fn optimize_func(f: &mut LirFunc) -> OptStats {
    let mut total = OptStats::default();
    for _ in 0..8 {
        let mut round = OptStats::default();
        round.folded += fold_constants(f);
        round.simplified += simplify_identities(f);
        let j = simplify_jumps(f);
        round.jumps_removed += j;
        let u = remove_unreachable(f);
        round.unreachable_removed += u;
        let d = eliminate_dead_code(f);
        round.dead_removed += d;
        if round.total() == 0 {
            break;
        }
        total.add(&round);
    }
    shrink_vregs(f);
    total
}

fn const_i64(v: &ConstVal) -> Option<i64> {
    match v {
        ConstVal::I64(x) => Some(*x),
        _ => None,
    }
}

fn const_bool(v: &ConstVal) -> Option<bool> {
    match v {
        ConstVal::Bool(b) => Some(*b),
        _ => None,
    }
}

/// 二元常量折叠；无法折叠（类型不匹配、可能陷阱或精度语义复杂）返回 None | EN: Binary constant folding; return None when not foldable (type mismatch, potential trap, or complex precision semantics)
fn eval_bin(op: LBinOp, a: &ConstVal, b: &ConstVal) -> Option<ConstVal> {
    if let (Some(x), Some(y)) = (const_i64(a), const_i64(b)) {
        return match op {
            LBinOp::AddI => Some(ConstVal::I64(x.wrapping_add(y))),
            LBinOp::SubI => Some(ConstVal::I64(x.wrapping_sub(y))),
            LBinOp::MulI => Some(ConstVal::I64(x.wrapping_mul(y))),
            // 除零、i64::MIN / -1 保留到运行时（与原生后端陷阱/行为保持一致） | EN: Division by zero and i64::MIN / -1 are left to runtime (consistent with native backend behavior)
            LBinOp::DivI => {
                if y == 0 || (x == i64::MIN && y == -1) {
                    None
                } else {
                    Some(ConstVal::I64(x / y))
                }
            }
            LBinOp::RemI => {
                if y == 0 || (x == i64::MIN && y == -1) {
                    None
                } else {
                    Some(ConstVal::I64(x % y))
                }
            }
            LBinOp::BitAnd => Some(ConstVal::I64(x & y)),
            LBinOp::BitOr => Some(ConstVal::I64(x | y)),
            LBinOp::BitXor => Some(ConstVal::I64(x ^ y)),
            LBinOp::Shl => {
                if (0..64).contains(&y) {
                    Some(ConstVal::I64(x.wrapping_shl(y as u32)))
                } else {
                    None
                }
            }
            LBinOp::Shr => {
                if (0..64).contains(&y) {
                    Some(ConstVal::I64(x.wrapping_shr(y as u32)))
                } else {
                    None
                }
            }
            LBinOp::EqI => Some(ConstVal::Bool(x == y)),
            LBinOp::NeI => Some(ConstVal::Bool(x != y)),
            LBinOp::LtI => Some(ConstVal::Bool(x < y)),
            LBinOp::LeI => Some(ConstVal::Bool(x <= y)),
            LBinOp::GtI => Some(ConstVal::Bool(x > y)),
            LBinOp::GeI => Some(ConstVal::Bool(x >= y)),
            _ => None,
        };
    }
    if let (ConstVal::F64(x), ConstVal::F64(y)) = (a, b) {
        return match op {
            LBinOp::AddF => Some(ConstVal::F64(x + y)),
            LBinOp::SubF => Some(ConstVal::F64(x - y)),
            LBinOp::MulF => Some(ConstVal::F64(x * y)),
            LBinOp::DivF => Some(ConstVal::F64(x / y)),
            LBinOp::EqF => Some(ConstVal::Bool(*x == *y)),
            LBinOp::NeF => Some(ConstVal::Bool(*x != *y)),
            LBinOp::LtF => Some(ConstVal::Bool(*x < *y)),
            LBinOp::LeF => Some(ConstVal::Bool(*x <= *y)),
            LBinOp::GtF => Some(ConstVal::Bool(*x > *y)),
            LBinOp::GeF => Some(ConstVal::Bool(*x >= *y)),
            _ => None,
        };
    }
    if let (Some(x), Some(y)) = (const_bool(a), const_bool(b)) {
        return match op {
            LBinOp::EqBool => Some(ConstVal::Bool(x == y)),
            LBinOp::NeBool => Some(ConstVal::Bool(x != y)),
            LBinOp::AndBool => Some(ConstVal::Bool(x && y)),
            LBinOp::OrBool => Some(ConstVal::Bool(x || y)),
            _ => None,
        };
    }
    if let (ConstVal::Str(x), ConstVal::Str(y)) = (a, b) {
        return match op {
            LBinOp::AddStr => Some(ConstVal::Str(format!("{}{}", x, y))),
            LBinOp::EqStr => Some(ConstVal::Bool(x == y)),
            LBinOp::NeStr => Some(ConstVal::Bool(x != y)),
            _ => None,
        };
    }
    None
}

/// 通道 1：常量折叠 + 基本块内常量传播（遇到 Label 清空已知常量表，保证循环/分支汇合安全） | EN: Pass 1: constant folding + intra-block constant propagation (clear known constants at Label to keep loop/branch merges safe)
fn fold_constants(f: &mut LirFunc) -> u32 {
    let mut folded = 0u32;
    let mut known: HashMap<VReg, ConstVal> = HashMap::new();
    for inst in f.insts.iter_mut() {
        match inst {
            LInst::Label(_) => {
                known.clear();
            }
            LInst::Const { dst, val } => {
                if matches!(val, ConstVal::I64(_) | ConstVal::Bool(_) | ConstVal::Str(_)) {
                    known.insert(*dst, val.clone());
                } else {
                    known.remove(dst);
                }
            }
            LInst::Copy { dst, src } => {
                if let Some(val) = known.get(src).cloned() {
                    // 源值是已知常量：把复制变为常量装载（便于后续传播；同样正确） | EN: The source is a known constant: turn Copy into a constant load (helps later propagation; equally correct)
                    known.insert(*dst, val.clone());
                    *inst = LInst::Const { dst: *dst, val };
                    folded += 1;
                } else {
                    known.remove(dst);
                }
            }
            LInst::Bin { op, dst, a, b } => {
                let va = known.get(a).cloned();
                let vb = known.get(b).cloned();
                let folded_val = match (&va, &vb) {
                    (Some(x), Some(y)) => eval_bin(*op, x, y),
                    _ => None,
                };
                if let Some(val) = folded_val {
                    let d = *dst;
                    known.insert(d, val.clone());
                    *inst = LInst::Const { dst: d, val };
                    folded += 1;
                } else {
                    known.remove(dst);
                }
            }
            LInst::Un { op, dst, a } => {
                let val = known.get(a).and_then(|v| match (op, v) {
                    (LUnOp::NegI, ConstVal::I64(x)) => Some(ConstVal::I64(x.wrapping_neg())),
                    (LUnOp::NegF, ConstVal::F64(x)) => Some(ConstVal::F64(-x)),
                    (LUnOp::NotBool, ConstVal::Bool(x)) => Some(ConstVal::Bool(!x)),
                    _ => None,
                });
                if let Some(val) = val {
                    let d = *dst;
                    known.insert(d, val.clone());
                    *inst = LInst::Const { dst: d, val };
                    folded += 1;
                } else {
                    known.remove(dst);
                }
            }
            LInst::Call { dst, .. } | LInst::Builtin { dst, .. } => {
                if let Some(d) = dst {
                    known.remove(d);
                }
            }
            LInst::ArrNew { dst, .. }
            | LInst::ArrLit { dst, .. }
            | LInst::ArrGet { dst, .. }
            | LInst::ArrPop { dst, .. }
            | LInst::ArrClone { dst, .. }
            | LInst::StrClone { dst, .. }
            | LInst::StrLen { dst, .. }
            | LInst::StrByte { dst, .. }
            | LInst::StrSlice { dst, .. }
            | LInst::StructNew { dst, .. }
            | LInst::FieldGet { dst, .. } => {
                known.remove(dst);
            }
            LInst::Cast { dst, .. } => {
                known.remove(dst);
            }
            _ => {}
        }
    }
    folded
}

/// 通道 2：代数化简（使用已知常量信息，仅做严格等价的恒等变换） | EN: Pass 2: algebraic simplification (uses known constants; only strictly equivalent identities)
fn simplify_identities(f: &mut LirFunc) -> u32 {
    let mut simplified = 0u32;
    let mut known: HashMap<VReg, ConstVal> = HashMap::new();
    for inst in f.insts.iter_mut() {
        match inst {
            LInst::Label(_) => known.clear(),
            LInst::Const { dst, val } => {
                if matches!(val, ConstVal::I64(_) | ConstVal::Bool(_) | ConstVal::Str(_)) {
                    known.insert(*dst, val.clone());
                } else {
                    known.remove(dst);
                }
            }
            LInst::Copy { dst, src } => {
                // 与常量折叠协同：此处不改写，只更新表 | EN: works with constant folding: do not rewrite here, only update the table
                if known.contains_key(src) {
                    let v = known[src].clone();
                    known.insert(*dst, v);
                } else {
                    known.remove(dst);
                }
            }
            LInst::Bin { op, dst, a, b } => {
                let (d, av, bv, opv) = (*dst, *a, *b, *op);
                let ka = known.get(&av).cloned();
                let kb = known.get(&bv).cloned();
                let replacement: Option<LInst> = match (opv, &ka, &kb) {
                    (LBinOp::AddI, _, Some(ConstVal::I64(0))) => Some(LInst::Copy { dst: d, src: av }),
                    (LBinOp::AddI, Some(ConstVal::I64(0)), _) => Some(LInst::Copy { dst: d, src: bv }),
                    (LBinOp::SubI, _, Some(ConstVal::I64(0))) => Some(LInst::Copy { dst: d, src: av }),
                    (LBinOp::MulI, _, Some(ConstVal::I64(1))) => Some(LInst::Copy { dst: d, src: av }),
                    (LBinOp::MulI, Some(ConstVal::I64(1)), _) => Some(LInst::Copy { dst: d, src: bv }),
                    (LBinOp::BitOr, _, Some(ConstVal::I64(0))) => Some(LInst::Copy { dst: d, src: av }),
                    (LBinOp::BitOr, Some(ConstVal::I64(0)), _) => Some(LInst::Copy { dst: d, src: bv }),
                    (LBinOp::BitXor, _, Some(ConstVal::I64(0))) => Some(LInst::Copy { dst: d, src: av }),
                    (LBinOp::BitXor, Some(ConstVal::I64(0)), _) => Some(LInst::Copy { dst: d, src: bv }),
                    (LBinOp::BitAnd, _, Some(ConstVal::I64(-1))) => Some(LInst::Copy { dst: d, src: av }),
                    (LBinOp::BitAnd, Some(ConstVal::I64(-1)), _) => Some(LInst::Copy { dst: d, src: bv }),
                    (LBinOp::Shl, _, Some(ConstVal::I64(0))) => Some(LInst::Copy { dst: d, src: av }),
                    (LBinOp::Shr, _, Some(ConstVal::I64(0))) => Some(LInst::Copy { dst: d, src: av }),
                    (LBinOp::AndBool, _, Some(ConstVal::Bool(true))) => Some(LInst::Copy { dst: d, src: av }),
                    (LBinOp::AndBool, Some(ConstVal::Bool(true)), _) => Some(LInst::Copy { dst: d, src: bv }),
                    (LBinOp::OrBool, _, Some(ConstVal::Bool(false))) => Some(LInst::Copy { dst: d, src: av }),
                    (LBinOp::OrBool, Some(ConstVal::Bool(false)), _) => Some(LInst::Copy { dst: d, src: bv }),
                    _ => None,
                };
                if let Some(new_inst) = replacement {
                    let src_known = match &new_inst {
                        LInst::Copy { src, .. } => known.get(src).cloned(),
                        _ => None,
                    };
                    *inst = new_inst;
                    match src_known {
                        Some(v) => {
                            known.insert(d, v);
                        }
                        None => {
                            known.remove(&d);
                        }
                    }
                    simplified += 1;
                } else {
                    known.remove(&d);
                }
            }
            LInst::Un { dst, .. } | LInst::Cast { dst, .. } => {
                known.remove(dst);
            }
            LInst::Call { dst, .. } | LInst::Builtin { dst, .. } => {
                if let Some(d) = dst {
                    known.remove(d);
                }
            }
            LInst::ArrNew { dst, .. }
            | LInst::ArrLit { dst, .. }
            | LInst::ArrGet { dst, .. }
            | LInst::ArrPop { dst, .. }
            | LInst::ArrClone { dst, .. }
            | LInst::StrClone { dst, .. }
            | LInst::StrLen { dst, .. }
            | LInst::StrByte { dst, .. }
            | LInst::StrSlice { dst, .. }
            | LInst::StructNew { dst, .. }
            | LInst::FieldGet { dst, .. } => {
                known.remove(dst);
            }
            _ => {}
        }
    }
    simplified
}

/// 通道 3：跳转简化——串接 `Label(t) → Jump(t2)`，删除跳转到紧随标签的 Jump | EN: Pass 3: jump simplification — chain `Label(t) -> Jump(t2)`, remove Jump to immediately following label
fn simplify_jumps(f: &mut LirFunc) -> u32 {
    let mut removed = 0u32;
    let mut label_pos: HashMap<u32, usize> = HashMap::new();
    for (i, inst) in f.insts.iter().enumerate() {
        if let LInst::Label(id) = inst {
            label_pos.entry(*id).or_insert(i);
        }
    }
    // 预计算每个标签被“直接尾随 Jump”时的最终目标 | EN: Precompute the final target when each label is directly followed by Jump
    let resolve = |start: u32, label_pos: &HashMap<u32, usize>, insts: &[LInst]| -> u32 {
        let mut t = start;
        for _ in 0..64 {
            if let Some(&p) = label_pos.get(&t) {
                let q = p + 1;
                // 连续多个标签：取第一个标签后紧跟的指令 | EN: Consecutive labels: take the instruction immediately after the first label
                if q < insts.len() {
                    if let LInst::Label(_) = insts[q] {
                        // 不追（由迭代处理）；仅处理直接紧跟 Jump 的情况 | EN: do not chase further (handled by iteration); only handle the case immediately followed by Jump
                    }
                    if let LInst::Jump(t2) = &insts[q] {
                        if *t2 != t {
                            t = *t2;
                            continue;
                        }
                    }
                }
            }
            break;
        }
        t
    };
    let targets: Vec<(usize, u32)> = f
        .insts
        .iter()
        .enumerate()
        .filter_map(|(i, inst)| match inst {
            LInst::Jump(t) => Some((i, resolve(*t, &label_pos, &f.insts))),
            LInst::JumpIfFalse { target, .. } | LInst::JumpIfTrue { target, .. } => {
                Some((i, resolve(*target, &label_pos, &f.insts)))
            }
            _ => None,
        })
        .collect();
    for (i, nt) in targets {
        match &mut f.insts[i] {
            LInst::Jump(t) => *t = nt,
            LInst::JumpIfFalse { target, .. } | LInst::JumpIfTrue { target, .. } => *target = nt,
            _ => {}
        }
    }
    // 删除“跳到紧随其后的标签”的 Jump（可重复，因为可能产生新的相邻关系） | EN: Remove a Jump to the immediately following label (repeatable as new adjacency may appear)
    loop {
        let mut changed = false;
        let mut out: Vec<LInst> = Vec::with_capacity(f.insts.len());
        let mut i = 0;
        while i < f.insts.len() {
            if let LInst::Jump(t) = &f.insts[i] {
                if let Some(LInst::Label(t2)) = f.insts.get(i + 1) {
                    if t == t2 {
                        removed += 1;
                        changed = true;
                        i += 1;
                        continue;
                    }
                }
            }
            out.push(f.insts[i].clone());
            i += 1;
        }
        f.insts = out;
        if !changed {
            break;
        }
    }
    removed
}

/// 通道 4：基于标签的可达性分析，删除永不执行的指令 | EN: Pass 4: label-based reachability analysis, delete never-executed instructions
fn remove_unreachable(f: &mut LirFunc) -> u32 {
    let n = f.insts.len();
    if n == 0 {
        return 0;
    }
    let mut label_pos: HashMap<u32, usize> = HashMap::new();
    for (i, inst) in f.insts.iter().enumerate() {
        if let LInst::Label(id) = inst {
            label_pos.insert(*id, i);
        }
    }
    let mut reach = vec![false; n];
    let mut work: Vec<usize> = vec![0];
    while let Some(i) = work.pop() {
        if i >= n || reach[i] {
            continue;
        }
        reach[i] = true;
        match &f.insts[i] {
            LInst::Jump(t) => {
                if let Some(&p) = label_pos.get(t) {
                    work.push(p);
                }
            }
            LInst::JumpIfFalse { target, .. } | LInst::JumpIfTrue { target, .. } => {
                if let Some(&p) = label_pos.get(target) {
                    work.push(p);
                }
                work.push(i + 1);
            }
            LInst::Return(_) => {}
            _ => work.push(i + 1),
        }
    }
    let removed = reach.iter().filter(|x| !**x).count() as u32;
    if removed > 0 {
        let old = std::mem::take(&mut f.insts);
        f.insts = old.into_iter().enumerate().filter(|(i, _)| reach[*i]).map(|(_, x)| x).collect();
    }
    removed
}

/// 指令的 (定义, 使用) 虚拟寄存器集合（用于 CFG 活跃变量分析） | EN: (def, use) virtual register sets of instructions (for CFG liveness analysis)
fn def_use(inst: &LInst) -> (Option<VReg>, Vec<VReg>) {
    match inst {
        LInst::Const { dst, .. } => (Some(*dst), vec![]),
        LInst::Copy { dst, src } => (Some(*dst), vec![*src]),
        LInst::Bin { dst, a, b, .. } => (Some(*dst), vec![*a, *b]),
        LInst::Un { dst, a, .. } => (Some(*dst), vec![*a]),
        LInst::Cast { dst, src, .. } => (Some(*dst), vec![*src]),
        LInst::Call { dst, args, .. } => (*dst, args.clone()),
        LInst::Builtin { dst, args, .. } => (*dst, args.clone()),
        LInst::ArrNew { dst, len } => (Some(*dst), vec![*len]),
        LInst::ArrLit { dst, items } => (Some(*dst), items.clone()),
        LInst::ArrGet { dst, arr, idx } => (Some(*dst), vec![*arr, *idx]),
        LInst::ArrSet { arr, idx, val } => (None, vec![*arr, *idx, *val]),
        LInst::ArrLen { dst, arr } => (Some(*dst), vec![*arr]),
        LInst::ArrPush { arr, val } => (None, vec![*arr, *val]),
        LInst::ArrPop { dst, arr } => (Some(*dst), vec![*arr]),
        LInst::ArrClone { dst, arr } => (Some(*dst), vec![*arr]),
        LInst::StrClone { dst, s } => (Some(*dst), vec![*s]),
        LInst::StrLen { dst, s } => (Some(*dst), vec![*s]),
        LInst::StrByte { dst, s, idx } => (Some(*dst), vec![*s, *idx]),
        LInst::StrSlice { dst, s, start, end } => (Some(*dst), vec![*s, *start, *end]),
        LInst::StructNew { dst, fields, .. } => (Some(*dst), fields.clone()),
        LInst::FieldGet { dst, st, .. } => (Some(*dst), vec![*st]),
        LInst::FieldSet { st, val, .. } => (None, vec![*st, *val]),
        LInst::Label(_) | LInst::Jump(_) | LInst::Nop => (None, vec![]),
        LInst::JumpIfFalse { cond, .. } | LInst::JumpIfTrue { cond, .. } => (None, vec![*cond]),
        LInst::Return(Some(v)) => (None, vec![*v]),
        LInst::Return(None) => (None, vec![]),
    }
}

/// 可在结果未使用时安全删除的纯指令（Div/Rem 可能触发运行时陷阱，不在此列） | EN: Pure instructions safe to delete when the result is unused (Div/Rem may trap at runtime and are excluded)
fn is_removable_pure(inst: &LInst) -> bool {
    match inst {
        LInst::Const { .. } | LInst::Copy { .. } | LInst::Un { .. } | LInst::Cast { .. } => true,
        LInst::Bin { op, .. } => !matches!(op, LBinOp::DivI | LBinOp::RemI | LBinOp::DivF),
        _ => false,
    }
}

/// 通道 5：死代码消除（CFG 活跃变量不动点迭代） | EN: Pass 5: dead code elimination (CFG liveness fixed-point iteration)
fn eliminate_dead_code(f: &mut LirFunc) -> u32 {
    let n = f.insts.len();
    if n == 0 {
        return 0;
    }
    let mut label_pos: HashMap<u32, usize> = HashMap::new();
    for (i, inst) in f.insts.iter().enumerate() {
        if let LInst::Label(id) = inst {
            label_pos.insert(*id, i);
        }
    }
    let succs: Vec<Vec<usize>> = (0..n)
        .map(|i| match &f.insts[i] {
            LInst::Jump(t) => label_pos.get(t).map(|p| vec![*p]).unwrap_or_default(),
            LInst::JumpIfFalse { target, .. } | LInst::JumpIfTrue { target, .. } => {
                let mut v = Vec::new();
                if i + 1 < n {
                    v.push(i + 1);
                }
                if let Some(p) = label_pos.get(target) {
                    v.push(*p);
                }
                v
            }
            LInst::Return(_) => vec![],
            _ => {
                if i + 1 < n {
                    vec![i + 1]
                } else {
                    vec![]
                }
            }
        })
        .collect();
    let du: Vec<(Option<VReg>, Vec<VReg>)> = f.insts.iter().map(def_use).collect();
    let mut live_in: Vec<HashSet<VReg>> = vec![HashSet::new(); n];
    let mut live_out: Vec<HashSet<VReg>> = vec![HashSet::new(); n];
    loop {
        let mut changed = false;
        for i in (0..n).rev() {
            let mut out: HashSet<VReg> = HashSet::new();
            for s in &succs[i] {
                for v in &live_in[*s] {
                    out.insert(*v);
                }
            }
            let mut inn = out.clone();
            if let Some(d) = du[i].0 {
                inn.remove(&d);
            }
            for u in &du[i].1 {
                inn.insert(*u);
            }
            if out != live_out[i] || inn != live_in[i] {
                live_out[i] = out;
                live_in[i] = inn;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    let mut removed = 0u32;
    let mut keep = vec![true; n];
    for i in 0..n {
        if is_removable_pure(&f.insts[i]) {
            if let Some(d) = du[i].0 {
                if !live_out[i].contains(&d) {
                    keep[i] = false;
                    removed += 1;
                }
            }
        }
    }
    if removed > 0 {
        let old = std::mem::take(&mut f.insts);
        f.insts = old.into_iter().enumerate().filter(|(i, _)| keep[*i]).map(|(_, x)| x).collect();
    }
    removed
}

/// 收缩虚拟寄存器计数：按实际使用的最大虚拟寄存器 + 1（不小于参数个数） | EN: Shrink virtual-register count: max actually used vreg + 1 (at least parameter count)
fn shrink_vregs(f: &mut LirFunc) {
    let mut max_used: i64 = f.params.len() as i64 - 1;
    for inst in &f.insts {
        let (d, uses) = def_use(inst);
        if let Some(x) = d {
            max_used = max_used.max(x as i64);
        }
        for u in uses {
            max_used = max_used.max(u as i64);
        }
    }
    f.vreg_count = if max_used < 0 { 0 } else { (max_used + 1) as u32 };
}
