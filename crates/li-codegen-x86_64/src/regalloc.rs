//! 线性扫描寄存器分配（M1）。
//!
//! 可用物理寄存器为全部被调用者保存寄存器 `rbx, r12, r13, r14, r15`，
//! 这样函数调用不会破坏活跃虚拟寄存器。分配前先基于控制流图做活跃性分析
//! （包含循环回边），得到每个虚拟寄存器的实际活跃区间 `[start, end]`，
//! 再按区间起点排序执行线性扫描：过期区间释放寄存器；无空闲寄存器时
//! 把当前区间 spill 到 `[rbp - 48 - 8*slot]` 栈槽，保证递归、循环、
//! 多变量与复杂表达式都能正确运行。

use std::collections::HashMap;

use li_lir::{LirFunc, LirInstr, Operand, VReg};

/// 物理寄存器编号（x86-64 编码低 3 位 + REX 扩展位由编码器推导）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PhysReg {
    /// rax。
    Rax,
    /// rcx。
    Rcx,
    /// rdx。
    Rdx,
    /// rbx。
    Rbx,
    /// rsp。
    Rsp,
    /// rbp。
    Rbp,
    /// rsi。
    Rsi,
    /// rdi。
    Rdi,
    /// r8。
    R8,
    /// r9。
    R9,
    /// r10（临时寄存器/隐藏 sret 指针）。
    R10,
    /// r11（临时寄存器）。
    R11,
    /// r12。
    R12,
    /// r13。
    R13,
    /// r14。
    R14,
    /// r15。
    R15,
}

impl PhysReg {
    /// x86-64 寄存器编号 0..15。
    pub const fn code(self) -> u8 {
        match self {
            PhysReg::Rax => 0,
            PhysReg::Rcx => 1,
            PhysReg::Rdx => 2,
            PhysReg::Rbx => 3,
            PhysReg::Rsp => 4,
            PhysReg::Rbp => 5,
            PhysReg::Rsi => 6,
            PhysReg::Rdi => 7,
            PhysReg::R8 => 8,
            PhysReg::R9 => 9,
            PhysReg::R10 => 10,
            PhysReg::R11 => 11,
            PhysReg::R12 => 12,
            PhysReg::R13 => 13,
            PhysReg::R14 => 14,
            PhysReg::R15 => 15,
        }
    }
}

/// 可分配寄存器池（全部为 callee-saved）。
pub const ALLOCATABLE: [PhysReg; 5] = [
    PhysReg::Rbx,
    PhysReg::R12,
    PhysReg::R13,
    PhysReg::R14,
    PhysReg::R15,
];

/// 虚拟寄存器最终位置。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Location {
    /// 分配到物理寄存器。
    Reg(PhysReg),
    /// spill 到栈槽（0 起始，对应 `[rbp - 48 - 8*slot]`）。
    Spill(usize),
}

/// 分配结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegAlloc {
    /// 每个虚拟寄存器的位置（下标即 `VReg`）。
    pub locations: Vec<Location>,
    /// spill 栈槽数量。
    pub spill_slots: usize,
}

#[derive(Debug, Clone, Copy)]
struct Interval {
    vreg: u32,
    start: u32,
    end: u32,
}

/// 单条指令的虚拟寄存器使用/定义集合（按 `num_vregs` 长度的布尔位图）。
struct UseDef {
    uses: Vec<bool>,
    defs: Vec<bool>,
}

fn reg_operand(operand: Operand) -> Option<u32> {
    match operand {
        Operand::Reg(vreg) => Some(vreg),
        Operand::Imm(_) => None,
    }
}

fn collect_use_def(func: &LirFunc) -> Vec<UseDef> {
    let count = func.num_vregs as usize;
    let mut result = Vec::with_capacity(func.instrs.len());
    for instr in &func.instrs {
        let mut uses = vec![false; count];
        let mut defs = vec![false; count];
        let mut mark_use = |operand: Operand| {
            if let Some(vreg) = reg_operand(operand) {
                if let Some(slot) = uses.get_mut(vreg as usize) {
                    *slot = true;
                }
            }
        };
        let mut mark_def = |vreg: VReg| {
            if let Some(slot) = defs.get_mut(vreg as usize) {
                *slot = true;
            }
        };
        match instr {
            LirInstr::Const { dst, .. }
            | LirInstr::StrAddr { dst, .. }
            | LirInstr::SymAddr { dst, .. }
            | LirInstr::FConst { dst, .. }
            | LirInstr::AllocSlot { dst, .. }
            | LirInstr::EnterSret { dst }
            | LirInstr::ReceiveParam { dst, .. } => mark_def(*dst),
            LirInstr::Copy { dst, src }
            | LirInstr::Un { dst, src, .. }
            | LirInstr::FNeg { dst, src }
            | LirInstr::CheckedNeg { dst, src, .. } => {
                mark_use(*src);
                mark_def(*dst);
            }
            LirInstr::Bin { dst, lhs, rhs, .. }
            | LirInstr::FBin { dst, lhs, rhs, .. }
            | LirInstr::CheckedBin { dst, lhs, rhs, .. }
            | LirInstr::WrapBin { dst, lhs, rhs, .. }
            | LirInstr::SatBin { dst, lhs, rhs, .. } => {
                mark_use(*lhs);
                mark_use(*rhs);
                mark_def(*dst);
            }
            LirInstr::Call { dst, args, .. } => {
                for arg in args {
                    mark_use(*arg);
                }
                mark_def(*dst);
            }
            LirInstr::CallTyped {
                dst, args, sret, ..
            } => {
                for arg in args {
                    mark_use(*arg);
                }
                if let Some(sret) = sret {
                    mark_use(*sret);
                }
                mark_def(*dst);
            }
            LirInstr::Load { dst, base, .. } | LirInstr::PtrAdd { dst, base, .. } => {
                mark_use(*base);
                mark_def(*dst);
            }
            LirInstr::Store { base, src, .. } => {
                mark_use(*base);
                mark_use(*src);
            }
            LirInstr::MemCopy { dst, src, .. } => {
                mark_use(*dst);
                mark_use(*src);
            }
            LirInstr::MemZero { dst, .. } => mark_use(*dst),
            LirInstr::Branch { cond, .. } => mark_use(*cond),
            LirInstr::Return(Some(value)) => mark_use(*value),
            LirInstr::ReturnFloat(value) | LirInstr::ReturnSret(value) => mark_use(*value),
            LirInstr::Label(_) | LirInstr::Jump(_) | LirInstr::Return(None) => {}
        }
        result.push(UseDef { uses, defs });
    }
    result
}

/// 基于 CFG 计算每个虚拟寄存器的活跃区间。
fn compute_intervals(func: &LirFunc) -> Vec<Interval> {
    let count = func.num_vregs as usize;
    let n = func.instrs.len();
    if count == 0 {
        return Vec::new();
    }

    let mut label_targets: HashMap<&str, usize> = HashMap::new();
    for (index, instr) in func.instrs.iter().enumerate() {
        if let LirInstr::Label(label) = instr {
            label_targets.insert(label.as_str(), index);
        }
    }

    let mut successors: Vec<Vec<usize>> = Vec::with_capacity(n);
    for (index, instr) in func.instrs.iter().enumerate() {
        let mut next = Vec::new();
        let fallthrough = index + 1;
        match instr {
            LirInstr::Return(_) | LirInstr::ReturnFloat(_) | LirInstr::ReturnSret(_) => {}
            LirInstr::Jump(label) => {
                if let Some(&target) = label_targets.get(label.as_str()) {
                    next.push(target);
                }
            }
            LirInstr::Branch { label, .. } => {
                if let Some(&target) = label_targets.get(label.as_str()) {
                    next.push(target);
                }
                if fallthrough < n {
                    next.push(fallthrough);
                }
            }
            LirInstr::CheckedBin { fail, .. } | LirInstr::CheckedNeg { fail, .. } => {
                if let Some(&target) = label_targets.get(fail.as_str()) {
                    next.push(target);
                }
                if fallthrough < n {
                    next.push(fallthrough);
                }
            }
            _ => {
                if fallthrough < n {
                    next.push(fallthrough);
                }
            }
        }
        successors.push(next);
    }

    let use_def = collect_use_def(func);
    let mut live_in = vec![vec![false; count]; n];
    let mut live_out = vec![vec![false; count]; n];

    // 反向数据流迭代到不动点：
    //   live_out[i] = ∪ live_in[succ]
    //   live_in[i]  = uses[i] ∪ (live_out[i] - defs[i])
    loop {
        let mut changed = false;
        for index in (0..n).rev() {
            let mut out = vec![false; count];
            for &succ in &successors[index] {
                for vreg in 0..count {
                    if live_in[succ][vreg] {
                        out[vreg] = true;
                    }
                }
            }
            let mut input = use_def[index].uses.clone();
            for vreg in 0..count {
                if out[vreg] && !use_def[index].defs[vreg] {
                    input[vreg] = true;
                }
            }
            if out != live_out[index] || input != live_in[index] {
                live_out[index] = out;
                live_in[index] = input;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }

    // 区间覆盖所有定义、使用以及活跃性分析标记为活跃的位置，
    // 从而把循环回边上的活跃范围也纳入同一区间，禁止错误复用寄存器。
    let mut starts = vec![u32::MAX; count];
    let mut ends = vec![0u32; count];
    for index in 0..n {
        let position = index as u32;
        for vreg in 0..count {
            let present = use_def[index].uses[vreg]
                || use_def[index].defs[vreg]
                || live_in[index][vreg]
                || live_out[index][vreg];
            if present {
                if starts[vreg] == u32::MAX {
                    starts[vreg] = position;
                }
                ends[vreg] = position;
            }
        }
    }

    let mut intervals = Vec::with_capacity(count);
    for vreg in 0..count {
        let start = if starts[vreg] == u32::MAX {
            0
        } else {
            starts[vreg]
        };
        let end = ends[vreg].max(start);
        intervals.push(Interval {
            vreg: vreg as u32,
            start,
            end,
        });
    }
    // 函数参数在入口处即已定义并可能在任何位置使用。
    for param in &func.params {
        if let Some(interval) = intervals.get_mut(*param as usize) {
            interval.start = 0;
        }
    }
    intervals
}

/// 对单个 LIR 函数执行活跃性分析 + 线性扫描寄存器分配。
pub fn allocate(func: &LirFunc) -> RegAlloc {
    let count = func.num_vregs as usize;
    let mut intervals = compute_intervals(func);
    intervals.sort_by_key(|interval| (interval.start, interval.vreg));

    let mut locations = vec![Location::Spill(0); count];
    let mut free: Vec<PhysReg> = ALLOCATABLE.to_vec();
    free.reverse(); // pop 顺序：rbx, r12, r13, r14, r15
    let mut active: Vec<(u32, u32, PhysReg)> = Vec::new();
    let mut spill_slots = 0usize;

    for interval in intervals {
        // 释放已经结束的区间（end < 当前 start 才复用，避免同一指令冲突）。
        let mut index = 0;
        while index < active.len() {
            if active[index].0 < interval.start {
                let (_, _, reg) = active.remove(index);
                free.push(reg);
            } else {
                index += 1;
            }
        }

        if let Some(reg) = free.pop() {
            locations[interval.vreg as usize] = Location::Reg(reg);
            active.push((interval.end, interval.vreg, reg));
        } else {
            locations[interval.vreg as usize] = Location::Spill(spill_slots);
            spill_slots += 1;
        }
    }

    RegAlloc {
        locations,
        spill_slots,
    }
}

/// 调试/测试使用：返回按虚拟寄存器下标的分配表。
pub fn allocation_map(func: &LirFunc) -> HashMap<VReg, Location> {
    let result = allocate(func);
    result
        .locations
        .into_iter()
        .enumerate()
        .map(|(index, location)| (index as VReg, location))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use li_lir::{LirBinOp, LirFunc};

    #[test]
    fn loop_carried_values_do_not_share_registers_with_loop_temporaries() {
        // 模拟 `对于 x 在 范围(1, 5)`：%4 为循环上界，在循环内使用并跨回边活跃。
        let func = LirFunc {
            name: "主".to_string(),
            params: vec![],
            num_vregs: 8,
            instrs: vec![
                LirInstr::Const { dst: 4, value: 5 },
                LirInstr::Copy {
                    dst: 1,
                    src: Operand::Imm(1),
                },
                LirInstr::Label(".Lcond".to_string()),
                LirInstr::Bin {
                    dst: 5,
                    op: LirBinOp::Lt,
                    lhs: Operand::Reg(1),
                    rhs: Operand::Reg(4),
                },
                LirInstr::Branch {
                    cond: Operand::Reg(5),
                    if_true: false,
                    label: ".Lend".to_string(),
                },
                LirInstr::Call {
                    dst: 7,
                    func: "__li_print_i64".to_string(),
                    args: vec![Operand::Reg(1)],
                },
                LirInstr::Const { dst: 6, value: 0 },
                LirInstr::Jump(".Lcond".to_string()),
                LirInstr::Label(".Lend".to_string()),
                LirInstr::Return(Some(Operand::Reg(4))),
            ],
        };
        let alloc = allocate(&func);
        let upper = alloc.locations[4];
        assert!(
            matches!(upper, Location::Reg(_)),
            "循环上界 %4 应分配寄存器: {upper:?}"
        );
        // %4 活跃跨越整个循环，不能与循环内定义的 %5/%7/%6 共享寄存器。
        for vreg in [0u32, 1, 5, 6, 7] {
            if let Location::Reg(reg) = alloc.locations[vreg as usize] {
                assert_ne!(
                    Location::Reg(reg),
                    upper,
                    "%{vreg} 与 %4 共享了寄存器 {reg:?}"
                );
            }
        }
    }

    #[test]
    fn spills_when_more_than_five_values_are_live() {
        let mut instrs = Vec::new();
        for vreg in 0..10u32 {
            instrs.push(LirInstr::Const {
                dst: vreg,
                value: vreg as i64,
            });
        }
        let mut sum = Operand::Reg(0);
        for vreg in 1..10u32 {
            let dst = 20 + vreg;
            instrs.push(LirInstr::Bin {
                dst,
                op: LirBinOp::Add,
                lhs: sum,
                rhs: Operand::Reg(vreg),
            });
            sum = Operand::Reg(dst);
        }
        instrs.push(LirInstr::Return(Some(sum)));
        let func = LirFunc {
            name: "f".to_string(),
            params: vec![],
            num_vregs: 30,
            instrs,
        };
        let alloc = allocate(&func);
        assert!(alloc.spill_slots > 0);
        assert!(alloc.locations[..10]
            .iter()
            .any(|loc| matches!(loc, Location::Spill(_))));
    }
}
