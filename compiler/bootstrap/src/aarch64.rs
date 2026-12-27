//! AArch64 汇编器 + 原生代码生成（LIR → AArch64）+ Mach-O 64 位对象文件生成器。 | EN: AArch64 assembler + native code generation (LIR -> AArch64) + Mach-O 64-bit object writer.
//!
//! 全部从零实现：指令编码查表、局部标签回填、字符串常量池（长度前缀描述符）、 | EN: All implemented from scratch: instruction encoding tables, local label backpatching, string constant pool (length-prefixed descriptors),
//! 重定位记录（ARM64_RELOC_BRANCH26 / PAGE21 / PAGEOFF12 / UNSIGNED）与 MH_OBJECT 写入。 | EN: Relocation records (ARM64_RELOC_BRANCH26 / PAGE21 / PAGEOFF12 / UNSIGNED) and MH_OBJECT emission.
//!
//! M1 原生后端覆盖子集：i64/bool 运算、比较、分支、循环、函数调用（≤8 参数）、递归、 | EN: M1 native backend subset: i64/bool operations, comparisons, branches, loops, function calls (up to 8 args), recursion,
//! 字符串字面量打印（write 系统调用）、panic、exit。浮点/数组/结构体会给出明确诊断。 | EN: String literal printing (write syscall), panic, exit. Clear diagnostics for floats/arrays/structs outside the subset.

use crate::lir::*;
use std::collections::{HashMap, HashSet};

// ============================ 指令编码 ============================ | EN: instruction encoding

pub const COND_EQ: u32 = 0;
pub const COND_NE: u32 = 1;
pub const COND_HS: u32 = 2;
pub const COND_LO: u32 = 3;
pub const COND_GE: u32 = 10;
pub const COND_LT: u32 = 11;
pub const COND_GT: u32 = 12;
pub const COND_LE: u32 = 13;

pub fn movz(rd: u32, imm16: u32, shift: u32) -> u32 {
    let hw = (shift / 16) & 3;
    0xD280_0000 | (hw << 21) | ((imm16 & 0xFFFF) << 5) | (rd & 31)
}
pub fn movk(rd: u32, imm16: u32, shift: u32) -> u32 {
    let hw = (shift / 16) & 3;
    0xF280_0000 | (hw << 21) | ((imm16 & 0xFFFF) << 5) | (rd & 31)
}
pub fn add_imm(rd: u32, rn: u32, imm12: u32) -> u32 {
    0x9100_0000 | ((imm12 & 0xFFF) << 10) | ((rn & 31) << 5) | (rd & 31)
}
pub fn sub_imm(rd: u32, rn: u32, imm12: u32) -> u32 {
    0xD100_0000 | ((imm12 & 0xFFF) << 10) | ((rn & 31) << 5) | (rd & 31)
}
pub fn subs_imm(rd: u32, rn: u32, imm12: u32) -> u32 {
    0xF100_0000 | ((imm12 & 0xFFF) << 10) | ((rn & 31) << 5) | (rd & 31)
}
pub fn add_reg(rd: u32, rn: u32, rm: u32) -> u32 {
    0x8B00_0000 | ((rm & 31) << 16) | ((rn & 31) << 5) | (rd & 31)
}
pub fn sub_reg(rd: u32, rn: u32, rm: u32) -> u32 {
    0xCB00_0000 | ((rm & 31) << 16) | ((rn & 31) << 5) | (rd & 31)
}
pub fn subs_reg(rd: u32, rn: u32, rm: u32) -> u32 {
    0xEB00_0000 | ((rm & 31) << 16) | ((rn & 31) << 5) | (rd & 31)
}
pub fn and_reg(rd: u32, rn: u32, rm: u32) -> u32 {
    0x8A00_0000 | ((rm & 31) << 16) | ((rn & 31) << 5) | (rd & 31)
}
pub fn orr_reg(rd: u32, rn: u32, rm: u32) -> u32 {
    0xAA00_0000 | ((rm & 31) << 16) | ((rn & 31) << 5) | (rd & 31)
}
pub fn eor_reg(rd: u32, rn: u32, rm: u32) -> u32 {
    0xCA00_0000 | ((rm & 31) << 16) | ((rn & 31) << 5) | (rd & 31)
}
pub fn mov_reg(rd: u32, rm: u32) -> u32 {
    orr_reg(rd, 31, rm)
}
pub fn mul_reg(rd: u32, rn: u32, rm: u32) -> u32 {
    0x9B00_7C00 | ((rm & 31) << 16) | ((rn & 31) << 5) | (rd & 31)
}
pub fn sdiv_reg(rd: u32, rn: u32, rm: u32) -> u32 {
    0x9AC0_0C00 | ((rm & 31) << 16) | ((rn & 31) << 5) | (rd & 31)
}
/// UDIV Xd, Xn, Xm（无符号除法） | EN: UDIV Xd, Xn, Xm (unsigned division)
pub fn udiv_reg(rd: u32, rn: u32, rm: u32) -> u32 {
    0x9AC0_0800 | ((rm & 31) << 16) | ((rn & 31) << 5) | (rd & 31)
}
/// STRB Wt, [Xn, #uoff]（字节存储，无符号偏移） | EN: STRB Wt, [Xn, #uoff] (byte store, unsigned offset)
pub fn strb_uoff(rt: u32, rn: u32, off_bytes: u32) -> u32 {
    0x3900_0000 | ((off_bytes & 0xFFF) << 10) | ((rn & 31) << 5) | (rt & 31)
}
pub fn msub_reg(rd: u32, rn: u32, rm: u32, ra: u32) -> u32 {
    0x9B00_8000 | ((rm & 31) << 16) | ((ra & 31) << 10) | ((rn & 31) << 5) | (rd & 31)
}
pub fn neg_reg(rd: u32, rm: u32) -> u32 {
    sub_reg(rd, 31, rm)
}
pub fn lslv(rd: u32, rn: u32, rm: u32) -> u32 {
    0x9AC0_2000 | ((rm & 31) << 16) | ((rn & 31) << 5) | (rd & 31)
}
pub fn lsrv(rd: u32, rn: u32, rm: u32) -> u32 {
    0x9AC0_2400 | ((rm & 31) << 16) | ((rn & 31) << 5) | (rd & 31)
}
pub fn asrv(rd: u32, rn: u32, rm: u32) -> u32 {
    0x9AC0_2800 | ((rm & 31) << 16) | ((rn & 31) << 5) | (rd & 31)
}
/// CSET Xd, cond（cond 为真则 1，否则 0） | EN: CSET Xd, cond (1 if cond true, else 0)
pub fn cset(rd: u32, cond: u32) -> u32 {
    let inv = cond ^ 1;
    0x9A9F_07E0 | (inv << 12) | (rd & 31)
}
pub fn cmp_reg(rn: u32, rm: u32) -> u32 {
    subs_reg(31, rn, rm)
}
pub fn cmp_imm(rn: u32, imm12: u32) -> u32 {
    subs_imm(31, rn, imm12)
}
pub fn ret() -> u32 {
    0xD65F_03C0
}
pub fn nop() -> u32 {
    0xD503_201F
}
pub fn svc(imm16: u32) -> u32 {
    0xD400_0001 | ((imm16 & 0xFFFF) << 5)
}
/// LDR Xt, [Xn, #uoff]（无符号偏移，必须 8 字节对齐；Xn=31 表示 SP） | EN: LDR Xt, [Xn, #uoff] (unsigned offset, must be 8-byte aligned; Xn=31 means SP)
pub fn ldr_uoff(rt: u32, rn: u32, off_bytes: u32) -> u32 {
    0xF940_0000 | (((off_bytes >> 3) & 0xFFF) << 10) | ((rn & 31) << 5) | (rt & 31)
}
pub fn str_uoff(rt: u32, rn: u32, off_bytes: u32) -> u32 {
    0xF900_0000 | (((off_bytes >> 3) & 0xFFF) << 10) | ((rn & 31) << 5) | (rt & 31)
}
pub fn stp_pre(rt1: u32, rt2: u32, rn: u32, imm_signed: i32) -> u32 {
    let imm7 = ((imm_signed / 8) as u32) & 0x7F;
    0xA980_0000 | (imm7 << 15) | ((rt2 & 31) << 10) | ((rn & 31) << 5) | (rt1 & 31)
}
pub fn ldp_post(rt1: u32, rt2: u32, rn: u32, imm_signed: i32) -> u32 {
    let imm7 = ((imm_signed / 8) as u32) & 0x7F;
    0xA8C0_0000 | (imm7 << 15) | ((rt2 & 31) << 10) | ((rn & 31) << 5) | (rt1 & 31)
}
/// ADRP 占位（低 21 位由重定位回填） | EN: ADRP placeholder (low 21 bits filled by relocation)
pub fn adrp_placeholder(rd: u32) -> u32 {
    0x9000_0000 | (rd & 31)
}
/// ADD Xd, Xn, #imm12（PAGEOFF12 重定位回填 imm12） | EN: ADD Xd, Xn, #imm12 (PAGEOFF12 relocation patches imm12)
pub fn add_lo12_placeholder(rd: u32, rn: u32) -> u32 {
    0x9100_0000 | ((rn & 31) << 5) | (rd & 31)
}
/// B 占位（imm26 由重定位/回填写入） | EN: B placeholder (imm26 filled by relocation/backpatch)
pub fn b_placeholder() -> u32 {
    0x1400_0000
}
pub fn bl_placeholder() -> u32 {
    0x9400_0000
}
pub fn bcond_placeholder(cond: u32) -> u32 {
    0x5400_0000 | (cond & 31)
}

// ============================ 重定位与符号 ============================ | EN: relocations and symbols

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RelocKind {
    Unsigned = 0,
    Branch26 = 2,
    Page21 = 3,
    PageOff12 = 4,
}

#[derive(Clone, Debug)]
pub struct ObjectReloc {
    pub section: u8, // 1=__text, 2=__const
    pub offset: u32, // 段内字节偏移 | EN: Byte offset within the segment
    pub symbol: String,
    pub kind: RelocKind,
    pub pcrel: bool,
    pub length: u8, // 2 表示 4 字节指令，3 表示 8 字节 | EN: 2 means a 4-byte instruction, 3 means 8 bytes
}

#[derive(Clone, Debug)]
pub struct SymDef {
    pub name: String,
    pub section: u8,
    pub offset: u32,
}

pub struct Assembler {
    pub text: Vec<u32>,
    pub const_data: Vec<u8>,
    pub symbols: Vec<SymDef>,
    sym_set: HashSet<String>,
    pub relocs: Vec<ObjectReloc>,
    labels: HashMap<u32, usize>, // 汇编局部标签 → 指令下标 | EN: Assembler local label -> instruction index
    patches: Vec<(usize, u32, bool)>,
    next_label: u32,
    str_counter: u32,
    pub asm_log: Vec<String>,
}

impl Assembler {
    pub fn new() -> Assembler {
        Assembler {
            text: Vec::new(),
            const_data: Vec::new(),
            symbols: Vec::new(),
            sym_set: HashSet::new(),
            relocs: Vec::new(),
            labels: HashMap::new(),
            patches: Vec::new(),
            next_label: 0,
            str_counter: 0,
            asm_log: Vec::new(),
        }
    }

    pub fn new_label(&mut self) -> u32 {
        let l = self.next_label;
        self.next_label += 1;
        l
    }

    pub fn bind_label(&mut self, id: u32) {
        self.labels.insert(id, self.text.len());
        self.asm_log.push(format!("L{}:", id));
    }

    /// 发射一条指令并记录到汇编清单 | EN: Emit one instruction and record it in the assembly listing
    pub fn emit(&mut self, insn: u32, note: &str) {
        self.text.push(insn);
        self.asm_log.push(format!("  {:08X}  // {}", insn, note));
    }

    pub fn emit_raw(&mut self, insn: u32) {
        self.text.push(insn);
    }

    pub fn b_label(&mut self, id: u32) {
        let idx = self.text.len();
        self.text.push(b_placeholder());
        self.patches.push((idx, id, false));
        self.asm_log.push(format!("  B L{}", id));
    }

    pub fn bcond_label(&mut self, cond: u32, id: u32) {
        let idx = self.text.len();
        self.text.push(bcond_placeholder(cond));
        self.patches.push((idx, id, true));
        self.asm_log.push(format!("  B.cond({}) L{}", cond, id));
    }

    // 常用指令发射封装 | EN: Common instruction emission helpers
    pub fn movz(&mut self, rd: u32, imm16: u32, shift: u32) {
        self.emit(movz(rd, imm16, shift), &format!("movz x{}, #{}, lsl {}", rd, imm16, shift));
    }
    pub fn movk(&mut self, rd: u32, imm16: u32, shift: u32) {
        self.emit(movk(rd, imm16, shift), &format!("movk x{}, #{}, lsl {}", rd, imm16, shift));
    }
    pub fn mov_imm64(&mut self, rd: u32, val: i64) {
        let v = val as u64;
        self.movz(rd, (v & 0xFFFF) as u32, 0);
        for sh in [16u32, 32, 48] {
            let chunk = ((v >> sh) & 0xFFFF) as u32;
            if chunk != 0 {
                self.movk(rd, chunk, sh);
            }
        }
    }
    pub fn add_imm(&mut self, rd: u32, rn: u32, imm: u32) {
        self.emit(add_imm(rd, rn, imm), &format!("add x{}, x{}, #{}", rd, rn, imm));
    }
    pub fn sub_imm(&mut self, rd: u32, rn: u32, imm: u32) {
        self.emit(sub_imm(rd, rn, imm), &format!("sub x{}, x{}, #{}", rd, rn, imm));
    }
    pub fn add_reg(&mut self, rd: u32, rn: u32, rm: u32) {
        self.emit(add_reg(rd, rn, rm), &format!("add x{}, x{}, x{}", rd, rn, rm));
    }
    pub fn sub_reg(&mut self, rd: u32, rn: u32, rm: u32) {
        self.emit(sub_reg(rd, rn, rm), &format!("sub x{}, x{}, x{}", rd, rn, rm));
    }
    pub fn mul_reg(&mut self, rd: u32, rn: u32, rm: u32) {
        self.emit(mul_reg(rd, rn, rm), &format!("mul x{}, x{}, x{}", rd, rn, rm));
    }
    pub fn sdiv_reg(&mut self, rd: u32, rn: u32, rm: u32) {
        self.emit(sdiv_reg(rd, rn, rm), &format!("sdiv x{}, x{}, x{}", rd, rn, rm));
    }
    pub fn msub_reg(&mut self, rd: u32, rn: u32, rm: u32, ra: u32) {
        self.emit(msub_reg(rd, rn, rm, ra), &format!("msub x{}, x{}, x{}, x{}", rd, rn, rm, ra));
    }
    pub fn neg_reg(&mut self, rd: u32, rm: u32) {
        self.emit(neg_reg(rd, rm), &format!("neg x{}, x{}", rd, rm));
    }
    pub fn and_reg(&mut self, rd: u32, rn: u32, rm: u32) {
        self.emit(and_reg(rd, rn, rm), &format!("and x{}, x{}, x{}", rd, rn, rm));
    }
    pub fn orr_reg(&mut self, rd: u32, rn: u32, rm: u32) {
        self.emit(orr_reg(rd, rn, rm), &format!("orr x{}, x{}, x{}", rd, rn, rm));
    }
    pub fn eor_reg(&mut self, rd: u32, rn: u32, rm: u32) {
        self.emit(eor_reg(rd, rn, rm), &format!("eor x{}, x{}, x{}", rd, rn, rm));
    }
    pub fn mov_reg(&mut self, rd: u32, rm: u32) {
        self.emit(mov_reg(rd, rm), &format!("mov x{}, x{}", rd, rm));
    }
    pub fn lslv(&mut self, rd: u32, rn: u32, rm: u32) {
        self.emit(lslv(rd, rn, rm), &format!("lslv x{}, x{}, x{}", rd, rn, rm));
    }
    pub fn lsrv(&mut self, rd: u32, rn: u32, rm: u32) {
        self.emit(lsrv(rd, rn, rm), &format!("lsrv x{}, x{}, x{}", rd, rn, rm));
    }
    pub fn asrv(&mut self, rd: u32, rn: u32, rm: u32) {
        self.emit(asrv(rd, rn, rm), &format!("asrv x{}, x{}, x{}", rd, rn, rm));
    }
    pub fn cset(&mut self, rd: u32, cond: u32) {
        self.emit(cset(rd, cond), &format!("cset x{}, cond{}", rd, cond));
    }
    pub fn cmp_reg(&mut self, rn: u32, rm: u32) {
        self.emit(cmp_reg(rn, rm), &format!("cmp x{}, x{}", rn, rm));
    }
    pub fn cmp_imm(&mut self, rn: u32, imm: u32) {
        self.emit(cmp_imm(rn, imm), &format!("cmp x{}, #{}", rn, imm));
    }
    pub fn ldr(&mut self, rt: u32, rn: u32, off: u32) {
        self.emit(ldr_uoff(rt, rn, off), &format!("ldr x{}, [x{}, #{}]", rt, rn, off));
    }
    pub fn str(&mut self, rt: u32, rn: u32, off: u32) {
        self.emit(str_uoff(rt, rn, off), &format!("str x{}, [x{}, #{}]", rt, rn, off));
    }
    pub fn ret(&mut self) {
        self.emit(ret(), "ret");
    }
    pub fn svc(&mut self, imm: u32) {
        self.emit(svc(imm), &format!("svc #{}", imm));
    }

    pub fn define_symbol(&mut self, name: &str, section: u8, offset: u32) -> Result<(), String> {
        if !self.sym_set.insert(name.to_string()) {
            return Err(format!("汇编错误：符号 `{}` 重复定义", name));
        }
        self.symbols.push(SymDef { name: name.to_string(), section, offset });
        Ok(())
    }

    /// 定义当前函数入口符号 | EN: Define the current function's entry symbol
    pub fn define_func(&mut self, name: &str) -> Result<(), String> {
        let off = (self.text.len() * 4) as u32;
        self.define_symbol(name, 1, off)
    }

    /// 发出 `bl symbol`，记录 BRANCH26 外部重定位 | EN: Emit `bl symbol` and record a BRANCH26 external relocation
    pub fn bl_symbol(&mut self, sym: &str) {
        let insn_idx = self.text.len();
        self.text.push(bl_placeholder());
        self.asm_log.push(format!("  BL {}", sym));
        self.relocs.push(ObjectReloc {
            section: 1,
            offset: (insn_idx * 4) as u32,
            symbol: sym.to_string(),
            kind: RelocKind::Branch26,
            pcrel: true,
            length: 2,
        });
    }

    /// 发出 `adrp xd, symbol`（PAGE21 重定位） | EN: Emit `adrp xd, symbol` (PAGE21 relocation)
    pub fn adrp_symbol(&mut self, rd: u32, sym: &str) {
        let insn_idx = self.text.len();
        self.text.push(adrp_placeholder(rd));
        self.asm_log.push(format!("  ADRP x{}, {}", rd, sym));
        self.relocs.push(ObjectReloc {
            section: 1,
            offset: (insn_idx * 4) as u32,
            symbol: sym.to_string(),
            kind: RelocKind::Page21,
            pcrel: true,
            length: 2,
        });
    }

    /// 发出 `add xd, xn, #:lo12:symbol`（PAGEOFF12 重定位） | EN: Emit `add xd, xn, #:lo12:symbol` (PAGEOFF12 relocation)
    pub fn add_lo12_symbol(&mut self, rd: u32, rn: u32, sym: &str) {
        let insn_idx = self.text.len();
        self.text.push(add_lo12_placeholder(rd, rn));
        self.asm_log.push(format!("  ADD x{}, x{}, #:lo12:{}", rd, rn, sym));
        self.relocs.push(ObjectReloc {
            section: 1,
            offset: (insn_idx * 4) as u32,
            symbol: sym.to_string(),
            kind: RelocKind::PageOff12,
            pcrel: false,
            length: 2,
        });
    }

    /// 把字符串常量加入 __const：描述符 { len: u64, ptr: u64 } + 字节数据。返回描述符符号名。 | EN: Add a string constant to __const: descriptor { len: u64, ptr: u64 } + byte data. Returns descriptor symbol name.
    pub fn add_string(&mut self, s: &str) -> String {
        let n = self.str_counter;
        self.str_counter += 1;
        while self.const_data.len() % 8 != 0 {
            self.const_data.push(0);
        }
        let desc_off = self.const_data.len() as u32;
        let bytes = s.as_bytes();
        self.const_data.extend_from_slice(&(bytes.len() as u64).to_le_bytes());
        let ptr_field_off = self.const_data.len() as u32;
        self.const_data.extend_from_slice(&0u64.to_le_bytes());
        let data_off = self.const_data.len() as u32;
        self.const_data.extend_from_slice(bytes);
        self.const_data.push(0);
        let desc_sym = format!("Lstrd_{}", n);
        let data_sym = format!("Lstrb_{}", n);
        let _ = self.define_symbol(&desc_sym, 2, desc_off);
        let _ = self.define_symbol(&data_sym, 2, data_off);
        self.relocs.push(ObjectReloc {
            section: 2,
            offset: ptr_field_off,
            symbol: data_sym,
            kind: RelocKind::Unsigned,
            pcrel: false,
            length: 3,
        });
        desc_sym
    }

    /// 回填局部标签并输出对象文件字节 | EN: Backpatch local labels and emit object file bytes
    pub fn finish_object(mut self) -> Result<Vec<u8>, String> {
        for (idx, label, is_cond) in self.patches.clone() {
            let target = *self
                .labels
                .get(&label)
                .ok_or_else(|| format!("汇编错误：引用了未绑定标签 L{}", label))?;
            let delta = target as i64 - idx as i64; // 以指令为单位 | EN: in instruction units
            if is_cond {
                if delta < -(1 << 18) || delta >= (1 << 18) {
                    return Err("汇编错误：条件分支超出 ±1MiB 范围".into());
                }
                let imm19 = (delta as u32) & 0x7FFFF;
                self.text[idx] = (self.text[idx] & !(0x7FFFF << 5)) | (imm19 << 5);
            } else {
                if delta < -(1 << 25) || delta >= (1 << 25) {
                    return Err("汇编错误：分支超出 ±128MiB 范围".into());
                }
                let imm26 = (delta as u32) & 0x03FF_FFFF;
                self.text[idx] = (self.text[idx] & 0xFC00_0000) | imm26;
            }
        }
        write_macho_object(&self.text, &self.const_data, &self.symbols, &self.relocs)
    }
}

// ============================ Mach-O 对象文件写入 ============================ | EN: Mach-O object file emission

fn w32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}
fn w64(out: &mut Vec<u8>, v: u64) {
    out.extend_from_slice(&v.to_le_bytes());
}
fn w16(out: &mut Vec<u8>, v: u16) {
    out.extend_from_slice(&v.to_le_bytes());
}
fn wstr16(out: &mut Vec<u8>, s: &str) {
    let mut b = [0u8; 16];
    let sb = s.as_bytes();
    let n = sb.len().min(16);
    b[..n].copy_from_slice(&sb[..n]);
    out.extend_from_slice(&b);
}

pub fn align8(n: usize) -> usize {
    (n + 7) & !7
}

/// 生成 MH_OBJECT（ARM64）对象文件 | EN: Generate an MH_OBJECT (ARM64) object file
pub fn write_macho_object(
    text: &[u32],
    const_data: &[u8],
    sym_defs: &[SymDef],
    relocs: &[ObjectReloc],
) -> Result<Vec<u8>, String> {
    let text_bytes: Vec<u8> = text.iter().flat_map(|i| i.to_le_bytes()).collect();
    let text_size = text_bytes.len();
    let const_size = const_data.len();

    let defined_names: HashSet<&str> = sym_defs.iter().map(|s| s.name.as_str()).collect();
    let mut locals: Vec<&SymDef> = sym_defs.iter().filter(|s| s.section == 2).collect();
    let mut extdefs: Vec<&SymDef> = sym_defs.iter().filter(|s| s.section == 1).collect();
    locals.sort_by(|a, b| a.name.cmp(&b.name));
    extdefs.sort_by(|a, b| a.name.cmp(&b.name));
    let mut undef_names: Vec<String> = Vec::new();
    let mut undef_set: HashSet<String> = HashSet::new();
    for r in relocs {
        if !defined_names.contains(r.symbol.as_str()) && undef_set.insert(r.symbol.clone()) {
            undef_names.push(r.symbol.clone());
        }
    }
    undef_names.sort();

    let nlocals = locals.len();
    let nextdef = extdefs.len();
    let nundef = undef_names.len();
    let nsyms = nlocals + nextdef + nundef;

    let cmds_size = 232 + 24 + 80 + 24;
    let text_off = align8(32 + cmds_size) as u32;
    let const_off = align8((text_off + text_size as u32) as usize) as u32;

    let mut strtab: Vec<u8> = vec![0];
    let mut add_str = |s: &str| -> u32 {
        let off = strtab.len() as u32;
        strtab.extend_from_slice(s.as_bytes());
        strtab.push(0);
        off
    };

    let mut name_to_idx: HashMap<String, usize> = HashMap::new();
    let mut nlists: Vec<(u32, u8, u8, u16, u64)> = Vec::new();
    for s in &locals {
        let strx = add_str(&s.name);
        let idx = nlists.len();
        name_to_idx.insert(s.name.clone(), idx);
        nlists.push((strx, 0x0E, s.section, 0, (const_off + s.offset) as u64));
    }
    for s in &extdefs {
        let strx = add_str(&s.name);
        let idx = nlists.len();
        name_to_idx.insert(s.name.clone(), idx);
        nlists.push((strx, 0x0F, s.section, 0, (text_off + s.offset) as u64));
    }
    for name in &undef_names {
        let strx = add_str(name);
        let idx = nlists.len();
        name_to_idx.insert(name.clone(), idx);
        nlists.push((strx, 0x01, 0, 0, 0));
    }

    let mut text_relocs: Vec<&ObjectReloc> = relocs.iter().filter(|r| r.section == 1).collect();
    let mut const_relocs: Vec<&ObjectReloc> = relocs.iter().filter(|r| r.section == 2).collect();
    text_relocs.sort_by_key(|r| r.offset);
    const_relocs.sort_by_key(|r| r.offset);

    let mut cur = align8(const_off as usize + const_size);
    let text_reloff = cur as u32;
    cur += text_relocs.len() * 8;
    let const_reloff = cur as u32;
    cur += const_relocs.len() * 8;
    let symoff = cur as u32;
    cur += nsyms * 16;
    let stroff = cur as u32;
    cur += strtab.len();
    let filesize = cur as u32;

    let mut out: Vec<u8> = Vec::with_capacity(filesize as usize);
    // ---- mach_header_64 ----
    w32(&mut out, 0xFEED_FACF);
    w32(&mut out, 0x0100_000C);
    w32(&mut out, 0);
    w32(&mut out, 1); // MH_OBJECT
    w32(&mut out, 4);
    w32(&mut out, cmds_size as u32);
    w32(&mut out, 0x2000);
    w32(&mut out, 0);

    // ---- LC_SEGMENT_64 ----
    w32(&mut out, 0x19);
    w32(&mut out, 232);
    wstr16(&mut out, "");
    w64(&mut out, 0);
    w64(&mut out, filesize as u64);
    w64(&mut out, 0);
    w64(&mut out, filesize as u64);
    w32(&mut out, 7);
    w32(&mut out, 7);
    w32(&mut out, 2);
    w32(&mut out, 0);
    // section __text
    wstr16(&mut out, "__text");
    wstr16(&mut out, "__TEXT");
    w64(&mut out, text_off as u64);
    w64(&mut out, text_size as u64);
    w32(&mut out, text_off);
    w32(&mut out, 2);
    w32(&mut out, text_reloff);
    w32(&mut out, text_relocs.len() as u32);
    w32(&mut out, 0x8000_0400);
    w32(&mut out, 0);
    w32(&mut out, 0);
    w32(&mut out, 0);
    // section __const
    wstr16(&mut out, "__const");
    wstr16(&mut out, "__TEXT");
    w64(&mut out, const_off as u64);
    w64(&mut out, const_size as u64);
    w32(&mut out, const_off);
    w32(&mut out, 3);
    w32(&mut out, const_reloff);
    w32(&mut out, const_relocs.len() as u32);
    w32(&mut out, 0);
    w32(&mut out, 0);
    w32(&mut out, 0);
    w32(&mut out, 0);

    // ---- LC_SYMTAB ----
    w32(&mut out, 0x2);
    w32(&mut out, 24);
    w32(&mut out, symoff);
    w32(&mut out, nsyms as u32);
    w32(&mut out, stroff);
    w32(&mut out, strtab.len() as u32);

    // ---- LC_DYSYMTAB ----
    w32(&mut out, 0xB);
    w32(&mut out, 80);
    w32(&mut out, 0);
    w32(&mut out, nlocals as u32);
    w32(&mut out, nlocals as u32);
    w32(&mut out, nextdef as u32);
    w32(&mut out, (nlocals + nextdef) as u32);
    w32(&mut out, nundef as u32);
    for _ in 0..12 {
        w32(&mut out, 0);
    }

    // ---- LC_BUILD_VERSION ----
    w32(&mut out, 0x32);
    w32(&mut out, 24);
    w32(&mut out, 1);
    w32(&mut out, 0x000B_0000);
    w32(&mut out, 0x000B_0000);
    w32(&mut out, 0);

    while out.len() < text_off as usize {
        out.push(0);
    }
    out.extend_from_slice(&text_bytes);
    while out.len() < const_off as usize {
        out.push(0);
    }
    out.extend_from_slice(const_data);
    while out.len() < text_reloff as usize {
        out.push(0);
    }
    let write_reloc = |out: &mut Vec<u8>, r: &ObjectReloc, map: &HashMap<String, usize>| -> Result<(), String> {
        let symidx = *map
            .get(&r.symbol)
            .ok_or_else(|| format!("对象生成错误：重定位引用了未知符号 `{}`", r.symbol))?;
        w32(out, r.offset);
        let info: u32 = ((symidx as u32) & 0x00FF_FFFF)
            | (if r.pcrel { 1 << 24 } else { 0 })
            | (((r.length as u32) & 3) << 25)
            | (1 << 27)
            | (((r.kind as u32) & 0xF) << 28);
        w32(out, info);
        Ok(())
    };
    for r in &text_relocs {
        write_reloc(&mut out, r, &name_to_idx)?;
    }
    while out.len() < const_reloff as usize {
        out.push(0);
    }
    for r in &const_relocs {
        write_reloc(&mut out, r, &name_to_idx)?;
    }
    while out.len() < symoff as usize {
        out.push(0);
    }
    for (strx, ntype, nsect, ndesc, nval) in &nlists {
        w32(&mut out, *strx);
        out.push(*ntype);
        out.push(*nsect);
        w16(&mut out, *ndesc);
        w64(&mut out, *nval);
    }
    while out.len() < stroff as usize {
        out.push(0);
    }
    out.extend_from_slice(&strtab);
    while out.len() < filesize as usize {
        out.push(0);
    }
    Ok(out)
}

// ============================ 原生代码生成 ============================ | EN: native code generation

/// 把语义检查后的程序编译为 AArch64 汇编文本与 Mach-O 对象文件。 | EN: Compile a semantically checked program to AArch64 assembly text and a Mach-O object file.
/// 返回 (汇编清单文本, 对象文件字节)。 | EN: Return (assembly listing text, object file bytes).
pub fn compile_program(prog: &CheckedProgram) -> Result<(String, Vec<u8>), String> {
    // 统一能力表前置检查（M2 §8.1.5）：不支持的能力由 object::unsupported_for 统一给出中文诊断 | EN: Unified capability pre-check (M2 §8.1.5): unsupported capabilities receive a unified Chinese diagnostic from object::unsupported_for
    let unsupported = crate::object::unsupported_for(prog, "aarch64-apple-darwin");
    if !unsupported.is_empty() {
        let detail = unsupported.join("；");
        return Err(format!("原生后端 M1 子集暂不支持 {}（目标 aarch64-apple-darwin，能力表见 `li caps`）", detail));
    }
    let entry = prog
        .entry
        .clone()
        .ok_or_else(|| "原生后端需要入口函数 main".to_string())?;
    let mut a = Assembler::new();

    // 入口桩：调用 main，然后以返回值为退出码执行 exit 系统调用（macOS arm64：x16=1, svc #0x80） | EN: Entry stub: call main, then exit syscall with return value (macOS arm64: x16=1, svc #0x80)
    a.define_symbol("__li_entry", 1, 0)?;
    a.bl_symbol(&entry);
    a.movz(16, 1, 0);
    a.emit(svc(0x80), "svc #0x80 // exit(x0)");

    // 运行时辅助函数：有符号 64 位整数转十进制并写入 stdout（供 __print_i64/__println_i64 使用） | EN: Runtime helper: format signed 64-bit integer as decimal and write to stdout (for __print_i64/__println_i64)
    emit_print_i64_helper(&mut a)?;

    for f in &prog.funcs {
        if f.is_test {
            continue;
        }
        compile_function(&mut a, f)?;
    }
    let asm_text = a.log_text_and_more(&entry);
    let obj = a.finish_object()?;
    Ok((asm_text, obj))
}

impl Assembler {
    fn log_text_and_more(&self, entry: &str) -> String {
        let mut s = String::new();
        s.push_str("// li 自研 AArch64 汇编清单（M1 原生后端）\n");
        s.push_str(&format!("// 入口符号：__li_entry → bl {}\n", entry));
        s.push_str("// 说明：__const 字符串描述符 = { len: u64, ptr: u64 }\n\n");
        for l in &self.asm_log {
            s.push_str(l);
            s.push('\n');
        }
        s
    }
}

/// 发射 `__li_rt_print_i64`： | EN: Emit `__li_rt_print_i64`:
/// 输入 x0 = 有符号 64 位整数；用无符号除法逐位取余写入栈上缓冲区，再 write(1, buf, len)。 | EN: Input x0 = signed 64-bit integer; extract digits with unsigned division into a stack buffer, then write(1, buf, len).
/// 不调用其它函数，仅破坏调用者保存寄存器 x0/x1/x2/x9..x16。 | EN: Calls no other functions; only clobbers caller-saved registers x0/x1/x2/x9..x16.
fn emit_print_i64_helper(a: &mut Assembler) -> Result<(), String> {
    a.define_func("__li_rt_print_i64")?;
    a.emit(stp_pre(29, 30, 31, -16), "stp x29, x30, [sp, #-16]!");
    a.emit(add_imm(29, 31, 0), "mov x29, sp");
    a.emit(sub_imm(31, 31, 48), "sub sp, sp, #48 // 数字缓冲区 32 字节");
    a.mov_reg(9, 0); // x9 = 原值 | EN: x9 = original value
    a.movz(10, 0, 0); // x10 = 负号标志 | EN: x10 = negative-sign flag
    a.cmp_imm(9, 0);
    let l_nonneg = a.new_label();
    a.bcond_label(COND_GE, l_nonneg); // 非负跳过取反 | EN: Skip negation when non-negative
    a.movz(10, 1, 0);
    a.emit(neg_reg(9, 9), "neg x9, x9");
    a.bind_label(l_nonneg);
    a.emit(add_imm(11, 31, 32), "add x11, sp, #32 // 写指针（从尾部向前）");
    a.movz(12, 10, 0); // 除数 10 | EN: Divisor 10
    let l_loop = a.new_label();
    a.bind_label(l_loop);
    a.emit(udiv_reg(13, 9, 12), "udiv x13, x9, x12");
    a.emit(msub_reg(14, 13, 12, 9), "msub x14, x13, x12, x9 // 余数");
    a.emit(add_imm(14, 14, 48), "add x14, x14, #48 // '0'");
    a.emit(sub_imm(11, 11, 1), "sub x11, x11, #1");
    a.emit(strb_uoff(14, 11, 0), "strb w14, [x11]");
    a.mov_reg(9, 13);
    a.cmp_imm(9, 0);
    a.bcond_label(COND_NE, l_loop);
    let l_nosign = a.new_label();
    a.cmp_imm(10, 0);
    a.bcond_label(COND_EQ, l_nosign);
    a.emit(sub_imm(11, 11, 1), "sub x11, x11, #1");
    a.movz(14, 45, 0); // '-'
    a.emit(strb_uoff(14, 11, 0), "strb w14, [x11] // '-'");
    a.bind_label(l_nosign);
    a.emit(add_imm(2, 31, 32), "add x2, sp, #32");
    a.emit(sub_reg(2, 2, 11), "sub x2, x2, x11 // 长度");
    a.mov_reg(1, 11);
    a.movz(0, 1, 0);
    a.movz(16, 4, 0);
    a.emit(svc(0x80), "svc #0x80 // write(1, x1, x2)");
    a.emit(add_imm(31, 29, 0), "mov sp, x29");
    a.emit(ldp_post(29, 30, 31, 16), "ldp x29, x30, [sp], #16");
    a.ret();
    Ok(())
}

fn slot_off(v: VReg) -> Result<u32, String> {
    let off = v * 8;
    if off > 32760 {
        return Err(format!("原生后端：虚拟寄存器 {} 的栈槽偏移 {} 超出无符号加载范围", v, off));
    }
    Ok(off)
}

fn compile_function(a: &mut Assembler, f: &LirFunc) -> Result<(), String> {
    let fail = |what: &str| format!("原生后端 M1 子集暂不支持 {}（函数 {}）", what, f.sym);
    if f.params.len() > 8 {
        return Err(fail("超过 8 个参数的函数调用"));
    }
    a.define_func(&f.sym)?;
    // 序言：stp x29, x30, [sp, #-16]! ; mov x29, sp ; sub sp, sp, #frame | EN: Prologue: stp x29, x30, [sp, #-16]! ; mov x29, sp ; sub sp, sp, #frame
    a.emit(stp_pre(29, 30, 31, -16), "stp x29, x30, [sp, #-16]!");
    a.emit(add_imm(29, 31, 0), "mov x29, sp");
    let frame = ((f.vreg_count as usize * 8 + 15) / 16 * 16) as u32;
    if frame > 0 {
        if frame > 4095 {
            return Err(fail("栈帧大于 4095 字节"));
        }
        a.emit(sub_imm(31, 31, frame), &format!("sub sp, sp, #{}", frame));
    }
    for i in 0..f.params.len() {
        let off = slot_off(i as u32)?;
        a.str(i as u32, 31, off);
    }

    let mut labels: HashMap<u32, u32> = HashMap::new();
    let epilogue = |a: &mut Assembler| {
        a.emit(add_imm(31, 29, 0), "mov sp, x29");
        a.emit(ldp_post(29, 30, 31, 16), "ldp x29, x30, [sp], #16");
        a.ret();
    };

    for inst in &f.insts {
        match inst {
            LInst::Const { dst, val } => {
                let doff = slot_off(*dst)?;
                match val {
                    ConstVal::I64(v) => {
                        a.mov_imm64(9, *v);
                        a.str(9, 31, doff);
                    }
                    ConstVal::Bool(b) => {
                        a.movz(9, if *b { 1 } else { 0 }, 0);
                        a.str(9, 31, doff);
                    }
                    ConstVal::Unit => {
                        a.movz(9, 0, 0);
                        a.str(9, 31, doff);
                    }
                    ConstVal::Str(s) => {
                        let sym = a.add_string(s);
                        a.adrp_symbol(9, &sym);
                        a.add_lo12_symbol(9, 9, &sym);
                        a.str(9, 31, doff);
                    }
                    ConstVal::F64(_) => return Err(fail("浮点常量 f64")),
                }
            }
            LInst::Copy { dst, src } => {
                let d = slot_off(*dst)?;
                let s = slot_off(*src)?;
                a.ldr(9, 31, s);
                a.str(9, 31, d);
            }
            LInst::Bin { op, dst, a: va, b: vb } => {
                let d = slot_off(*dst)?;
                let oa = slot_off(*va)?;
                let ob = slot_off(*vb)?;
                a.ldr(9, 31, oa);
                a.ldr(10, 31, ob);
                match op {
                    LBinOp::AddI => a.add_reg(11, 9, 10),
                    LBinOp::SubI => a.sub_reg(11, 9, 10),
                    LBinOp::MulI => a.mul_reg(11, 9, 10),
                    LBinOp::DivI => a.sdiv_reg(11, 9, 10),
                    LBinOp::RemI => {
                        a.sdiv_reg(11, 9, 10);
                        a.msub_reg(11, 11, 10, 9);
                    }
                    LBinOp::BitAnd => a.and_reg(11, 9, 10),
                    LBinOp::BitOr => a.orr_reg(11, 9, 10),
                    LBinOp::BitXor => a.eor_reg(11, 9, 10),
                    LBinOp::Shl => a.lslv(11, 9, 10),
                    LBinOp::Shr => a.asrv(11, 9, 10),
                    LBinOp::EqI | LBinOp::NeI | LBinOp::LtI | LBinOp::LeI | LBinOp::GtI | LBinOp::GeI => {
                        a.cmp_reg(9, 10);
                        let cond = match op {
                            LBinOp::EqI => COND_EQ,
                            LBinOp::NeI => COND_NE,
                            LBinOp::LtI => COND_LT,
                            LBinOp::LeI => COND_LE,
                            LBinOp::GtI => COND_GT,
                            _ => COND_GE,
                        };
                        a.cset(11, cond);
                    }
                    LBinOp::EqBool | LBinOp::NeBool => {
                        a.cmp_reg(9, 10);
                        a.cset(11, if *op == LBinOp::EqBool { COND_EQ } else { COND_NE });
                    }
                    LBinOp::AndBool | LBinOp::OrBool => {
                        a.and_reg(11, 9, 10);
                        if *op == LBinOp::OrBool {
                            a.orr_reg(11, 9, 10);
                        }
                    }
                    other => return Err(fail(&format!("二元运算 {:?}", other))),
                }
                a.str(11, 31, d);
            }
            LInst::Un { op, dst, a: va } => {
                let d = slot_off(*dst)?;
                let oa = slot_off(*va)?;
                a.ldr(9, 31, oa);
                match op {
                    LUnOp::NegI => a.neg_reg(11, 9),
                    LUnOp::NotBool => {
                        a.cmp_imm(9, 0);
                        a.cset(11, COND_EQ);
                    }
                    LUnOp::NegF => return Err(fail("浮点负号")),
                }
                a.str(11, 31, d);
            }
            LInst::Cast { .. } => return Err(fail("浮点类型转换")),
            LInst::Call { dst, func, args, .. } => {
                if args.len() > 8 {
                    return Err(fail("超过 8 个参数的函数调用"));
                }
                for (i, arg) in args.iter().enumerate() {
                    let off = slot_off(*arg)?;
                    a.ldr(i as u32, 31, off);
                }
                a.bl_symbol(func);
                if let Some(d) = dst {
                    let doff = slot_off(*d)?;
                    a.str(0, 31, doff);
                }
            }
            LInst::Builtin { dst, name, args, .. } => {
                match name.as_str() {
                    "__print" | "__println" | "__panic" => {
                        if args.len() != 1 {
                            return Err(fail("内建原语参数个数"));
                        }
                        let off = slot_off(args[0])?;
                        // M2：panic 消息写入 stderr（fd=2）并补换行，与 x86-64 原生后端语义一致 | EN: M2: panic messages go to stderr (fd=2) with a newline, matching x86-64 native backend semantics
                        let fd: u32 = if name == "__panic" { 2 } else { 1 };
                        a.ldr(1, 31, off);
                        a.ldr(2, 1, 0);
                        a.ldr(1, 1, 8);
                        a.movz(0, fd, 0);
                        a.movz(16, 4, 0);
                        a.svc(0x80);
                        if name == "__println" || name == "__panic" {
                            let nl = a.add_string("\n");
                            a.adrp_symbol(1, &nl);
                            a.add_lo12_symbol(1, 1, &nl);
                            a.ldr(2, 1, 0);
                            a.ldr(1, 1, 8);
                            a.movz(0, fd, 0);
                            a.movz(16, 4, 0);
                            a.svc(0x80);
                        }
                        if name == "__panic" {
                            a.movz(0, 101, 0);
                            a.movz(16, 1, 0);
                            a.svc(0x80);
                        }
                        if let Some(d) = dst {
                            let doff = slot_off(*d)?;
                            a.movz(9, 0, 0);
                            a.str(9, 31, doff);
                        }
                    }
                    "__print_i64" | "__println_i64" => {
                        if args.len() != 1 {
                            return Err(fail("内建原语参数个数"));
                        }
                        let off = slot_off(args[0])?;
                        a.ldr(0, 31, off);
                        a.bl_symbol("__li_rt_print_i64");
                        if name == "__println_i64" {
                            let nl = a.add_string("\n");
                            a.adrp_symbol(1, &nl);
                            a.add_lo12_symbol(1, 1, &nl);
                            a.ldr(2, 1, 0);
                            a.ldr(1, 1, 8);
                            a.movz(0, 1, 0);
                            a.movz(16, 4, 0);
                            a.svc(0x80);
                        }
                        if let Some(d) = dst {
                            let doff = slot_off(*d)?;
                            a.movz(9, 0, 0);
                            a.str(9, 31, doff);
                        }
                    }
                    "__sys_exit" => {
                        if args.len() != 1 {
                            return Err(fail("内建原语参数个数"));
                        }
                        let off = slot_off(args[0])?;
                        a.ldr(0, 31, off);
                        a.movz(16, 1, 0);
                        a.svc(0x80);
                        if let Some(d) = dst {
                            let doff = slot_off(*d)?;
                            a.movz(9, 0, 0);
                            a.str(9, 31, doff);
                        }
                    }
                    other => return Err(fail(&format!("内建原语 `{}`", other))),
                }
            }
            LInst::Label(id) => {
                let l = *labels.entry(*id).or_insert_with(|| a.new_label());
                a.bind_label(l);
            }
            LInst::Jump(id) => {
                let l = *labels.entry(*id).or_insert_with(|| a.new_label());
                a.b_label(l);
            }
            LInst::JumpIfFalse { cond, target } => {
                let off = slot_off(*cond)?;
                let l = *labels.entry(*target).or_insert_with(|| a.new_label());
                a.ldr(9, 31, off);
                a.cmp_imm(9, 0);
                a.bcond_label(COND_EQ, l);
            }
            LInst::JumpIfTrue { cond, target } => {
                let off = slot_off(*cond)?;
                let l = *labels.entry(*target).or_insert_with(|| a.new_label());
                a.ldr(9, 31, off);
                a.cmp_imm(9, 0);
                a.bcond_label(COND_NE, l);
            }
            LInst::Return(Some(v)) => {
                let off = slot_off(*v)?;
                a.ldr(0, 31, off);
                epilogue(a);
            }
            LInst::Return(None) => {
                a.movz(0, 0, 0);
                epilogue(a);
            }
            LInst::Nop => a.emit(nop(), "nop"),
            other => {
                let what = match other {
                    LInst::ArrNew { .. } | LInst::ArrLit { .. } | LInst::ArrGet { .. } | LInst::ArrSet { .. } => "动态数组操作",
                    LInst::ArrLen { .. } | LInst::ArrPush { .. } | LInst::ArrPop { .. } | LInst::ArrClone { .. } => "动态数组操作",
                    LInst::StrClone { .. } | LInst::StrLen { .. } | LInst::StrByte { .. } | LInst::StrSlice { .. } => "字符串方法",
                    LInst::StructNew { .. } | LInst::FieldGet { .. } | LInst::FieldSet { .. } => "结构体操作",
                    _ => "该指令",
                };
                return Err(fail(what));
            }
        }
    }
    if !matches!(f.insts.last(), Some(LInst::Return(_))) {
        a.movz(0, 0, 0);
        epilogue(a);
    }
    Ok(())
}