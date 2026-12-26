//! # li-codegen-x86_64
//!
//! “李 / li”语言 x86-64 后端：把 LIR 降到机器码。
//!
//! 所有指令字节、REX 前缀、ModRM/SIB、立即数与重定位均由本 crate 手写编码，
//! 不调用任何汇编器。寄存器分配见 [`regalloc`]：5 个被调用者保存寄存器
//! `rbx, r12..r15` 参与线性扫描，超出部分 spill 到 `[rbp - 48 - 8*slot]`。
//! 临时寄存器使用 `rax/rcx/rdx/rsi/rdi/r8/r9`（调用约定参数寄存器与
//! `r10/r11`），因此跨用户函数调用不会破坏已分配寄存器。
//!
//! 调用约定：System V AMD64（整数参数 `rdi,rsi,rdx,rcx,r8,r9`，浮点参数
//! `xmm0..xmm5`，整数返回值 `rax`，浮点返回值 `xmm0`，聚合返回值经隐藏的
//! `r10` sret 指针返回）。浮点值在虚拟寄存器中保存 IEEE-754 原始 64 位比特，
//! 运行时通过 `movq` 在通用寄存器与 `xmm` 间搬运并用 SSE2 指令运算。

pub mod regalloc;

use std::collections::HashMap;
use std::fmt;

use li_lir::{
    ArgKind, FBinOp, LirBinOp, LirFunc, LirInstr, LirProgram, LirUnOp, Operand, RetKind, SatOp,
};

use regalloc::{allocate, Location, PhysReg, RegAlloc};

/// 重定位种类。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RelocKind {
    /// 64 位绝对虚拟地址（写入 `movabs` 立即数或数据段）。
    Abs64,
    /// 32 位 PC 相对调用/跳转（相对下一条指令）。
    Rel32,
}

/// 需要链接器处理的符号重定位。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodegenRelocation {
    /// 代码重定位相对用户代码段起始的字节偏移；数据重定位相对数据段起点。
    pub offset: usize,
    /// 目标符号名。
    pub symbol: String,
    /// 附加常数。
    pub addend: i64,
    /// 重定位种类。
    pub kind: RelocKind,
}

/// 代码/数据段导出的符号。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodegenSymbol {
    /// 符号名（用户函数名或全局项名）。
    pub name: String,
    /// 相对所在段起始的字节偏移。
    pub offset: usize,
}

/// 代码生成结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodegenObject {
    /// 用户函数机器码。
    pub code: Vec<u8>,
    /// 导出的用户函数符号。
    pub symbols: Vec<CodegenSymbol>,
    /// 待链接器解析的代码重定位。
    pub relocations: Vec<CodegenRelocation>,
    /// 只读字符串表（与 `lir.strings` 一致）。
    pub strings: Vec<Vec<u8>>,
    /// 全局数据区初始化字节。
    pub data: Vec<u8>,
    /// 导出的全局数据符号（偏移相对数据段起点）。
    pub data_symbols: Vec<CodegenSymbol>,
    /// 数据段内重定位（偏移相对数据段起点）。
    pub data_relocations: Vec<CodegenRelocation>,
}

/// 代码生成错误。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodegenError {
    /// 中文消息。
    pub message_zh: String,
    /// 英文消息。
    pub message_en: String,
}

impl CodegenError {
    /// 创建错误。
    pub fn new(message_zh: impl Into<String>, message_en: impl Into<String>) -> Self {
        Self {
            message_zh: message_zh.into(),
            message_en: message_en.into(),
        }
    }
}

impl fmt::Display for CodegenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} ({})", self.message_zh, self.message_en)
    }
}

impl std::error::Error for CodegenError {}

/// 字符串符号名（链接器在只读数据段定义）。
pub fn string_symbol(id: u32) -> String {
    format!("__li_str_{id}")
}

/// 把 LIR 程序编译为 x86-64 机器码。
pub fn compile_program(program: &LirProgram) -> Result<CodegenObject, CodegenError> {
    let mut out = CodegenObject {
        code: Vec::new(),
        symbols: Vec::new(),
        relocations: Vec::new(),
        strings: program.strings.clone(),
        data: Vec::new(),
        data_symbols: Vec::new(),
        data_relocations: Vec::new(),
    };
    // 全局数据区：每个全局项按 8 字节对齐，字符串引用登记为 Abs64 数据重定位。
    for global in &program.globals {
        while !out.data.len().is_multiple_of(8) {
            out.data.push(0);
        }
        let start = out.data.len();
        out.data_symbols.push(CodegenSymbol {
            name: global.name.clone(),
            offset: start,
        });
        out.data.extend_from_slice(&global.bytes);
        for reloc in &global.relocs {
            out.data_relocations.push(CodegenRelocation {
                offset: start + reloc.offset,
                symbol: string_symbol(reloc.string_id),
                addend: 0,
                kind: RelocKind::Abs64,
            });
        }
    }
    for func in &program.funcs {
        compile_func(func, &mut out)?;
    }
    Ok(out)
}

fn align8(value: u64) -> u64 {
    (value + 7) & !7
}

fn compile_func(func: &LirFunc, out: &mut CodegenObject) -> Result<(), CodegenError> {
    // 每个函数 16 字节对齐，便于取指与调试符号。
    while !out.code.len().is_multiple_of(16) {
        out.code.push(0x90);
    }
    let func_start = out.code.len();
    out.symbols.push(CodegenSymbol {
        name: func.name.clone(),
        offset: func_start,
    });

    let alloc = allocate(func);
    // 栈帧：保存 5 个被调用者保存寄存器后占 40 字节，spill 槽从 [rbp-48] 起。
    // AllocSlot 槽位紧接着 spill 区向下分配。
    // 进入函数时 rsp%16=8；push rbp 后 %16=0；5 次 push 后 %16=8；
    // 故帧大小必须 ≡ 8 (mod 16)，调用点 rsp 才满足 16 字节对齐。
    let mut cursor = 40usize + 8 * alloc.spill_slots;
    let mut slot_disps: HashMap<u32, i32> = HashMap::new();
    for instr in &func.instrs {
        if let LirInstr::AllocSlot { dst, size } = instr {
            let size = align8(*size).max(8) as usize;
            cursor += size;
            slot_disps.insert(*dst, -(cursor as i32));
        }
    }
    let frame_size = frame_size_for(cursor);

    let mut func_emitter = FuncEmitter {
        out,
        alloc: &alloc,
        frame_size,
        labels: HashMap::new(),
        fixups: Vec::new(),
        slot_disps,
        next_internal_label: 0,
    };

    func_emitter.emit_prologue();
    func_emitter.emit_param_moves(func);
    for instr in &func.instrs {
        func_emitter.emit_instr(instr)?;
    }
    // 理论上每个 LIR 函数都以 Return 结束；若没有，补一个默认返回 0。
    func_emitter.emit_epilogue_default();
    func_emitter.resolve_fixups()?;
    Ok(())
}

fn frame_size_for(raw_frame: usize) -> usize {
    // 求最小的 f >= raw_frame 且 f ≡ 8 (mod 16)。
    let base = raw_frame.saturating_sub(8);
    let rounded = base.div_ceil(16) * 16;
    rounded + 8
}

fn spill_disp(slot: usize) -> i32 {
    -(48 + 8 * slot as i32)
}

struct FuncEmitter<'a> {
    out: &'a mut CodegenObject,
    alloc: &'a RegAlloc,
    frame_size: usize,
    labels: HashMap<String, usize>,
    fixups: Vec<(usize, String)>,
    slot_disps: HashMap<u32, i32>,
    next_internal_label: u32,
}

impl FuncEmitter<'_> {
    fn cur(&self) -> usize {
        self.out.code.len()
    }

    fn raw(&mut self, bytes: &[u8]) {
        self.out.code.extend_from_slice(bytes);
    }

    fn internal_label(&mut self, prefix: &str) -> String {
        let id = self.next_internal_label;
        self.next_internal_label += 1;
        format!("__cg_{prefix}_{id}")
    }

    fn loc(&self, vreg: u32) -> Location {
        self.alloc
            .locations
            .get(vreg as usize)
            .copied()
            .unwrap_or(Location::Spill(0))
    }

    // ------------------------------------------------------------------
    // 基础编码辅助
    // ------------------------------------------------------------------

    fn rex(&mut self, w: bool, r: u8, x: u8, b: u8) {
        let rex = 0x40
            | if w { 8 } else { 0 }
            | ((r >> 3) & 1) << 2
            | ((x >> 3) & 1) << 1
            | ((b >> 3) & 1);
        if rex != 0x40 {
            self.raw(&[rex]);
        }
    }

    fn mov_reg_reg(&mut self, dst: PhysReg, src: PhysReg) {
        let d = dst.code();
        let s = src.code();
        self.rex(true, s, 0, d);
        self.raw(&[0x89, 0xC0 | ((s & 7) << 3) | (d & 7)]);
    }

    fn mov_reg_imm64_plain(&mut self, dst: PhysReg, value: i64) {
        let d = dst.code();
        self.rex(true, 0, 0, d);
        self.raw(&[0xB8 + (d & 7)]);
        self.raw(&value.to_le_bytes());
    }

    /// 发出 `movabs dst, imm64`，并在立即数字段处登记绝对地址重定位。
    fn mov_reg_symbol(&mut self, dst: PhysReg, symbol: &str, addend: i64) {
        let d = dst.code();
        self.rex(true, 0, 0, d);
        self.raw(&[0xB8 + (d & 7)]);
        let imm_offset = self.cur();
        self.out.relocations.push(CodegenRelocation {
            offset: imm_offset,
            symbol: symbol.to_string(),
            addend,
            kind: RelocKind::Abs64,
        });
        self.raw(&0i64.to_le_bytes());
    }

    fn mov_store_rbp(&mut self, src: PhysReg, disp: i32) {
        let s = src.code();
        self.rex(true, s, 0, 5);
        self.raw(&[0x89, 0x80 | ((s & 7) << 3) | 5]);
        self.raw(&disp.to_le_bytes());
    }

    fn mov_load_rbp(&mut self, dst: PhysReg, disp: i32) {
        let d = dst.code();
        self.rex(true, d, 0, 5);
        self.raw(&[0x8B, 0x80 | ((d & 7) << 3) | 5]);
        self.raw(&disp.to_le_bytes());
    }

    /// 通用 `[base + disp32]` 64 位装载（opcode 0x8B）或存储（opcode 0x89）。
    fn mem_op(&mut self, store: bool, base: PhysReg, disp: i32, reg: PhysReg) {
        let b = base.code();
        let r = reg.code();
        self.rex(true, r, 0, b);
        self.raw(&[if store { 0x89 } else { 0x8B }]);
        self.raw(&[0x80 | ((r & 7) << 3) | (b & 7)]);
        if (b & 7) == 4 {
            // rsp/r12 作为基址需要 SIB 字节（无变址）。
            self.raw(&[0x24]);
        }
        self.raw(&disp.to_le_bytes());
    }

    fn mem_load(&mut self, base: PhysReg, disp: i32, dst: PhysReg) {
        self.mem_op(false, base, disp, dst);
    }

    fn mem_store(&mut self, base: PhysReg, disp: i32, src: PhysReg) {
        self.mem_op(true, base, disp, src);
    }

    fn lea_rax_rbp(&mut self, disp: i32) {
        // lea rax, [rbp + disp32]
        self.raw(&[0x48, 0x8D, 0x85]);
        self.raw(&disp.to_le_bytes());
    }

    /// `movq xmm, gpr`（66 REX.W 0F 6E /r），仅使用 `xmm0..xmm5` 与低编号通用寄存器。
    fn movq_xmm_gpr(&mut self, xmm: u8, gpr: PhysReg) {
        self.raw(&[0x66, 0x48, 0x0F, 0x6E]);
        self.raw(&[0xC0 | ((xmm & 7) << 3) | (gpr.code() & 7)]);
    }

    /// `movq gpr, xmm`（66 REX.W 0F 7E /r）。
    fn movq_gpr_xmm(&mut self, gpr: PhysReg, xmm: u8) {
        self.raw(&[0x66, 0x48, 0x0F, 0x7E]);
        self.raw(&[0xC0 | ((xmm & 7) << 3) | (gpr.code() & 7)]);
    }

    fn setcc_al(&mut self, cc: u8) {
        self.raw(&[0x0F, cc, 0xC0]);
    }

    fn setcc_cl(&mut self, cc: u8) {
        self.raw(&[0x0F, cc, 0xC1]);
    }

    fn movzx_eax_al(&mut self) {
        self.raw(&[0x0F, 0xB6, 0xC0]);
    }

    fn sub_rsp_imm32(&mut self, amount: usize) {
        self.rex(true, 0, 0, 4); // rsp
        self.raw(&[0x81, 0xEC]);
        self.raw(&(amount as u32).to_le_bytes());
    }

    fn push_reg(&mut self, reg: PhysReg) {
        let code = reg.code();
        if code >= 8 {
            self.raw(&[0x41, 0x50 + (code & 7)]);
        } else {
            self.raw(&[0x50 + code]);
        }
    }

    fn pop_reg(&mut self, reg: PhysReg) {
        let code = reg.code();
        if code >= 8 {
            self.raw(&[0x41, 0x58 + (code & 7)]);
        } else {
            self.raw(&[0x58 + code]);
        }
    }

    // ------------------------------------------------------------------
    // 序言/尾声
    // ------------------------------------------------------------------

    fn emit_prologue(&mut self) {
        // push rbp; mov rbp, rsp
        self.raw(&[0x55, 0x48, 0x89, 0xE5]);
        // 保存全部 5 个被调用者保存寄存器（固定布局）。
        self.push_reg(PhysReg::Rbx);
        self.push_reg(PhysReg::R12);
        self.push_reg(PhysReg::R13);
        self.push_reg(PhysReg::R14);
        self.push_reg(PhysReg::R15);
        if self.frame_size > 0 {
            self.sub_rsp_imm32(self.frame_size);
        }
    }

    fn emit_param_moves(&mut self, func: &LirFunc) {
        const ABI_ARGS: [PhysReg; 6] = [
            PhysReg::Rdi,
            PhysReg::Rsi,
            PhysReg::Rdx,
            PhysReg::Rcx,
            PhysReg::R8,
            PhysReg::R9,
        ];
        for (index, vreg) in func.params.iter().enumerate().take(6) {
            let src = ABI_ARGS[index];
            match self.loc(*vreg) {
                Location::Reg(dst) => self.mov_reg_reg(dst, src),
                Location::Spill(slot) => self.mov_store_rbp(src, spill_disp(slot)),
            }
        }
    }

    fn emit_epilogue(&mut self) {
        // lea rsp, [rbp - 40] 恢复保存寄存器区
        self.raw(&[0x48, 0x8D, 0x65, 0xD8]);
        self.pop_reg(PhysReg::R15);
        self.pop_reg(PhysReg::R14);
        self.pop_reg(PhysReg::R13);
        self.pop_reg(PhysReg::R12);
        self.pop_reg(PhysReg::Rbx);
        self.pop_reg(PhysReg::Rbp);
        self.raw(&[0xC3]);
    }

    fn emit_epilogue_default(&mut self) {
        // 无显式返回：返回 0（空函数与主函数缺省返回都安全）。
        self.raw(&[0x31, 0xC0]); // xor eax, eax
        self.emit_epilogue();
    }

    // ------------------------------------------------------------------
    // 操作数装载/写回
    // ------------------------------------------------------------------

    fn load_operand(&mut self, dst: PhysReg, operand: Operand) {
        match operand {
            Operand::Reg(vreg) => match self.loc(vreg) {
                Location::Reg(src) => {
                    if src != dst {
                        self.mov_reg_reg(dst, src);
                    }
                }
                Location::Spill(slot) => self.mov_load_rbp(dst, spill_disp(slot)),
            },
            Operand::Imm(value) => self.mov_reg_imm64_plain(dst, value),
        }
    }

    fn store_vreg(&mut self, vreg: u32, src: PhysReg) {
        match self.loc(vreg) {
            Location::Reg(dst) => {
                if dst != src {
                    self.mov_reg_reg(dst, src);
                }
            }
            Location::Spill(slot) => self.mov_store_rbp(src, spill_disp(slot)),
        }
    }

    // ------------------------------------------------------------------
    // 标签/分支
    // ------------------------------------------------------------------

    fn label_offset(&mut self, label: &str) {
        self.labels.insert(label.to_string(), self.cur());
    }

    fn jump_rel32(&mut self, opcode: &[u8], label: &str) {
        self.raw(opcode);
        let disp_offset = self.cur();
        self.raw(&[0, 0, 0, 0]);
        self.fixups.push((disp_offset, label.to_string()));
    }

    fn resolve_fixups(&mut self) -> Result<(), CodegenError> {
        for (disp_offset, label) in std::mem::take(&mut self.fixups) {
            let Some(&target) = self.labels.get(&label) else {
                return Err(CodegenError::new(
                    format!("内部代码生成错误：未定义标签 '{label}'"),
                    format!("internal codegen error: undefined label '{label}'"),
                ));
            };
            let next = disp_offset + 4;
            let displacement = target as i64 - next as i64;
            let bytes = (displacement as i32).to_le_bytes();
            self.out.code[disp_offset..disp_offset + 4].copy_from_slice(&bytes);
        }
        Ok(())
    }

    // ------------------------------------------------------------------
    // 指令
    // ------------------------------------------------------------------

    const ABI_INT: [PhysReg; 6] = [
        PhysReg::Rdi,
        PhysReg::Rsi,
        PhysReg::Rdx,
        PhysReg::Rcx,
        PhysReg::R8,
        PhysReg::R9,
    ];

    fn emit_instr(&mut self, instr: &LirInstr) -> Result<(), CodegenError> {
        match instr {
            LirInstr::Const { dst, value } => match self.loc(*dst) {
                Location::Reg(reg) => self.mov_reg_imm64_plain(reg, *value),
                Location::Spill(slot) => {
                    self.mov_reg_imm64_plain(PhysReg::Rax, *value);
                    self.mov_store_rbp(PhysReg::Rax, spill_disp(slot));
                }
            },
            LirInstr::Copy { dst, src } => {
                self.load_operand(PhysReg::Rax, *src);
                self.store_vreg(*dst, PhysReg::Rax);
            }
            LirInstr::StrAddr { dst, id } => {
                let symbol = string_symbol(*id);
                self.emit_symbol_addr(*dst, &symbol);
            }
            LirInstr::SymAddr { dst, symbol } => {
                let symbol = symbol.clone();
                self.emit_symbol_addr(*dst, &symbol);
            }
            LirInstr::Un { dst, op, src } => {
                self.load_operand(PhysReg::Rax, *src);
                match op {
                    LirUnOp::Neg => self.raw(&[0x48, 0xF7, 0xD8]), // neg rax
                    LirUnOp::Not => {
                        // test rax,rax; sete al; movzx eax,al
                        self.raw(&[0x48, 0x85, 0xC0, 0x0F, 0x94, 0xC0, 0x0F, 0xB6, 0xC0]);
                    }
                }
                self.store_vreg(*dst, PhysReg::Rax);
            }
            LirInstr::Bin { dst, op, lhs, rhs } => {
                self.emit_bin(*dst, *op, *lhs, *rhs);
            }
            LirInstr::FConst { dst, bits } => {
                self.mov_reg_imm64_plain(PhysReg::Rax, *bits as i64);
                self.store_vreg(*dst, PhysReg::Rax);
            }
            LirInstr::FNeg { dst, src } => {
                self.load_operand(PhysReg::Rax, *src);
                self.mov_reg_imm64_plain(PhysReg::Rcx, i64::MIN);
                self.raw(&[0x48, 0x31, 0xC8]); // xor rax, rcx（翻转符号位）
                self.store_vreg(*dst, PhysReg::Rax);
            }
            LirInstr::FBin { dst, op, lhs, rhs } => {
                self.emit_fbin(*dst, *op, *lhs, *rhs);
            }
            LirInstr::CheckedBin {
                dst,
                op,
                lhs,
                rhs,
                fail,
            } => {
                self.emit_checked_bin(*dst, *op, *lhs, *rhs, fail);
            }
            LirInstr::CheckedNeg { dst, src, fail } => {
                self.load_operand(PhysReg::Rax, *src);
                self.mov_reg_imm64_plain(PhysReg::Rcx, i64::MIN);
                self.raw(&[0x48, 0x39, 0xC8]); // cmp rax, rcx
                self.jump_rel32(&[0x0F, 0x84], fail); // je fail
                self.raw(&[0x48, 0xF7, 0xD8]); // neg rax
                self.store_vreg(*dst, PhysReg::Rax);
            }
            LirInstr::WrapBin { dst, op, lhs, rhs } => {
                self.emit_wrap_bin(*dst, *op, *lhs, *rhs);
            }
            LirInstr::SatBin { dst, op, lhs, rhs } => {
                self.emit_sat_bin(*dst, *op, *lhs, *rhs);
            }
            LirInstr::Call { dst, func, args } => {
                if args.len() > 6 {
                    return Err(CodegenError::new(
                        format!(
                            "M1 调用 '{}' 传入了 {} 个参数，最多支持 6 个寄存器参数",
                            func,
                            args.len()
                        ),
                        format!(
                            "M1 call to '{}' supplies {} arguments; at most 6 register arguments are supported",
                            func,
                            args.len()
                        ),
                    ));
                }
                for (arg, reg) in args.iter().zip(Self::ABI_INT.iter()) {
                    self.load_operand(*reg, *arg);
                }
                self.emit_call_symbol(func);
                self.store_vreg(*dst, PhysReg::Rax);
            }
            LirInstr::CallTyped {
                dst,
                func,
                args,
                arg_kinds,
                ret_kind,
                sret,
            } => {
                if args.len() > 6 {
                    return Err(CodegenError::new(
                        format!(
                            "调用 '{}' 传入了 {} 个参数，最多支持 6 个寄存器参数",
                            func,
                            args.len()
                        ),
                        format!(
                            "call to '{}' supplies {} arguments; at most 6 register arguments are supported",
                            func,
                            args.len()
                        ),
                    ));
                }
                let mut int_index = 0usize;
                let mut float_index = 0usize;
                for (arg, kind) in args.iter().zip(arg_kinds.iter()) {
                    match kind {
                        ArgKind::Int => {
                            if int_index >= 6 {
                                return Err(Self::too_many_typed_args(func));
                            }
                            let reg = Self::ABI_INT[int_index];
                            int_index += 1;
                            self.load_operand(reg, *arg);
                        }
                        ArgKind::Float => {
                            if float_index >= 6 {
                                return Err(Self::too_many_typed_args(func));
                            }
                            let xmm = float_index as u8;
                            float_index += 1;
                            self.load_operand(PhysReg::Rax, *arg);
                            self.movq_xmm_gpr(xmm, PhysReg::Rax);
                        }
                    }
                }
                if let Some(sret) = sret {
                    self.load_operand(PhysReg::R10, *sret);
                }
                self.emit_call_symbol(func);
                match ret_kind {
                    RetKind::Float => {
                        self.movq_gpr_xmm(PhysReg::Rax, 0);
                        self.store_vreg(*dst, PhysReg::Rax);
                    }
                    RetKind::Int | RetKind::Void => self.store_vreg(*dst, PhysReg::Rax),
                }
            }
            LirInstr::ReceiveParam { dst, index, kind } => {
                let idx = *index as usize;
                match kind {
                    ArgKind::Int => {
                        let Some(&reg) = Self::ABI_INT.get(idx) else {
                            return Err(CodegenError::new(
                                "内部代码生成错误：整数参数寄存器下标越界",
                                "internal codegen error: integer parameter register index out of range",
                            ));
                        };
                        self.store_vreg(*dst, reg);
                    }
                    ArgKind::Float => {
                        if idx >= 6 {
                            return Err(CodegenError::new(
                                "内部代码生成错误：浮点参数寄存器下标越界",
                                "internal codegen error: float parameter register index out of range",
                            ));
                        }
                        self.movq_gpr_xmm(PhysReg::Rax, idx as u8);
                        self.store_vreg(*dst, PhysReg::Rax);
                    }
                }
            }
            LirInstr::EnterSret { dst } => {
                self.mov_reg_reg(PhysReg::Rax, PhysReg::R10);
                self.store_vreg(*dst, PhysReg::Rax);
            }
            LirInstr::AllocSlot { dst, .. } => {
                let disp = *self.slot_disps.get(dst).unwrap_or(&-40);
                if disp == -40 {
                    return Err(CodegenError::new(
                        "内部代码生成错误：未找到 AllocSlot 对应的栈槽",
                        "internal codegen error: missing stack slot for AllocSlot",
                    ));
                }
                self.lea_rax_rbp(disp);
                self.store_vreg(*dst, PhysReg::Rax);
            }
            LirInstr::Load { dst, base, offset } => {
                self.load_operand(PhysReg::R10, *base);
                self.mem_load(PhysReg::R10, *offset as i32, PhysReg::Rax);
                self.store_vreg(*dst, PhysReg::Rax);
            }
            LirInstr::Store { base, offset, src } => {
                self.load_operand(PhysReg::R10, *base);
                self.load_operand(PhysReg::Rax, *src);
                self.mem_store(PhysReg::R10, *offset as i32, PhysReg::Rax);
            }
            LirInstr::MemCopy { dst, src, size } => {
                self.load_operand(PhysReg::R10, *dst);
                self.load_operand(PhysReg::R11, *src);
                let mut offset = 0i32;
                while (offset as u64) + 8 <= *size {
                    self.mem_load(PhysReg::R11, offset, PhysReg::Rax);
                    self.mem_store(PhysReg::R10, offset, PhysReg::Rax);
                    offset += 8;
                }
            }
            LirInstr::MemZero { dst, size } => {
                self.load_operand(PhysReg::R10, *dst);
                self.raw(&[0x31, 0xC0]); // xor eax, eax
                let mut offset = 0i32;
                while (offset as u64) + 8 <= *size {
                    self.mem_store(PhysReg::R10, offset, PhysReg::Rax);
                    offset += 8;
                }
            }
            LirInstr::PtrAdd { dst, base, offset } => {
                self.load_operand(PhysReg::Rax, *base);
                self.mov_reg_imm64_plain(PhysReg::Rcx, *offset);
                self.raw(&[0x48, 0x01, 0xC8]); // add rax, rcx
                self.store_vreg(*dst, PhysReg::Rax);
            }
            LirInstr::Label(label) => self.label_offset(label),
            LirInstr::Jump(label) => self.jump_rel32(&[0xE9], label),
            LirInstr::Branch {
                cond,
                if_true,
                label,
            } => {
                self.load_operand(PhysReg::Rax, *cond);
                self.raw(&[0x48, 0x85, 0xC0]); // test rax, rax
                if *if_true {
                    self.jump_rel32(&[0x0F, 0x85], label); // jnz
                } else {
                    self.jump_rel32(&[0x0F, 0x84], label); // jz
                }
            }
            LirInstr::Return(value) => {
                match value {
                    Some(operand) => self.load_operand(PhysReg::Rax, *operand),
                    None => self.raw(&[0x31, 0xC0]), // xor eax, eax
                }
                self.emit_epilogue();
            }
            LirInstr::ReturnFloat(value) => {
                self.load_operand(PhysReg::Rax, *value);
                self.movq_xmm_gpr(0, PhysReg::Rax);
                self.emit_epilogue();
            }
            LirInstr::ReturnSret(value) => {
                self.load_operand(PhysReg::Rax, *value);
                self.emit_epilogue();
            }
        }
        Ok(())
    }

    fn too_many_typed_args(func: &str) -> CodegenError {
        CodegenError::new(
            format!("调用 '{func}' 的参数超过每类 6 个寄存器参数"),
            format!("call to '{func}' supplies more than 6 register arguments in one class"),
        )
    }

    fn emit_symbol_addr(&mut self, dst: u32, symbol: &str) {
        match self.loc(dst) {
            Location::Reg(reg) => self.mov_reg_symbol(reg, symbol, 0),
            Location::Spill(slot) => {
                self.mov_reg_symbol(PhysReg::Rax, symbol, 0);
                self.mov_store_rbp(PhysReg::Rax, spill_disp(slot));
            }
        }
    }

    fn emit_call_symbol(&mut self, func: &str) {
        self.raw(&[0xE8]);
        let disp_offset = self.cur();
        self.out.relocations.push(CodegenRelocation {
            offset: disp_offset,
            symbol: func.to_string(),
            addend: 0,
            kind: RelocKind::Rel32,
        });
        self.raw(&[0, 0, 0, 0]);
    }

    fn emit_bin(&mut self, dst: u32, op: LirBinOp, lhs: Operand, rhs: Operand) {
        self.load_operand(PhysReg::Rax, lhs);
        self.load_operand(PhysReg::Rcx, rhs);

        match op {
            LirBinOp::Add => self.raw(&[0x48, 0x01, 0xC8]), // add rax, rcx
            LirBinOp::Sub => self.raw(&[0x48, 0x29, 0xC8]), // sub rax, rcx
            LirBinOp::Mul => self.raw(&[0x48, 0x0F, 0xAF, 0xC1]), // imul rax, rcx
            LirBinOp::Div => {
                self.raw(&[0x48, 0x99, 0x48, 0xF7, 0xF9]); // cqo; idiv rcx
            }
            LirBinOp::Rem => {
                // cqo; idiv rcx; mov rax, rdx
                self.raw(&[0x48, 0x99, 0x48, 0xF7, 0xF9, 0x48, 0x89, 0xD0]);
            }
            LirBinOp::And => self.raw(&[0x48, 0x21, 0xC8]), // and rax, rcx
            LirBinOp::Or => self.raw(&[0x48, 0x09, 0xC8]),  // or rax, rcx
            LirBinOp::Xor => self.raw(&[0x48, 0x31, 0xC8]), // xor rax, rcx
            LirBinOp::Shl => self.raw(&[0x48, 0xD3, 0xE0]), // shl rax, cl
            LirBinOp::Shr => self.raw(&[0x48, 0xD3, 0xF8]), // sar rax, cl
            LirBinOp::Eq
            | LirBinOp::Ne
            | LirBinOp::Lt
            | LirBinOp::Gt
            | LirBinOp::Le
            | LirBinOp::Ge => {
                // cmp rax, rcx; setcc al; movzx eax, al
                self.raw(&[0x48, 0x39, 0xC8]);
                let cc = match op {
                    LirBinOp::Eq => 0x94, // sete
                    LirBinOp::Ne => 0x95, // setne
                    LirBinOp::Lt => 0x9C, // setl
                    LirBinOp::Gt => 0x9F, // setg
                    LirBinOp::Le => 0x9E, // setle
                    LirBinOp::Ge => 0x9D, // setge
                    _ => unreachable!(),
                };
                self.raw(&[0x0F, cc, 0xC0, 0x0F, 0xB6, 0xC0]);
            }
        }

        self.store_vreg(dst, PhysReg::Rax);
    }

    fn emit_fbin(&mut self, dst: u32, op: FBinOp, lhs: Operand, rhs: Operand) {
        self.load_operand(PhysReg::Rax, lhs);
        self.load_operand(PhysReg::Rcx, rhs);
        self.movq_xmm_gpr(0, PhysReg::Rax);
        self.movq_xmm_gpr(1, PhysReg::Rcx);
        match op {
            FBinOp::Add => self.raw(&[0xF2, 0x0F, 0x58, 0xC1]), // addsd xmm0, xmm1
            FBinOp::Sub => self.raw(&[0xF2, 0x0F, 0x5C, 0xC1]), // subsd xmm0, xmm1
            FBinOp::Mul => self.raw(&[0xF2, 0x0F, 0x59, 0xC1]), // mulsd xmm0, xmm1
            FBinOp::Div => self.raw(&[0xF2, 0x0F, 0x5E, 0xC1]), // divsd xmm0, xmm1
            FBinOp::Eq | FBinOp::Ne | FBinOp::Lt | FBinOp::Gt | FBinOp::Le | FBinOp::Ge => {
                self.raw(&[0x66, 0x0F, 0x2E, 0xC1]); // ucomisd xmm0, xmm1
                match op {
                    FBinOp::Eq => {
                        self.setcc_al(0x94); // sete
                        self.setcc_cl(0x9B); // setnp
                        self.raw(&[0x20, 0xC8]); // and al, cl
                    }
                    FBinOp::Ne => {
                        self.setcc_al(0x95); // setne
                        self.setcc_cl(0x9A); // setp
                        self.raw(&[0x08, 0xC8]); // or al, cl
                    }
                    FBinOp::Lt => {
                        self.setcc_al(0x92); // setb
                        self.setcc_cl(0x9B); // setnp
                        self.raw(&[0x20, 0xC8]); // and al, cl
                    }
                    FBinOp::Le => {
                        self.setcc_al(0x96); // setbe
                        self.setcc_cl(0x9B); // setnp
                        self.raw(&[0x20, 0xC8]); // and al, cl
                    }
                    FBinOp::Gt => self.setcc_al(0x97), // seta
                    FBinOp::Ge => self.setcc_al(0x93), // setae
                    _ => unreachable!(),
                }
                self.movzx_eax_al();
            }
        }
        if !matches!(
            op,
            FBinOp::Eq | FBinOp::Ne | FBinOp::Lt | FBinOp::Gt | FBinOp::Le | FBinOp::Ge
        ) {
            self.movq_gpr_xmm(PhysReg::Rax, 0);
        }
        self.store_vreg(dst, PhysReg::Rax);
    }

    fn emit_checked_bin(&mut self, dst: u32, op: LirBinOp, lhs: Operand, rhs: Operand, fail: &str) {
        self.load_operand(PhysReg::Rax, lhs);
        self.load_operand(PhysReg::Rcx, rhs);
        match op {
            LirBinOp::Add => {
                self.raw(&[0x48, 0x01, 0xC8]); // add rax, rcx
                self.jump_rel32(&[0x0F, 0x80], fail); // jo fail
            }
            LirBinOp::Sub => {
                self.raw(&[0x48, 0x29, 0xC8]); // sub rax, rcx
                self.jump_rel32(&[0x0F, 0x80], fail); // jo fail
            }
            LirBinOp::Mul => {
                self.raw(&[0x48, 0x0F, 0xAF, 0xC1]); // imul rax, rcx
                self.jump_rel32(&[0x0F, 0x80], fail); // jo fail
            }
            LirBinOp::Div | LirBinOp::Rem => {
                // test rcx, rcx; jz fail
                self.raw(&[0x48, 0x85, 0xC9]);
                self.jump_rel32(&[0x0F, 0x84], fail);
                // cmp rcx, -1; jne ok
                self.raw(&[0x48, 0x83, 0xF9, 0xFF]);
                let ok = self.internal_label("divok");
                self.jump_rel32(&[0x0F, 0x85], &ok);
                // rcx == -1：仅当 rax == MIN 时失败
                self.mov_reg_imm64_plain(PhysReg::Rdx, i64::MIN);
                self.raw(&[0x48, 0x39, 0xD0]); // cmp rax, rdx
                self.jump_rel32(&[0x0F, 0x84], fail); // je fail
                self.label_offset(&ok);
                self.raw(&[0x48, 0x99, 0x48, 0xF7, 0xF9]); // cqo; idiv rcx
                if op == LirBinOp::Rem {
                    self.raw(&[0x48, 0x89, 0xD0]); // mov rax, rdx
                }
            }
            LirBinOp::Shl | LirBinOp::Shr => {
                // cmp rcx, 64; jae fail
                self.raw(&[0x48, 0x83, 0xF9, 0x40]);
                self.jump_rel32(&[0x0F, 0x83], fail); // jae fail
                if op == LirBinOp::Shl {
                    self.raw(&[0x48, 0xD3, 0xE0]); // shl rax, cl
                } else {
                    self.raw(&[0x48, 0xD3, 0xF8]); // sar rax, cl
                }
            }
            _ => {}
        }
        self.store_vreg(dst, PhysReg::Rax);
    }

    fn emit_wrap_bin(&mut self, dst: u32, op: LirBinOp, lhs: Operand, rhs: Operand) {
        self.load_operand(PhysReg::Rax, lhs);
        self.load_operand(PhysReg::Rcx, rhs);
        match op {
            LirBinOp::Add => self.raw(&[0x48, 0x01, 0xC8]),
            LirBinOp::Sub => self.raw(&[0x48, 0x29, 0xC8]),
            LirBinOp::Mul => self.raw(&[0x48, 0x0F, 0xAF, 0xC1]),
            LirBinOp::Shl => self.raw(&[0x48, 0xD3, 0xE0]),
            LirBinOp::Shr => self.raw(&[0x48, 0xD3, 0xF8]),
            LirBinOp::And => self.raw(&[0x48, 0x21, 0xC8]),
            LirBinOp::Or => self.raw(&[0x48, 0x09, 0xC8]),
            LirBinOp::Xor => self.raw(&[0x48, 0x31, 0xC8]),
            _ => {}
        }
        self.store_vreg(dst, PhysReg::Rax);
    }

    fn emit_sat_bin(&mut self, dst: u32, op: SatOp, lhs: Operand, rhs: Operand) {
        self.load_operand(PhysReg::Rax, lhs);
        self.load_operand(PhysReg::Rcx, rhs);
        self.mov_reg_reg(PhysReg::Rdx, PhysReg::Rax); // 保存 lhs
        match op {
            SatOp::Add => self.raw(&[0x48, 0x01, 0xC8]), // add rax, rcx
            SatOp::Sub => self.raw(&[0x48, 0x29, 0xC8]), // sub rax, rcx
            SatOp::Mul => self.raw(&[0x48, 0x0F, 0xAF, 0xC1]), // imul rax, rcx
        }
        let done = self.internal_label("satdone");
        let neg = self.internal_label("satneg");
        self.jump_rel32(&[0x0F, 0x80], &neg); // 溢出即跳转到饱和修正
        self.jump_rel32(&[0xE9], &done);
        self.label_offset(&neg);
        match op {
            SatOp::Add | SatOp::Sub => {
                // 溢出方向由 lhs 符号决定：lhs < 0 -> MIN，否则 MAX。
                self.raw(&[0x48, 0x85, 0xD2]); // test rdx, rdx
                let satmin = self.internal_label("satmin");
                let after_max = self.internal_label("satmax");
                self.jump_rel32(&[0x0F, 0x88], &satmin);
                self.mov_reg_imm64_plain(PhysReg::Rax, i64::MAX);
                self.jump_rel32(&[0xE9], &after_max);
                self.label_offset(&satmin);
                self.mov_reg_imm64_plain(PhysReg::Rax, i64::MIN);
                self.label_offset(&after_max);
            }
            SatOp::Mul => {
                // 乘积溢出方向 = sign(lhs) ^ sign(rhs)。
                self.raw(&[0x48, 0x31, 0xCA]); // xor rdx, rcx
                self.raw(&[0x48, 0x85, 0xD2]); // test rdx, rdx
                let satmin = self.internal_label("satmin");
                let after = self.internal_label("satmax");
                self.jump_rel32(&[0x0F, 0x88], &satmin); // js satmin
                self.mov_reg_imm64_plain(PhysReg::Rax, i64::MAX);
                self.jump_rel32(&[0xE9], &after);
                self.label_offset(&satmin);
                self.mov_reg_imm64_plain(PhysReg::Rax, i64::MIN);
                self.label_offset(&after);
            }
        }
        self.label_offset(&done);
        self.store_vreg(dst, PhysReg::Rax);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_size_is_always_8_mod_16_and_large_enough() {
        for raw in [0usize, 8, 40, 41, 48, 56, 57, 120] {
            let frame = frame_size_for(raw);
            assert!(frame >= raw, "raw={raw} frame={frame}");
            assert_eq!(frame % 16, 8, "raw={raw} frame={frame}");
        }
        assert_eq!(frame_size_for(40), 40);
        assert_eq!(frame_size_for(0), 8);
    }

    #[test]
    fn compiles_simple_return_constant_function() {
        use li_lir::LirFunc;
        let program = LirProgram {
            funcs: vec![LirFunc {
                name: "主".to_string(),
                params: vec![],
                num_vregs: 1,
                instrs: vec![
                    LirInstr::Const { dst: 0, value: 42 },
                    LirInstr::Return(Some(Operand::Reg(0))),
                ],
            }],
            strings: vec![],
            globals: vec![],
        };
        let object = compile_program(&program).unwrap();
        assert_eq!(object.symbols.len(), 1);
        assert_eq!(object.symbols[0].name, "主");
        // 结尾应为 ret (C3)
        assert_eq!(*object.code.last().unwrap(), 0xC3);
        assert!(object.relocations.is_empty());
    }

    #[test]
    fn compiles_string_and_call_relocations() {
        use li_lir::LirFunc;
        let program = LirProgram {
            funcs: vec![LirFunc {
                name: "主".to_string(),
                params: vec![],
                num_vregs: 3,
                instrs: vec![
                    LirInstr::StrAddr { dst: 0, id: 0 },
                    LirInstr::Call {
                        dst: 1,
                        func: "__li_write_str".to_string(),
                        args: vec![Operand::Reg(0), Operand::Imm(3)],
                    },
                    LirInstr::Const { dst: 2, value: 0 },
                    LirInstr::Return(Some(Operand::Reg(2))),
                ],
            }],
            strings: vec![b"hi\n".to_vec()],
            globals: vec![],
        };
        let object = compile_program(&program).unwrap();
        let abs: Vec<_> = object
            .relocations
            .iter()
            .filter(|r| r.kind == RelocKind::Abs64)
            .collect();
        assert_eq!(abs.len(), 1);
        assert_eq!(abs[0].symbol, "__li_str_0");
        let rel: Vec<_> = object
            .relocations
            .iter()
            .filter(|r| r.kind == RelocKind::Rel32)
            .collect();
        assert_eq!(rel.len(), 1);
        assert_eq!(rel[0].symbol, "__li_write_str");
    }

    #[test]
    fn rejects_more_than_six_call_arguments() {
        use li_lir::LirFunc;
        let program = LirProgram {
            funcs: vec![LirFunc {
                name: "主".to_string(),
                params: vec![],
                num_vregs: 1,
                instrs: vec![LirInstr::Call {
                    dst: 0,
                    func: "f".to_string(),
                    args: vec![Operand::Imm(0); 7],
                }],
            }],
            strings: vec![],
            globals: vec![],
        };
        assert!(compile_program(&program).is_err());
    }
}
