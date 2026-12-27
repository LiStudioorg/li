//! x86-64 原生后端（目标 `x86_64-unknown-linux-gnu`）—— M2 施工段
//!
//! 设计：
//!   1. 自研 x86-64 机器码编码器（不依赖任何汇编器/LLVM），直接从 LIR 生成代码；
//!   2. 自研 ELF64 可重定位对象（ET_REL）写出器：`.text`、`.rodata`、`.symtab`、`.strtab`、
//!      `.shstrtab`、`.rela.text`、`.rela.rodata`；
//!   3. 生成的程序为 **静态无 libc** 可执行文件，直接使用 Linux x86-64 系统调用：
//!        write = 1（rax=1: rdi=fd, rsi=buf, rdx=len）
//!        exit  = 60（rax=60: rdi=code）
//!   4. 调用约定遵循 System V AMD64 ABI：参数 rdi,rsi,rdx,rcx,r8,r9（本实现支持 ≤6 个参数），
//!      返回值 rax；栈保持 16 字节对齐；
//!   5. 支持子集与 AArch64/M1 原生后端对齐（i64/bool/str、函数、递归、分支、循环、
//!      整数与字符串打印、panic、exit）；超出子集给出明确中文诊断，绝不生成错误代码。
//!      M2 相对 AArch64 M1 的改进：`__panic` 消息写入 stderr(fd=2)（与虚拟机一致）。

use crate::lir::*;
use std::collections::HashMap;

// ============================ ELF 常量 ============================

pub const R_X86_64_64: u32 = 1;
pub const R_X86_64_PC32: u32 = 2;
pub const R_X86_64_PLT32: u32 = 4;
pub const R_X86_64_32: u32 = 10;
pub const R_X86_64_32S: u32 = 11;

// 寄存器编号（x86-64 编码）
const RAX: u8 = 0;
const RCX: u8 = 1;
const RDX: u8 = 2;
const RSP: u8 = 4;
const RBP: u8 = 5;
const RSI: u8 = 6;
const RDI: u8 = 7;
const R8: u8 = 8;
const R9: u8 = 9;
const R10: u8 = 10;
const R11: u8 = 11;

/// 条件码（jcc/setcc 使用的 4 位编码）
const CC_E: u8 = 0x4;  // == / ZF=1
const CC_NE: u8 = 0x5; // != / ZF=0
const CC_L: u8 = 0xC;  // <
const CC_GE: u8 = 0xD; // >=
const CC_LE: u8 = 0xE; // <=
const CC_G: u8 = 0xF;  // >

fn reg_name(r: u8) -> &'static str {
    match r {
        0 => "rax", 1 => "rcx", 2 => "rdx", 3 => "rbx", 4 => "rsp",
        5 => "rbp", 6 => "rsi", 7 => "rdi", 8 => "r8", 9 => "r9",
        10 => "r10", 11 => "r11", 12 => "r12", 13 => "r13", 14 => "r14", _ => "r15",
    }
}

fn cc_name(cc: u8) -> &'static str {
    match cc {
        CC_E => "e", CC_NE => "ne", CC_L => "l", CC_GE => "ge", CC_LE => "le", _ => "g",
    }
}

/// REX 前缀：W=64 位操作数；reg=ModRM.reg 扩展位；index=SIB.index（本后端不使用）；base=ModRM.rm 扩展位
fn rex(w: bool, reg: u8, index: u8, base: u8) -> u8 {
    0x40 | ((w as u8) << 3) | (((reg >> 3) & 1) << 2) | (((index >> 3) & 1) << 1) | ((base >> 3) & 1)
}

fn put_i32(out: &mut Vec<u8>, v: i32) {
    out.extend_from_slice(&v.to_le_bytes());
}

#[derive(Clone, Debug)]
struct TextReloc {
    offset: usize, // 在 .text 内的偏移（写入 4/8 字节重定位字段的位置）
    sym: String,
    rtype: u32,
    addend: i64,
}

#[derive(Clone, Debug)]
struct LocalSym {
    name: String,
    section: u16, // 1 = .text, 2 = .rodata
    value: u64,
    size: u64,
}

#[derive(Clone, Debug)]
struct FuncSym {
    name: String,
    offset: usize,
}

/// x86-64 汇编器 + ELF64 对象写出器
struct Assembler {
    text: Vec<u8>,
    log: Vec<String>,
    rodata: Vec<u8>,
    /// 已定义全局函数（顺序即符号表中的全局顺序）
    funcs: Vec<FuncSym>,
    func_names: HashMap<String, usize>,
    /// 节内局部符号（字符串字节数据与描述符）
    locals: Vec<LocalSym>,
    rel_text: Vec<TextReloc>,
    rel_ro: Vec<TextReloc>,
    /// 指令内部标签（跳转目标）与回填表
    labels: HashMap<u32, usize>,
    label_seq: u32,
    fixups: Vec<(usize, u32)>, // (rel32 字段在 .text 内的偏移, 标签编号)
    /// 字符串池：内容 → (字节标签, 描述符标签)
    str_map: HashMap<String, (String, String)>,
    str_count: usize,
}

impl Assembler {
    fn new() -> Assembler {
        Assembler {
            text: Vec::new(),
            log: Vec::new(),
            rodata: Vec::new(),
            funcs: Vec::new(),
            func_names: HashMap::new(),
            locals: Vec::new(),
            rel_text: Vec::new(),
            rel_ro: Vec::new(),
            labels: HashMap::new(),
            label_seq: 0,
            fixups: Vec::new(),
            str_map: HashMap::new(),
            str_count: 0,
        }
    }

    fn raw(&mut self, bytes: &[u8]) {
        self.text.extend_from_slice(bytes);
    }

    fn emit(&mut self, bytes: &[u8], note: &str) {
        let off = self.text.len();
        self.text.extend_from_slice(bytes);
        self.log.push(format!("  {:04X}: {}", off, note));
    }

    fn new_label(&mut self) -> u32 {
        let id = self.label_seq;
        self.label_seq += 1;
        id
    }

    fn bind_label(&mut self, id: u32) {
        self.labels.insert(id, self.text.len());
        self.log.push(format!("  {:04X}: .L{}:", self.text.len(), id));
    }

    fn define_func(&mut self, name: &str) -> Result<(), String> {
        if self.func_names.contains_key(name) {
            return Err(format!("x86-64 后端错误：函数 `{}` 重复定义", name));
        }
        let off = self.text.len();
        if off > u32::MAX as usize {
            return Err("x86-64 后端错误：代码段过大".into());
        }
        self.func_names.insert(name.to_string(), self.funcs.len());
        self.funcs.push(FuncSym { name: name.to_string(), offset: off });
        self.log.push(format!("\n; ---- 函数 {}（偏移 0x{:X}） ----", name, off));
        Ok(())
    }

    // ---------- 整数/数据传送指令 ----------

    fn mov_imm64(&mut self, rd: u8, val: i64) {
        let mut b = vec![rex(true, 0, 0, rd), 0xB8 + (rd & 7)];
        b.extend_from_slice(&(val as u64).to_le_bytes());
        self.emit(&b, &format!("movabs {}, {} (0x{:X})", reg_name(rd), val, val as u64));
    }

    /// mov r32, imm32（写 32 位寄存器会自动零扩展到 64 位）
    fn mov_imm32(&mut self, rd: u8, val: u32) {
        let mut b = Vec::new();
        if rd >= 8 {
            b.push(0x41);
        }
        b.push(0xB8 + (rd & 7));
        b.extend_from_slice(&val.to_le_bytes());
        self.emit(&b, &format!("mov {}, {}", reg_name(rd), val));
    }

    /// mov dst, src（64 位）
    fn mov_rr(&mut self, dst: u8, src: u8) {
        self.emit(
            &[rex(true, src, 0, dst), 0x89, 0xC0 | ((src & 7) << 3) | (dst & 7)],
            &format!("mov {}, {}", reg_name(dst), reg_name(src)),
        );
    }

    /// mov dst, [base + disp32]（base 不能为 rsp/r12）
    fn mov_load(&mut self, dst: u8, base: u8, disp: i32) {
        let mut b = vec![rex(true, dst, 0, base), 0x8B, 0x80 | ((dst & 7) << 3) | (base & 7)];
        put_i32(&mut b, disp);
        self.emit(&b, &format!("mov {}, [{} {} {}]", reg_name(dst), reg_name(base), if disp < 0 { "-" } else { "+" }, disp.abs()));
    }

    /// mov [base + disp32], src（base 不能为 rsp/r12）
    fn mov_store(&mut self, base: u8, disp: i32, src: u8) {
        let mut b = vec![rex(true, src, 0, base), 0x89, 0x80 | ((src & 7) << 3) | (base & 7)];
        put_i32(&mut b, disp);
        self.emit(&b, &format!("mov [{} {} {}], {}", reg_name(base), if disp < 0 { "-" } else { "+" }, disp.abs(), reg_name(src)));
    }

    /// mov byte [base], src8（无位移；base 低 3 位不能是 4/5）
    fn mov_byte_store0(&mut self, base: u8, src: u8) {
        self.emit(
            &[rex(false, src, 0, base), 0x88, ((src & 7) << 3) | (base & 7)],
            &format!("mov byte [{}], {}", reg_name(base), reg_name(src)),
        );
    }

    /// lea rd, [rip + disp32]，disp32 由重定位填入符号地址（PC32, addend=-4）
    fn lea_rip_sym(&mut self, rd: u8, sym: &str) {
        self.emit(&[rex(true, rd, 0, 0), 0x8D, ((rd & 7) << 3) | 5], &format!("lea {}, [rip + {}]", reg_name(rd), sym));
        let disp_off = self.text.len();
        self.raw(&[0, 0, 0, 0]);
        self.rel_text.push(TextReloc { offset: disp_off, sym: sym.to_string(), rtype: R_X86_64_PC32, addend: -4 });
    }

    // ---------- 算术/逻辑 ----------

    fn alu_rr(&mut self, opcode: u8, dst: u8, src: u8, note: &str) {
        // op dst, src：ModRM.reg = src，ModRM.rm = dst
        self.emit(
            &[rex(true, src, 0, dst), opcode, 0xC0 | ((src & 7) << 3) | (dst & 7)],
            &format!("{} {}, {}", note, reg_name(dst), reg_name(src)),
        );
    }

    fn add_rr(&mut self, dst: u8, src: u8) { self.alu_rr(0x01, dst, src, "add"); }
    fn sub_rr(&mut self, dst: u8, src: u8) { self.alu_rr(0x29, dst, src, "sub"); }
    fn and_rr(&mut self, dst: u8, src: u8) { self.alu_rr(0x21, dst, src, "and"); }
    fn or_rr(&mut self, dst: u8, src: u8) { self.alu_rr(0x09, dst, src, "or"); }
    fn xor_rr(&mut self, dst: u8, src: u8) { self.alu_rr(0x31, dst, src, "xor"); }
    fn cmp_rr(&mut self, a: u8, b: u8) { self.alu_rr(0x39, a, b, "cmp"); }
    fn test_rr(&mut self, a: u8, b: u8) { self.alu_rr(0x85, a, b, "test"); }

    fn imul_rr(&mut self, dst: u8, src: u8) {
        self.emit(
            &[rex(true, dst, 0, src), 0x0F, 0xAF, 0xC0 | ((dst & 7) << 3) | (src & 7)],
            &format!("imul {}, {}", reg_name(dst), reg_name(src)),
        );
    }

    fn idiv_r(&mut self, rm: u8) {
        self.emit(&[rex(true, 0, 0, rm), 0xF7, 0xF8 | (rm & 7)], &format!("idiv {}", reg_name(rm)));
    }

    fn div_r(&mut self, rm: u8) {
        self.emit(&[rex(true, 0, 0, rm), 0xF7, 0xF0 | (rm & 7)], &format!("div {}", reg_name(rm)));
    }

    fn neg_r(&mut self, rm: u8) {
        self.emit(&[rex(true, 0, 0, rm), 0xF7, 0xD8 | (rm & 7)], &format!("neg {}", reg_name(rm)));
    }

    fn cqo(&mut self) {
        self.emit(&[0x48, 0x99], "cqo");
    }

    fn shl_cl(&mut self, rm: u8) {
        self.emit(&[rex(true, 0, 0, rm), 0xD3, 0xE0 | (rm & 7)], &format!("shl {}, cl", reg_name(rm)));
    }

    fn sar_cl(&mut self, rm: u8) {
        self.emit(&[rex(true, 0, 0, rm), 0xD3, 0xF8 | (rm & 7)], &format!("sar {}, cl", reg_name(rm)));
    }

    /// add rd, imm32（符号扩展）
    fn add_imm32(&mut self, rd: u8, imm: i32) {
        let mut b = vec![rex(true, 0, 0, rd), 0x81, 0xC0 | (rd & 7)];
        put_i32(&mut b, imm);
        self.emit(&b, &format!("add {}, {}", reg_name(rd), imm));
    }

    /// sub rd, imm32（符号扩展）
    fn sub_imm32(&mut self, rd: u8, imm: i32) {
        let mut b = vec![rex(true, 0, 0, rd), 0x81, 0xE8 | (rd & 7)];
        put_i32(&mut b, imm);
        self.emit(&b, &format!("sub {}, {}", reg_name(rd), imm));
    }

    fn add_imm8(&mut self, rd: u8, imm: i8) {
        self.emit(
            &[rex(true, 0, 0, rd), 0x83, 0xC0 | (rd & 7), imm as u8],
            &format!("add {}, {}", reg_name(rd), imm),
        );
    }

    fn sub_imm8(&mut self, rd: u8, imm: i8) {
        self.emit(
            &[rex(true, 0, 0, rd), 0x83, 0xE8 | (rd & 7), imm as u8],
            &format!("sub {}, {}", reg_name(rd), imm),
        );
    }

    // ---------- 比较结果 / 控制流 ----------

    /// setcc al（写入 al：0 或 1）
    fn setcc_al(&mut self, cc: u8) {
        self.emit(&[0x0F, 0x90 | cc, 0xC0], &format!("set{} al", cc_name(cc)));
    }

    /// movzx rax, al（把布尔值零扩展到 64 位）
    fn movzx_rax_al(&mut self) {
        self.emit(&[0x48, 0x0F, 0xB6, 0xC0], "movzx rax, al");
    }

    fn jmp_label(&mut self, id: u32) {
        self.emit(&[0xE9], &format!("jmp .L{}", id));
        let disp_off = self.text.len();
        self.raw(&[0, 0, 0, 0]);
        self.fixups.push((disp_off, id));
    }

    fn jcc_label(&mut self, cc: u8, id: u32) {
        self.emit(&[0x0F, 0x80 | cc], &format!("j{} .L{}", cc_name(cc), id));
        let disp_off = self.text.len();
        self.raw(&[0, 0, 0, 0]);
        self.fixups.push((disp_off, id));
    }

    /// call 符号（PC 相对 rel32，重定位类型 R_X86_64_PLT32，addend=-4）
    fn call_sym(&mut self, sym: &str) {
        self.emit(&[0xE8], &format!("call {}", sym));
        let disp_off = self.text.len();
        self.raw(&[0, 0, 0, 0]);
        self.rel_text.push(TextReloc { offset: disp_off, sym: sym.to_string(), rtype: R_X86_64_PLT32, addend: -4 });
    }

    fn ret(&mut self) { self.emit(&[0xC3], "ret"); }
    fn syscall(&mut self) { self.emit(&[0x0F, 0x05], "syscall"); }
    fn push_rbp(&mut self) { self.emit(&[0x55], "push rbp"); }
    fn pop_rbp(&mut self) { self.emit(&[0x5D], "pop rbp"); }
    fn mov_rsp_rbp(&mut self) { self.emit(&[0x48, 0x89, 0xEC], "mov rsp, rbp"); }
    fn mov_rbp_rsp(&mut self) { self.emit(&[0x48, 0x89, 0xE5], "mov rbp, rsp"); }
    fn nop(&mut self) { self.emit(&[0x90], "nop"); }

    // ---------- SSE2 / 标量浮点 ----------

    fn sse_rr(&mut self, prefix: u8, opcode: u8, xmm: u8, rm: u8, note: &str) {
        // prefix 66/F2 + REX.W + 0F opcode + ModRM(xmm, rm)
        self.emit(
            &[prefix, rex(true, xmm, 0, rm), 0x0F, opcode, 0xC0 | ((xmm & 7) << 3) | (rm & 7)],
            &format!("{} xmm{}, xmm{}", note, xmm, rm),
        );
    }

    /// movq xmm, r64
    fn movq_xmm_r64(&mut self, xmm: u8, r: u8) {
        self.emit(
            &[0x66, rex(true, xmm, 0, r), 0x0F, 0x6E, 0xC0 | ((xmm & 7) << 3) | (r & 7)],
            &format!("movq xmm{}, {}", xmm, reg_name(r)),
        );
    }

    /// movq r64, xmm
    fn movq_r64_xmm(&mut self, r: u8, xmm: u8) {
        self.emit(
            &[0x66, rex(true, xmm, 0, r), 0x0F, 0x7E, 0xC0 | ((xmm & 7) << 3) | (r & 7)],
            &format!("movq {}, xmm{}", reg_name(r), xmm),
        );
    }

    fn addsd(&mut self, a: u8, b: u8) { self.sse_rr(0xF2, 0x58, a, b, "addsd"); }
    fn subsd(&mut self, a: u8, b: u8) { self.sse_rr(0xF2, 0x5C, a, b, "subsd"); }
    fn mulsd(&mut self, a: u8, b: u8) { self.sse_rr(0xF2, 0x59, a, b, "mulsd"); }
    fn divsd(&mut self, a: u8, b: u8) { self.sse_rr(0xF2, 0x5E, a, b, "divsd"); }
    fn ucomisd(&mut self, a: u8, b: u8) { self.sse_rr(0x66, 0x2E, a, b, "ucomisd"); }

    /// cvtsi2sd xmm, r64
    fn cvtsi2sd(&mut self, xmm: u8, r: u8) {
        self.emit(
            &[0xF2, rex(true, xmm, 0, r), 0x0F, 0x2A, 0xC0 | ((xmm & 7) << 3) | (r & 7)],
            &format!("cvtsi2sd xmm{}, {}", xmm, reg_name(r)),
        );
    }

    /// cvttsd2si r64, xmm
    fn cvttsd2si(&mut self, r: u8, xmm: u8) {
        self.emit(
            &[0xF2, rex(true, r, 0, xmm), 0x0F, 0x2C, 0xC0 | ((r & 7) << 3) | (xmm & 7)],
            &format!("cvttsd2si {}, xmm{}", reg_name(r), xmm),
        );
    }

    // ---------- 字符串池（.rodata） ----------

    /// 把字符串放入 .rodata：返回 16 字节描述符 `{ u64 长度, u64 数据指针 }` 的符号名
    fn add_string(&mut self, s: &str) -> String {
        if let Some((_, d)) = self.str_map.get(s) {
            return d.clone();
        }
        let idx = self.str_count;
        self.str_count += 1;
        let bname = format!("Lsb_{}", idx);
        let boff = self.rodata.len();
        self.rodata.extend_from_slice(s.as_bytes());
        self.locals.push(LocalSym { name: bname.clone(), section: 2, value: boff as u64, size: s.len() as u64 });
        // 描述符 8 字节对齐
        while self.rodata.len() % 8 != 0 {
            self.rodata.push(0);
        }
        let dname = format!("Lsd_{}", idx);
        let doff = self.rodata.len();
        self.rodata.extend_from_slice(&(s.len() as u64).to_le_bytes());
        let ptr_off = self.rodata.len();
        self.rodata.extend_from_slice(&0u64.to_le_bytes());
        self.rel_ro.push(TextReloc { offset: ptr_off, sym: bname, rtype: R_X86_64_64, addend: 0 });
        self.locals.push(LocalSym { name: dname.clone(), section: 2, value: doff as u64, size: 16 });
        self.str_map.insert(s.to_string(), (format!("Lsb_{}", idx), dname.clone()));
        dname
    }

    // ---------- 标签回填与对象写出 ----------

    fn resolve_fixups(&mut self) -> Result<(), String> {
        let fixups = std::mem::take(&mut self.fixups);
        for (disp_off, id) in fixups {
            let target = *self
                .labels
                .get(&id)
                .ok_or_else(|| format!("x86-64 后端错误：跳转目标 .L{} 未绑定", id))?;
            let rel = target as i64 - (disp_off as i64 + 4);
            if rel < i32::MIN as i64 || rel > i32::MAX as i64 {
                return Err("x86-64 后端错误：跳转距离超出 rel32 范围".into());
            }
            self.text[disp_off..disp_off + 4].copy_from_slice(&(rel as i32).to_le_bytes());
        }
        Ok(())
    }

    /// 写出 ELF64 可重定位对象（ET_REL，machine=EM_X86_64）：
    /// 节：NULL, .text, .rodata, .symtab, .strtab, .shstrtab, .rela.text, .rela.rodata
    fn finish_object(&mut self) -> Result<Vec<u8>, String> {
        self.resolve_fixups()?;
        if self.rel_text.iter().any(|r| r.offset + 4 > self.text.len())
            || self.rel_ro.iter().any(|r| r.offset + 8 > self.rodata.len())
        {
            return Err("x86-64 对象生成错误：重定位偏移越界".into());
        }
        // ---- 字符串表与符号表 ----
        let mut strtab: Vec<u8> = vec![0];
        let mut name_off: HashMap<String, u32> = HashMap::new();
        let mut intern = |strtab: &mut Vec<u8>, name: &str| -> u32 {
            if let Some(&o) = name_off.get(name) {
                return o;
            }
            let o = strtab.len() as u32;
            strtab.extend_from_slice(name.as_bytes());
            strtab.push(0);
            name_off.insert(name.to_string(), o);
            o
        };
        struct Sym {
            name_off: u32,
            info: u8,
            shndx: u16,
            value: u64,
            size: u64,
        }
        let mut syms: Vec<Sym> = vec![Sym { name_off: 0, info: 0, shndx: 0, value: 0, size: 0 }];
        let mut sym_index: HashMap<String, u32> = HashMap::new();
        // 局部符号（必须位于全局符号之前）
        for l in &self.locals {
            let no = intern(&mut strtab, &l.name);
            let info = 0x01u8; // STB_LOCAL(0) | STT_OBJECT(1)
            sym_index.insert(l.name.clone(), syms.len() as u32);
            syms.push(Sym { name_off: no, info, shndx: l.section, value: l.value, size: l.size });
        }
        let first_global = syms.len() as u32;
        for f in &self.funcs {
            let no = intern(&mut strtab, &f.name);
            if sym_index.contains_key(&f.name) {
                return Err(format!("x86-64 对象生成错误：符号 `{}` 重复", f.name));
            }
            sym_index.insert(f.name.clone(), syms.len() as u32);
            syms.push(Sym { name_off: no, info: 0x12, shndx: 1, value: f.offset as u64, size: 0 });
        }
        // 未在当前对象定义的符号 → 未定义全局符号（交由链接器解析）
        let mut extern_names: Vec<String> = Vec::new();
        for r in self.rel_text.iter().chain(self.rel_ro.iter()) {
            if !sym_index.contains_key(&r.sym) && !extern_names.iter().any(|x| x == &r.sym) {
                extern_names.push(r.sym.clone());
            }
        }
        for name in extern_names {
            let no = intern(&mut strtab, &name);
            sym_index.insert(name.clone(), syms.len() as u32);
            syms.push(Sym { name_off: no, info: 0x10, shndx: 0, value: 0, size: 0 });
        }
        let mut symtab: Vec<u8> = Vec::new();
        for s in &syms {
            symtab.extend_from_slice(&s.name_off.to_le_bytes());
            symtab.push(s.info);
            symtab.push(0); // st_other
            symtab.extend_from_slice(&s.shndx.to_le_bytes());
            symtab.extend_from_slice(&s.value.to_le_bytes());
            symtab.extend_from_slice(&s.size.to_le_bytes());
        }
        let make_rela = |rels: &[TextReloc]| -> Result<Vec<u8>, String> {
            let mut out = Vec::new();
            for r in rels {
                let idx = *sym_index
                    .get(&r.sym)
                    .ok_or_else(|| format!("x86-64 对象生成错误：重定位引用了未知符号 `{}`", r.sym))?;
                out.extend_from_slice(&(r.offset as u64).to_le_bytes());
                let info = ((idx as u64) << 32) | (r.rtype as u64);
                out.extend_from_slice(&info.to_le_bytes());
                out.extend_from_slice(&r.addend.to_le_bytes());
            }
            Ok(out)
        };
        let rela_text = make_rela(&self.rel_text)?;
        let rela_ro = make_rela(&self.rel_ro)?;
        // 注意：make_rela 可能向 sym_index 插入？不会，extern 已补齐
        // ---- 节名字符串表 ----
        let shstr: Vec<u8> = b"\0.text\0.rodata\0.symtab\0.strtab\0.shstrtab\0.rela.text\0.rela.rodata\0".to_vec();
        let sh_name = |needle: &str| -> u32 {
            let pos = shstr.windows(needle.len()).position(|w| w == needle.as_bytes()).unwrap_or(0);
            pos as u32
        };
        let text_name = sh_name(".text");
        let ro_name = sh_name(".rodata");
        let sym_name = sh_name(".symtab");
        let str_name = sh_name(".strtab");
        let shstr_name = sh_name(".shstrtab");
        let rela_text_name = sh_name(".rela.text");
        let rela_ro_name = sh_name(".rela.rodata");

        // ---- 布局 ----
        let align8 = |x: usize| (x + 7) & !7usize;
        let mut off = 64usize;
        let text_off = off;
        off += self.text.len();
        off = align8(off);
        let ro_off = off;
        off += self.rodata.len();
        off = align8(off);
        let sym_off = off;
        off += symtab.len();
        let str_off = off;
        off += strtab.len();
        let shstr_off = off;
        off += shstr.len();
        off = align8(off);
        let rela_text_off = off;
        off += rela_text.len();
        off = align8(off);
        let rela_ro_off = off;
        off += rela_ro.len();
        off = align8(off);
        let shoff = off;
        let total = shoff + 8 * 64;
        let mut out: Vec<u8> = Vec::with_capacity(total);
        // ---- ELF 头（ET_REL）----
        out.extend_from_slice(&[0x7F, b'E', b'L', b'F', 2, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        out.extend_from_slice(&1u16.to_le_bytes()); // e_type = ET_REL
        out.extend_from_slice(&62u16.to_le_bytes()); // e_machine = EM_X86_64
        out.extend_from_slice(&1u32.to_le_bytes()); // e_version
        out.extend_from_slice(&0u64.to_le_bytes()); // e_entry
        out.extend_from_slice(&0u64.to_le_bytes()); // e_phoff
        out.extend_from_slice(&(shoff as u64).to_le_bytes()); // e_shoff
        out.extend_from_slice(&0u32.to_le_bytes()); // e_flags
        out.extend_from_slice(&64u16.to_le_bytes()); // e_ehsize
        out.extend_from_slice(&0u16.to_le_bytes()); // e_phentsize
        out.extend_from_slice(&0u16.to_le_bytes()); // e_phnum
        out.extend_from_slice(&64u16.to_le_bytes()); // e_shentsize
        out.extend_from_slice(&8u16.to_le_bytes()); // e_shnum
        out.extend_from_slice(&5u16.to_le_bytes()); // e_shstrndx
        assert_eq!(out.len(), 64);
        let pad_to = |out: &mut Vec<u8>, target: usize| {
            while out.len() < target {
                out.push(0);
            }
        };
        pad_to(&mut out, text_off);
        out.extend_from_slice(&self.text);
        pad_to(&mut out, ro_off);
        out.extend_from_slice(&self.rodata);
        pad_to(&mut out, sym_off);
        out.extend_from_slice(&symtab);
        pad_to(&mut out, str_off);
        out.extend_from_slice(&strtab);
        pad_to(&mut out, shstr_off);
        out.extend_from_slice(&shstr);
        pad_to(&mut out, rela_text_off);
        out.extend_from_slice(&rela_text);
        pad_to(&mut out, rela_ro_off);
        out.extend_from_slice(&rela_ro);
        pad_to(&mut out, shoff);
        // ---- 节头（8 个）----
        let mut sh = |name: u32, stype: u32, flags: u64, offset: usize, size: usize, link: u32, info: u32, align: u64, entsize: u64| {
            out.extend_from_slice(&name.to_le_bytes());
            out.extend_from_slice(&stype.to_le_bytes());
            out.extend_from_slice(&flags.to_le_bytes());
            out.extend_from_slice(&0u64.to_le_bytes()); // sh_addr
            out.extend_from_slice(&(offset as u64).to_le_bytes());
            out.extend_from_slice(&(size as u64).to_le_bytes());
            out.extend_from_slice(&link.to_le_bytes());
            out.extend_from_slice(&info.to_le_bytes());
            out.extend_from_slice(&align.to_le_bytes());
            out.extend_from_slice(&entsize.to_le_bytes());
        };
        sh(0, 0, 0, 0, 0, 0, 0, 0, 0); // 0 NULL
        sh(text_name, 1, 0x6, text_off, self.text.len(), 0, 0, 16, 0); // 1 .text
        sh(ro_name, 1, 0x2, ro_off, self.rodata.len(), 0, 0, 8, 0); // 2 .rodata
        sh(sym_name, 2, 0, sym_off, symtab.len(), 4, first_global, 8, 24); // 3 .symtab link=.strtab
        sh(str_name, 3, 0, str_off, strtab.len(), 0, 0, 1, 0); // 4 .strtab
        sh(shstr_name, 3, 0, shstr_off, shstr.len(), 0, 0, 1, 0); // 5 .shstrtab
        sh(rela_text_name, 4, 0, rela_text_off, rela_text.len(), 3, 1, 8, 24); // 6 .rela.text
        sh(rela_ro_name, 4, 0, rela_ro_off, rela_ro.len(), 3, 2, 8, 24); // 7 .rela.rodata
        assert_eq!(out.len(), total);
        Ok(out)
    }
}

// ============================ 代码生成 ============================

/// 把语义检查后的程序编译为 x86-64 汇编清单文本与 ELF64 对象文件。
/// 返回 (汇编清单文本, 对象文件字节)。
pub fn compile_program(prog: &CheckedProgram) -> Result<(String, Vec<u8>), String> {
    // 统一能力表前置检查（M2 §8.1.5）：不支持的能力由 object::unsupported_for 统一给出中文诊断
    let unsupported = crate::object::unsupported_for(prog, "x86_64-unknown-linux-gnu");
    if !unsupported.is_empty() {
        let detail = unsupported.join("；");
        return Err(format!("原生后端 M2 子集暂不支持 {}（目标 x86_64-unknown-linux-gnu，能力表见 `li caps`）", detail));
    }
    let entry = prog.entry.clone().ok_or_else(|| "x86-64 后端需要入口函数 main".to_string())?;
    let mut a = Assembler::new();

    // 入口桩：调用 main，把返回值作为退出码执行 exit 系统调用（rax=60, rdi=code）
    a.define_func("__li_entry")?;
    a.call_sym(&entry);
    a.mov_rr(RDI, RAX);
    a.mov_imm32(RAX, 60);
    a.syscall();

    // 运行时辅助：有符号 i64 十进制打印
    emit_print_i64_helper(&mut a)?;

    for f in &prog.funcs {
        if f.is_test {
            continue;
        }
        compile_function(&mut a, f)?;
    }
    let asm_text = log_text(&a, &entry);
    let obj = a.finish_object()?;
    Ok((asm_text, obj))
}

fn log_text(a: &Assembler, entry: &str) -> String {
    let mut s = String::new();
    s.push_str("// li 自研 x86-64 汇编清单（M2 原生后端 · 目标 x86_64-unknown-linux-gnu）\n");
    s.push_str(&format!("// 入口符号：__li_entry → call {}\n", entry));
    s.push_str("// 调用约定：System V AMD64；系统调用：write=1、exit=60；__rodata 描述符 = { len: u64, ptr: u64 }\n\n");
    for l in &a.log {
        s.push_str(l);
        s.push('\n');
    }
    s
}

/// 运行时辅助 `__li_rt_print_i64`：输入 rdi = 有符号 64 位整数；
/// 在栈上 32 字节缓冲区从尾部向前填十进制数位（无符号除法 div），最后 write(1, buf, len)。
/// 使用寄存器：rax/rcx/rdx/rsi/rdi/r8/r9/r10/r11（均为调用者保存寄存器）。
fn emit_print_i64_helper(a: &mut Assembler) -> Result<(), String> {
    a.define_func("__li_rt_print_i64")?;
    a.push_rbp();
    a.mov_rbp_rsp();
    a.sub_imm8(RSP, 48); // 栈保持 16 字节对齐；[rsp..rsp+32] 为数字缓冲区
    a.mov_rr(RAX, RDI); // rax = 数值
    a.mov_imm32(R9, 0); // r9 = 负号标志
    a.test_rr(RAX, RAX);
    let l_nonneg = a.new_label();
    a.jcc_label(CC_GE, l_nonneg);
    a.mov_imm32(R9, 1);
    a.neg_r(RAX); // 对 i64::MIN 取反仍得到其无符号幅值（0x8000...）
    a.bind_label(l_nonneg);
    a.mov_rr(R10, RSP);
    a.add_imm32(R10, 32); // r10 = 写指针（缓冲区末尾）
    a.mov_imm32(R11, 10); // 除数 10
    let l_loop = a.new_label();
    a.bind_label(l_loop);
    a.xor_rr(RDX, RDX);
    a.div_r(R11);
    a.add_imm8(RDX, 48); // 余数 + '0'（仅低字节有效）
    a.sub_imm8(R10, 1);
    a.mov_byte_store0(R10, RDX);
    a.test_rr(RAX, RAX);
    a.jcc_label(CC_NE, l_loop);
    let l_nosign = a.new_label();
    a.test_rr(R9, R9);
    a.jcc_label(CC_E, l_nosign);
    a.sub_imm8(R10, 1);
    a.mov_imm32(RDX, 45); // '-'
    a.mov_byte_store0(R10, RDX);
    a.bind_label(l_nosign);
    // rdx = len = (rsp + 32) - r10；rsi = r10；write(1, rsi, rdx)
    a.mov_rr(R8, RSP);
    a.add_imm32(R8, 32);
    a.sub_rr(R8, R10);
    a.mov_rr(RSI, R10);
    a.mov_rr(RDX, R8);
    a.mov_imm32(RDI, 1);
    a.mov_imm32(RAX, 1);
    a.syscall();
    a.mov_rsp_rbp();
    a.pop_rbp();
    a.ret();
    Ok(())
}

/// 栈槽偏移：vreg i 位于 [rbp - 8*(i+1)]（负偏移）
fn slot_off(v: VReg) -> i32 {
    -(8 * (v as i32 + 1))
}

/// 把 16 字节字符串描述符写入 stdout（fd=1）或 stderr（fd=2）
fn emit_write_desc(a: &mut Assembler, desc_sym: &str, fd: u32) {
    a.lea_rip_sym(R10, desc_sym);
    a.mov_load(RDX, R10, 0);  // len
    a.mov_load(RSI, R10, 8);  // ptr
    a.mov_imm32(RDI, fd);
    a.mov_imm32(RAX, 1);
    a.syscall();
}

fn compile_function(a: &mut Assembler, f: &LirFunc) -> Result<(), String> {
    let fail = |what: &str| format!("原生后端 M2 子集暂不支持 {}（函数 {}）", what, f.sym);
    if f.params.len() > 6 {
        return Err(fail("超过 6 个参数的函数（System V 仅前 6 个整数参数走寄存器）"));
    }
    a.define_func(&f.sym)?;
    // 序言：push rbp; mov rbp, rsp; sub rsp, frame（frame 为 16 的倍数）
    a.push_rbp();
    a.mov_rbp_rsp();
    let frame = ((f.vreg_count as usize * 8 + 15) / 16 * 16) as i32;
    if frame > 0 {
        if frame > 1_000_000 {
            return Err(fail("栈帧大于 1MB"));
        }
        a.sub_imm32(RSP, frame);
    }
    // System V 整数参数寄存器（本后端最多 6 个参数）
    const ARG_REGS: [u8; 6] = [RDI, RSI, RDX, RCX, R8, R9];
    for i in 0..f.params.len() {
        a.mov_store(RBP, slot_off(i as u32), ARG_REGS[i]);
    }

    let mut labels: HashMap<u32, u32> = HashMap::new();
    let get_label = |a: &mut Assembler, labels: &mut HashMap<u32, u32>, id: u32| -> u32 {
        *labels.entry(id).or_insert_with(|| a.new_label())
    };

    for inst in &f.insts {
        match inst {
            LInst::Const { dst, val } => {
                let d = slot_off(*dst);
                match val {
                    ConstVal::I64(v) => {
                        a.mov_imm64(RAX, *v);
                        a.mov_store(RBP, d, RAX);
                    }
                    ConstVal::Bool(b) => {
                        a.mov_imm32(RAX, if *b { 1 } else { 0 });
                        a.mov_store(RBP, d, RAX);
                    }
                    ConstVal::Unit => {
                        a.mov_imm32(RAX, 0);
                        a.mov_store(RBP, d, RAX);
                    }
                    ConstVal::Str(s) => {
                        let sym = a.add_string(s);
                        a.lea_rip_sym(RAX, &sym);
                        a.mov_store(RBP, d, RAX);
                    }
                    ConstVal::F64(v) => {
                        a.mov_imm64(RAX, v.to_bits() as i64);
                        a.mov_store(RBP, d, RAX);
                    }
                }
            }
            LInst::Copy { dst, src } => {
                a.mov_load(RAX, RBP, slot_off(*src));
                a.mov_store(RBP, slot_off(*dst), RAX);
            }
            LInst::Bin { op, dst, a: va, b: vb } => {
                let d = slot_off(*dst);
                a.mov_load(RAX, RBP, slot_off(*va));
                a.mov_load(RCX, RBP, slot_off(*vb));
                match op {
                    LBinOp::AddI => a.add_rr(RAX, RCX),
                    LBinOp::SubI => a.sub_rr(RAX, RCX),
                    LBinOp::MulI => a.imul_rr(RAX, RCX),
                    LBinOp::DivI => {
                        a.cqo();
                        a.idiv_r(RCX);
                    }
                    LBinOp::RemI => {
                        a.cqo();
                        a.idiv_r(RCX);
                        a.mov_rr(RAX, RDX);
                    }
                    LBinOp::BitAnd => a.and_rr(RAX, RCX),
                    LBinOp::BitOr => a.or_rr(RAX, RCX),
                    LBinOp::BitXor => a.xor_rr(RAX, RCX),
                    LBinOp::Shl => a.shl_cl(RAX),
                    LBinOp::Shr => a.sar_cl(RAX),
                    LBinOp::EqI | LBinOp::EqBool => {
                        a.cmp_rr(RAX, RCX);
                        a.setcc_al(CC_E);
                        a.movzx_rax_al();
                    }
                    LBinOp::NeI | LBinOp::NeBool => {
                        a.cmp_rr(RAX, RCX);
                        a.setcc_al(CC_NE);
                        a.movzx_rax_al();
                    }
                    LBinOp::LtI => { a.cmp_rr(RAX, RCX); a.setcc_al(CC_L); a.movzx_rax_al(); }
                    LBinOp::LeI => { a.cmp_rr(RAX, RCX); a.setcc_al(CC_LE); a.movzx_rax_al(); }
                    LBinOp::GtI => { a.cmp_rr(RAX, RCX); a.setcc_al(CC_G); a.movzx_rax_al(); }
                    LBinOp::GeI => { a.cmp_rr(RAX, RCX); a.setcc_al(CC_GE); a.movzx_rax_al(); }
                    LBinOp::AndBool => a.and_rr(RAX, RCX),
                    LBinOp::OrBool => a.or_rr(RAX, RCX),
                    LBinOp::AddF | LBinOp::SubF | LBinOp::MulF | LBinOp::DivF => {
                        a.movq_xmm_r64(0, RAX);
                        a.movq_xmm_r64(1, RCX);
                        match op {
                            LBinOp::AddF => a.addsd(0, 1),
                            LBinOp::SubF => a.subsd(0, 1),
                            LBinOp::MulF => a.mulsd(0, 1),
                            _ => a.divsd(0, 1),
                        }
                        a.movq_r64_xmm(RAX, 0);
                    }
                    LBinOp::EqF | LBinOp::NeF | LBinOp::LtF | LBinOp::LeF | LBinOp::GtF | LBinOp::GeF => {
                        a.movq_xmm_r64(0, RAX);
                        a.movq_xmm_r64(1, RCX);
                        a.ucomisd(0, 1);
                        match op {
                            LBinOp::EqF => {
                                // ZF=1 且 PF=0（排除 NaN）
                                a.setcc_al(CC_E);
                                a.emit(&[0x0F, 0x9B, 0xC1], "setnp cl"); // setnp cl
                                a.emit(&[0x20, 0xC8], "and al, cl");
                            }
                            LBinOp::NeF => {
                                a.setcc_al(CC_NE);
                                a.emit(&[0x0F, 0x9A, 0xC1], "setp cl"); // setp cl
                                a.emit(&[0x08, 0xC8], "or al, cl");
                            }
                            LBinOp::LtF => a.setcc_al(0x2), // setb
                            LBinOp::LeF => a.setcc_al(0x6), // setbe
                            LBinOp::GtF => a.setcc_al(0x7), // seta
                            _ => a.setcc_al(0x3), // setae
                        }
                        a.movzx_rax_al();
                    }
                    other => return Err(fail(&format!("二元运算 {:?}", other))),
                }
                a.mov_store(RBP, d, RAX);
            }
            LInst::Un { op, dst, a: va } => {
                let d = slot_off(*dst);
                a.mov_load(RAX, RBP, slot_off(*va));
                match op {
                    LUnOp::NegI => a.neg_r(RAX),
                    LUnOp::NotBool => {
                        a.test_rr(RAX, RAX);
                        a.setcc_al(CC_E);
                        a.movzx_rax_al();
                    }
                    LUnOp::NegF => {
                        a.mov_imm64(RCX, 0x8000_0000_0000_0000u64 as i64);
                        a.xor_rr(RAX, RCX);
                    }
                }
                a.mov_store(RBP, d, RAX);
            }
            LInst::Cast { dst, src, to_f64 } => {
                a.mov_load(RAX, RBP, slot_off(*src));
                if *to_f64 {
                    a.cvtsi2sd(0, RAX);
                    a.movq_r64_xmm(RAX, 0);
                } else {
                    a.movq_xmm_r64(0, RAX);
                    a.cvttsd2si(RAX, 0);
                }
                a.mov_store(RBP, slot_off(*dst), RAX);
            }
            LInst::Call { dst, func, args, .. } => {
                if args.len() > 6 {
                    return Err(fail("超过 6 个参数的函数调用"));
                }
                const ARG_REGS: [u8; 6] = [RDI, RSI, RDX, RCX, R8, R9];
                for (i, arg) in args.iter().enumerate() {
                    a.mov_load(ARG_REGS[i], RBP, slot_off(*arg));
                }
                a.call_sym(func);
                if let Some(d) = dst {
                    a.mov_store(RBP, slot_off(*d), RAX);
                }
            }
            LInst::Builtin { dst, name, args, .. } => {
                match name.as_str() {
                    "__print" | "__println" | "__panic" => {
                        if args.len() != 1 {
                            return Err(fail("内建原语参数个数"));
                        }
                        let off = slot_off(args[0]);
                        let fd = if name == "__panic" { 2 } else { 1 };
                        a.mov_load(R10, RBP, off);
                        a.mov_load(RDX, R10, 0);
                        a.mov_load(RSI, R10, 8);
                        a.mov_imm32(RDI, fd);
                        a.mov_imm32(RAX, 1);
                        a.syscall();
                        if name == "__println" || name == "__panic" {
                            let nl = a.add_string("\n");
                            emit_write_desc(a, &nl, fd);
                        }
                        if name == "__panic" {
                            a.mov_imm32(RDI, 101);
                            a.mov_imm32(RAX, 60);
                            a.syscall();
                        }
                        if let Some(d) = dst {
                            a.mov_imm32(RAX, 0);
                            a.mov_store(RBP, slot_off(*d), RAX);
                        }
                    }
                    "__print_i64" | "__println_i64" => {
                        if args.len() != 1 {
                            return Err(fail("内建原语参数个数"));
                        }
                        a.mov_load(RDI, RBP, slot_off(args[0]));
                        a.call_sym("__li_rt_print_i64");
                        if name == "__println_i64" {
                            let nl = a.add_string("\n");
                            emit_write_desc(a, &nl, 1);
                        }
                        if let Some(d) = dst {
                            a.mov_imm32(RAX, 0);
                            a.mov_store(RBP, slot_off(*d), RAX);
                        }
                    }
                    "__sys_exit" => {
                        if args.len() != 1 {
                            return Err(fail("内建原语参数个数"));
                        }
                        a.mov_load(RDI, RBP, slot_off(args[0]));
                        a.mov_imm32(RAX, 60);
                        a.syscall();
                        if let Some(d) = dst {
                            a.mov_imm32(RAX, 0);
                            a.mov_store(RBP, slot_off(*d), RAX);
                        }
                    }
                    other => return Err(fail(&format!("内建原语 `{}`", other))),
                }
            }
            LInst::Label(id) => {
                let l = get_label(a, &mut labels, *id);
                a.bind_label(l);
            }
            LInst::Jump(id) => {
                let l = get_label(a, &mut labels, *id);
                a.jmp_label(l);
            }
            LInst::JumpIfFalse { cond, target } => {
                let l = get_label(a, &mut labels, *target);
                a.mov_load(RAX, RBP, slot_off(*cond));
                a.test_rr(RAX, RAX);
                a.jcc_label(CC_E, l);
            }
            LInst::JumpIfTrue { cond, target } => {
                let l = get_label(a, &mut labels, *target);
                a.mov_load(RAX, RBP, slot_off(*cond));
                a.test_rr(RAX, RAX);
                a.jcc_label(CC_NE, l);
            }
            LInst::Return(Some(v)) => {
                a.mov_load(RAX, RBP, slot_off(*v));
                a.mov_rsp_rbp();
                a.pop_rbp();
                a.ret();
            }
            LInst::Return(None) => {
                a.mov_imm32(RAX, 0);
                a.mov_rsp_rbp();
                a.pop_rbp();
                a.ret();
            }
            LInst::Nop => a.nop(),
            other => {
                let what = match other {
                    LInst::ArrNew { .. } => "数组构造",
                    LInst::ArrLit { .. } => "数组字面量",
                    LInst::ArrGet { .. } => "数组下标读取",
                    LInst::ArrSet { .. } => "数组下标写入",
                    LInst::ArrLen { .. } => "数组长度",
                    LInst::ArrPush { .. } => "数组 push",
                    LInst::ArrPop { .. } => "数组 pop",
                    LInst::ArrClone { .. } => "数组克隆",
                    LInst::StrClone { .. } => "字符串克隆",
                    LInst::StrLen { .. } => "字符串长度",
                    LInst::StrByte { .. } => "字符串字节访问",
                    LInst::StrSlice { .. } => "字符串切片",
                    LInst::StructNew { .. } => "结构体构造",
                    LInst::FieldGet { .. } => "结构体字段读取",
                    LInst::FieldSet { .. } => "结构体字段写入",
                    _ => "该指令",
                };
                return Err(fail(what));
            }
        }
    }
    Ok(())
}
