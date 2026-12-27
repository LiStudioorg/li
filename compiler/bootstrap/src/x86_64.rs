//! x86-64 原生后端（目标 `x86_64-unknown-linux-gnu`）—— M2 施工段 | EN: x86-64 native backend (target `x86_64-unknown-linux-gnu`) — M2 milestone
//!
//! 设计： | EN: Design:
//!   1. 自研 x86-64 机器码编码器（不依赖任何汇编器/LLVM），直接从 LIR 生成代码； | EN: 1. In-house x86-64 machine-code encoder (no assembler/LLVM), generating code directly from LIR;
//!   2. 自研 ELF64 可重定位对象（ET_REL）写出器：`.text`、`.rodata`、`.symtab`、`.strtab`、 | EN: 2. In-house ELF64 relocatable object (ET_REL) writer: `.text`, `.rodata`, `.symtab`, `.strtab`,
//!      `.shstrtab`、`.rela.text`、`.rela.rodata`；
//!   3. 生成的程序为 **静态无 libc** 可执行文件，直接使用 Linux x86-64 系统调用： | EN: 3. Generated programs are **static, libc-free** executables using Linux x86-64 syscalls directly:
//!        write = 1（rax=1: rdi=fd, rsi=buf, rdx=len）
//!        exit  = 60（rax=60: rdi=code）
//!   4. 调用约定遵循 System V AMD64 ABI：参数 rdi,rsi,rdx,rcx,r8,r9（本实现支持 ≤6 个参数）， | EN: 4. Calling convention follows System V AMD64 ABI: args in rdi,rsi,rdx,rcx,r8,r9; later args go on the stack,
//!      返回值 rax；栈保持 16 字节对齐； | EN: Return value in rax; stack stays 16-byte aligned;
//!   5. 支持子集与 AArch64/M1 原生后端对齐（i64/bool/str、函数、递归、分支、循环、 | EN: 5. Supported subset aligns with the AArch64/M1 native backend (i64/bool/str, functions, recursion, branches, loops,
//!      整数与字符串打印、panic、exit）；超出子集给出明确中文诊断，绝不生成错误代码。 | EN: Integer and string printing, panic, exit); outside the subset emit clear Chinese diagnostics and never generate wrong code.
//!      M2 相对 AArch64 M1 的改进：`__panic` 消息统一写入 stderr(fd=2)。 | EN: M2 improvement over AArch64 M1: `__panic` message is consistently written to stderr(fd=2).

use crate::lir::*;
use std::collections::HashMap;

// ============================ ELF 常量 ============================ | EN: ELF constants

pub const R_X86_64_64: u32 = 1;
pub const R_X86_64_PC32: u32 = 2;
pub const R_X86_64_PLT32: u32 = 4;
pub const R_X86_64_32: u32 = 10;
pub const R_X86_64_32S: u32 = 11;

// 寄存器编号（x86-64 编码） | EN: Register number (x86-64 encoding)
const RAX: u8 = 0;
const RCX: u8 = 1;
const RBX: u8 = 3;
const RDX: u8 = 2;
const RSP: u8 = 4;
const RBP: u8 = 5;
const RSI: u8 = 6;
const RDI: u8 = 7;
const R8: u8 = 8;
const R9: u8 = 9;
const R10: u8 = 10;
const R11: u8 = 11;
const R12: u8 = 12;
const R13: u8 = 13;
const R14: u8 = 14;
const R15: u8 = 15;

/// 条件码（jcc/setcc 使用的 4 位编码） | EN: Condition codes (4-bit encodings used by jcc/setcc)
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

/// REX 前缀：W=64 位操作数；reg=ModRM.reg 扩展位；index=SIB.index（本后端不使用）；base=ModRM.rm 扩展位 | EN: REX prefix: W=64-bit operand; reg=ModRM.reg extension; index=SIB.index (unused); base=ModRM.rm extension
fn rex(w: bool, reg: u8, index: u8, base: u8) -> u8 {
    0x40 | ((w as u8) << 3) | (((reg >> 3) & 1) << 2) | (((index >> 3) & 1) << 1) | ((base >> 3) & 1)
}

fn put_i32(out: &mut Vec<u8>, v: i32) {
    out.extend_from_slice(&v.to_le_bytes());
}

#[derive(Clone, Debug)]
struct TextReloc {
    offset: usize, // 在 .text 内的偏移（写入 4/8 字节重定位字段的位置） | EN: Offset within .text (position of the 4/8-byte relocation field)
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

/// x86-64 汇编器 + ELF64 对象写出器 | EN: x86-64 assembler + ELF64 object writer
struct Assembler {
    text: Vec<u8>,
    log: Vec<String>,
    rodata: Vec<u8>,
    /// 已定义全局函数（顺序即符号表中的全局顺序） | EN: Defined global functions (order equals global order in symbol table)
    funcs: Vec<FuncSym>,
    func_names: HashMap<String, usize>,
    /// 节内局部符号（字符串字节数据与描述符） | EN: Section-local symbols (string byte data and descriptors)
    locals: Vec<LocalSym>,
    rel_text: Vec<TextReloc>,
    rel_ro: Vec<TextReloc>,
    /// 指令内部标签（跳转目标）与回填表 | EN: Internal instruction labels (jump targets) and backpatch table
    labels: HashMap<u32, usize>,
    label_seq: u32,
    fixups: Vec<(usize, u32)>, // (rel32 字段在 .text 内的偏移, 标签编号) | EN: (offset of the rel32 field in .text, label number)
    /// 字符串池：内容 → (字节标签, 描述符标签) | EN: String pool: content -> (byte label, descriptor label)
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

    // ---------- 整数/数据传送指令 ---------- | EN: integer/data transfer instructions

    fn mov_imm64(&mut self, rd: u8, val: i64) {
        let mut b = vec![rex(true, 0, 0, rd), 0xB8 + (rd & 7)];
        b.extend_from_slice(&(val as u64).to_le_bytes());
        self.emit(&b, &format!("movabs {}, {} (0x{:X})", reg_name(rd), val, val as u64));
    }

    /// mov r32, imm32（写 32 位寄存器会自动零扩展到 64 位） | EN: mov r32, imm32 (writing a 32-bit register zero-extends to 64 bits)
    fn mov_imm32(&mut self, rd: u8, val: u32) {
        let mut b = Vec::new();
        if rd >= 8 {
            b.push(0x41);
        }
        b.push(0xB8 + (rd & 7));
        b.extend_from_slice(&val.to_le_bytes());
        self.emit(&b, &format!("mov {}, {}", reg_name(rd), val));
    }

    /// mov dst, src（64 位） | EN: mov dst, src (64-bit)
    fn mov_rr(&mut self, dst: u8, src: u8) {
        self.emit(
            &[rex(true, src, 0, dst), 0x89, 0xC0 | ((src & 7) << 3) | (dst & 7)],
            &format!("mov {}, {}", reg_name(dst), reg_name(src)),
        );
    }

    /// mov dst, [base + disp32]（支持 rsp/r12：自动补 SIB） | EN: mov dst, [base + disp32] (supports rsp/r12: auto SIB byte)
    fn mov_load(&mut self, dst: u8, base: u8, disp: i32) {
        let mut b = vec![rex(true, dst, 0, base), 0x8B, 0x80 | ((dst & 7) << 3) | (base & 7)];
        if (base & 7) == 4 { b.push(0x24); }
        put_i32(&mut b, disp);
        self.emit(&b, &format!("mov {}, [{} {} {}]", reg_name(dst), reg_name(base), if disp < 0 { "-" } else { "+" }, disp.abs()));
    }

    /// mov [base + disp32], src（支持 rsp/r12：自动补 SIB） | EN: mov [base + disp32], src (supports rsp/r12: auto SIB byte)
    fn mov_store(&mut self, base: u8, disp: i32, src: u8) {
        let mut b = vec![rex(true, src, 0, base), 0x89, 0x80 | ((src & 7) << 3) | (base & 7)];
        if (base & 7) == 4 { b.push(0x24); }
        put_i32(&mut b, disp);
        self.emit(&b, &format!("mov [{} {} {}], {}", reg_name(base), if disp < 0 { "-" } else { "+" }, disp.abs(), reg_name(src)));
    }

    /// mov byte [base], src8（无位移；base 低 3 位不能是 4/5） | EN: mov byte [base], src8 (no displacement; low 3 bits of base must not be 4/5)
    fn mov_byte_store0(&mut self, base: u8, src: u8) {
        self.emit(
            &[rex(false, src, 0, base), 0x88, ((src & 7) << 3) | (base & 7)],
            &format!("mov byte [{}], {}", reg_name(base), reg_name(src)),
        );
    }

    /// lea rd, [rip + disp32]，disp32 由重定位填入符号地址（PC32, addend=-4） | EN: lea rd, [rip + disp32]; disp32 is filled by relocation with symbol address (PC32, addend=-4)
    fn lea_rip_sym(&mut self, rd: u8, sym: &str) {
        self.emit(&[rex(true, rd, 0, 0), 0x8D, ((rd & 7) << 3) | 5], &format!("lea {}, [rip + {}]", reg_name(rd), sym));
        let disp_off = self.text.len();
        self.raw(&[0, 0, 0, 0]);
        self.rel_text.push(TextReloc { offset: disp_off, sym: sym.to_string(), rtype: R_X86_64_PC32, addend: -4 });
    }

    // ---------- 算术/逻辑 ---------- | EN: arithmetic/logic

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

    /// add rd, imm32（符号扩展） | EN: add rd, imm32 (sign-extended)
    fn add_imm32(&mut self, rd: u8, imm: i32) {
        let mut b = vec![rex(true, 0, 0, rd), 0x81, 0xC0 | (rd & 7)];
        put_i32(&mut b, imm);
        self.emit(&b, &format!("add {}, {}", reg_name(rd), imm));
    }

    /// sub rd, imm32（符号扩展） | EN: sub rd, imm32 (sign-extended)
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

    // ---------- 比较结果 / 控制流 ---------- | EN: comparison results / control flow

    /// setcc al（写入 al：0 或 1） | EN: setcc al (write 0 or 1 into al)
    fn setcc_al(&mut self, cc: u8) {
        self.emit(&[0x0F, 0x90 | cc, 0xC0], &format!("set{} al", cc_name(cc)));
    }

    /// movzx rax, al（把布尔值零扩展到 64 位） | EN: movzx rax, al (zero-extend bool to 64 bits)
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

    /// call 符号（PC 相对 rel32，重定位类型 R_X86_64_PLT32，addend=-4） | EN: call symbol (PC-relative rel32, relocation R_X86_64_PLT32, addend=-4)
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

    // ---------- SSE2 / 标量浮点 ---------- | EN: SSE2 / scalar floating point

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

    // ---------- 运行时用到的通用指令 ---------- | EN: general-purpose instructions used by the runtime

    fn push_r(&mut self, r: u8) {
        if r >= 8 {
            self.emit(&[0x41, 0x50 + (r & 7)], &format!("push {}", reg_name(r)));
        } else {
            self.emit(&[0x50 + (r & 7)], &format!("push {}", reg_name(r)));
        }
    }

    fn pop_r(&mut self, r: u8) {
        if r >= 8 {
            self.emit(&[0x41, 0x58 + (r & 7)], &format!("pop {}", reg_name(r)));
        } else {
            self.emit(&[0x58 + (r & 7)], &format!("pop {}", reg_name(r)));
        }
    }

    /// lea dst, [base + disp32]（支持 rsp/r12：自动补 SIB） | EN: lea dst, [base + disp32] (supports rsp/r12: auto SIB byte)
    fn lea_disp(&mut self, dst: u8, base: u8, disp: i32) {
        let mut b = vec![rex(true, dst, 0, base), 0x8D, 0x80 | ((dst & 7) << 3) | (base & 7)];
        if (base & 7) == 4 { b.push(0x24); }
        b.extend_from_slice(&disp.to_le_bytes());
        self.emit(&b, &format!("lea {}, [{} {} {}]", reg_name(dst), reg_name(base), if disp < 0 { "-" } else { "+" }, disp.abs()));
    }

    fn and_imm8(&mut self, r: u8, imm: i8) {
        self.emit(&[rex(true, 0, 0, r), 0x83, 0xE0 | (r & 7), imm as u8], &format!("and {}, {}", reg_name(r), imm));
    }

    fn cmp_imm32(&mut self, r: u8, imm: i32) {
        let mut b = vec![rex(true, 0, 0, r), 0x81, 0xF8 | (r & 7)];
        put_i32(&mut b, imm);
        self.emit(&b, &format!("cmp {}, {}", reg_name(r), imm));
    }

    fn shl_imm8(&mut self, r: u8, imm: i8) {
        self.emit(&[rex(true, 0, 0, r), 0xC1, 0xE0 | (r & 7), imm as u8], &format!("shl {}, {}", reg_name(r), imm));
    }

    fn shr_imm8(&mut self, r: u8, imm: i8) {
        self.emit(&[rex(true, 0, 0, r), 0xC1, 0xE8 | (r & 7), imm as u8], &format!("shr {}, {}", reg_name(r), imm));
    }

    fn and_imm32(&mut self, r: u8, imm: i32) {
        let mut b = vec![rex(true, 0, 0, r), 0x81, 0xE0 | (r & 7)];
        put_i32(&mut b, imm);
        self.emit(&b, &format!("and {}, {}", reg_name(r), imm));
    }

    fn bswap32(&mut self, r: u8) {
        self.emit(&[rex(false, 0, 0, r), 0x0F, 0xC8 | (r & 7)], &format!("bswap {}", reg_name(r)));
    }

    /// mov dword [base + disp32], src（支持 rsp/r12：自动补 SIB） | EN: mov dword [base + disp32], src (supports rsp/r12: auto SIB byte)
    fn mov_store32(&mut self, base: u8, disp: i32, src: u8) {
        let mut b = vec![rex(false, src, 0, base), 0x89, 0x80 | ((src & 7) << 3) | (base & 7)];
        if (base & 7) == 4 { b.push(0x24); }
        put_i32(&mut b, disp);
        self.emit(&b, &format!("mov dword [{} {} {}], {}", reg_name(base), if disp < 0 { "-" } else { "+" }, disp.abs(), reg_name(src)));
    }

    /// movzx r32, byte [base + disp32]（支持 rsp/r12：自动补 SIB） | EN: movzx r32, byte [base + disp32] (supports rsp/r12: auto SIB byte)
    fn movzx_load8_disp(&mut self, dst: u8, base: u8, disp: i32) {
        let mut b = vec![rex(false, dst, 0, base), 0x0F, 0xB6, 0x80 | ((dst & 7) << 3) | (base & 7)];
        if (base & 7) == 4 { b.push(0x24); }
        put_i32(&mut b, disp);
        self.emit(&b, &format!("movzx {}, byte [{} {} {}]", reg_name(dst), reg_name(base), if disp < 0 { "-" } else { "+" }, disp.abs()));
    }

    /// movzx r32, byte [base]（base 不能为 rbp/r13） | EN: movzx r32, byte [base] (base cannot be rbp/r13)
    fn movzx_load8_0(&mut self, dst: u8, base: u8) {
        self.emit(
            &[rex(false, dst, 0, base), 0x0F, 0xB6, ((dst & 7) << 3) | (base & 7)],
            &format!("movzx {}, byte [{}]", reg_name(dst), reg_name(base)),
        );
    }

    fn cmp_al_imm(&mut self, imm: u8) { self.emit(&[0x3C, imm], &format!("cmp al, 0x{:02X}", imm)); }
    fn rep_movsb(&mut self) { self.emit(&[0xF3, 0xA4], "rep movsb"); }

    // ---------- 字符串池（.rodata） ---------- | EN: string pool (.rodata)

    /// 把字符串放入 .rodata：返回 16 字节描述符 `{ u64 长度, u64 数据指针 }` 的符号名 | EN: Place a string in .rodata and return the symbol name of a 16-byte descriptor `{ u64 len, u64 data_ptr }`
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
        // 描述符 8 字节对齐 | EN: Descriptor 8-byte aligned
        while self.rodata.len() % 8 != 0 {
            self.rodata.push(0);
        }
        let dname = format!("Lsd_{}", idx);
        let doff = self.rodata.len();
        self.rodata.extend_from_slice(&(s.len() as u64).to_le_bytes());
        let ptr_off = self.rodata.len();
        self.rodata.extend_from_slice(&0u64.to_le_bytes());
        self.rel_ro.push(TextReloc { offset: ptr_off, sym: bname, rtype: R_X86_64_64, addend: 0 });
        let char_len = s.chars().count() as u64;
        self.rodata.extend_from_slice(&char_len.to_le_bytes());
        self.locals.push(LocalSym { name: dname.clone(), section: 2, value: doff as u64, size: 24 });
        self.str_map.insert(s.to_string(), (format!("Lsb_{}", idx), dname.clone()));
        dname
    }

    // ---------- 标签回填与对象写出 ---------- | EN: label backpatching and object emission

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

    /// 写出 ELF64 可重定位对象（ET_REL，machine=EM_X86_64）： | EN: Emit an ELF64 relocatable object (ET_REL, machine=EM_X86_64):
    /// 节：NULL, .text, .rodata, .symtab, .strtab, .shstrtab, .rela.text, .rela.rodata | EN: Sections: NULL, .text, .rodata, .symtab, .strtab, .shstrtab, .rela.text, .rela.rodata
    fn finish_object(&mut self) -> Result<Vec<u8>, String> {
        self.resolve_fixups()?;
        if self.rel_text.iter().any(|r| r.offset + 4 > self.text.len())
            || self.rel_ro.iter().any(|r| r.offset + 8 > self.rodata.len())
        {
            return Err("x86-64 对象生成错误：重定位偏移越界".into());
        }
        // ---- 字符串表与符号表 ---- | EN: string table and symbol table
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
        // 局部符号（必须位于全局符号之前） | EN: Local symbols (must precede global symbols)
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
        // 未在当前对象定义的符号 → 未定义全局符号（交由链接器解析） | EN: Symbol not defined in the current object -> undefined global symbol (resolved by the linker)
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
        // 注意：make_rela 可能向 sym_index 插入？不会，extern 已补齐 | EN: Note: could make_rela insert into sym_index? No, extern entries are already completed
        // ---- 节名字符串表 ---- | EN: section name string table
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

        // ---- 布局 ---- | EN: layout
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
        // ---- ELF 头（ET_REL）---- | EN: ELF header (ET_REL)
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
        // ---- 节头（8 个）---- | EN: section headers (8 entries)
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

// ============================ 代码生成 ============================ | EN: code generation

/// 把语义检查后的程序编译为 x86-64 汇编清单文本与 ELF64 对象文件。 | EN: Compile a semantically checked program to x86-64 assembly listing text and an ELF64 object file.
/// 返回 (汇编清单文本, 对象文件字节)。 | EN: Return (assembly listing text, object file bytes).
pub fn compile_program(prog: &CheckedProgram) -> Result<(String, Vec<u8>), String> {
    // 统一能力表前置检查（M2 §8.1.5）：不支持的能力由 object::unsupported_for 统一给出中文诊断 | EN: Unified capability pre-check (M2 §8.1.5): unsupported capabilities receive a unified Chinese diagnostic from object::unsupported_for
    let unsupported = crate::object::unsupported_for(prog, "x86_64-unknown-linux-gnu");
    if !unsupported.is_empty() {
        let detail = unsupported.join("；");
        return Err(format!("原生后端 M2 子集暂不支持 {}（目标 x86_64-unknown-linux-gnu，能力表见 `li caps`）", detail));
    }
    let test_build = prog.test_build;
    let entry = if test_build {
        "__li_test_main".to_string()
    } else {
        prog.entry.clone().ok_or_else(|| "x86-64 后端需要入口函数 main".to_string())?
    };
    let mut a = Assembler::new();

    // 入口桩：捕获 envp → R14，初始化原生堆（mmap 512MB，R15 作为 bump 分配指针）， | EN: Entry stub: capture envp -> R14, initialize native heap (mmap 512MB, R15 as bump pointer),
    // 调用 main（或合成测试入口），把返回值作为退出码。 | EN: Call main (or synthetic test entry) and use its return value as the exit code.
    a.define_func("__li_entry")?;
    a.mov_load(R10, RSP, 0);          // argc
    a.lea_disp(R11, RSP, 16);         // argv[0] 起 + 8*(argc+1) = rsp+16+8*argc | EN: argv[0] + 8*(argc+1) = rsp+16+8*argc
    a.shl_imm8(R10, 3);
    a.add_rr(R11, R10);
    a.mov_rr(R14, R11);               // R14 全程保存 envp（callee-saved） | EN: R14 holds envp throughout (callee-saved)
    a.mov_imm32(RDI, 0);
    a.mov_imm64(RSI, 512 * 1024 * 1024);
    a.mov_imm32(RDX, 3);              // PROT_READ | PROT_WRITE
    a.mov_imm64(R10, 0x22);           // MAP_PRIVATE | MAP_ANONYMOUS
    a.mov_imm64(R8, -1i64);
    a.mov_imm32(R9, 0);
    a.mov_imm32(RAX, 9);              // sys_mmap
    a.syscall();
    a.mov_rr(15, RAX);                // R15 = bump 堆指针 | EN: R15 = bump heap pointer
    a.call_sym(&entry);
    a.mov_rr(RDI, RAX);
    a.mov_imm32(RAX, 60);
    a.syscall();

    // 运行时辅助：分配、字符串、数组、打印、f64 格式化与宿主系统调用 | EN: Runtime helpers: allocation, strings, arrays, printing, f64 formatting, and host syscalls
    emit_alloc_helper(&mut a)?;
    emit_string_runtime_helpers(&mut a)?;
    emit_array_runtime_helpers(&mut a)?;
    emit_print_i64_helper(&mut a)?;
    emit_f64_runtime_helpers(&mut a)?;
    emit_misc_runtime_helpers(&mut a)?;

    if test_build {
        if a.func_names.contains_key("__li_test_main") {
            return Err("x86-64 后端错误：用户代码占用了保留符号 `__li_test_main`".into());
        }
        a.define_func("__li_test_main")?;
        for t in &prog.tests {
            a.call_sym(t);
        }
        a.mov_imm32(RAX, 0);
        a.ret();
    }
    for f in &prog.funcs {
        if f.is_test && !test_build {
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

/// 运行时辅助 `__li_rt_print_i64`：输入 rdi = 有符号 64 位整数； | EN: Runtime helper `__li_rt_print_i64`: input rdi = signed 64-bit integer;
/// 在栈上 32 字节缓冲区从尾部向前填十进制数位（无符号除法 div），最后 write(1, buf, len)。 | EN: Fill decimal digits backward into a 32-byte stack buffer (unsigned div), then write(1, buf, len).
/// 使用寄存器：rax/rcx/rdx/rsi/rdi/r8/r9/r10/r11（均为调用者保存寄存器）。 | EN: Registers used: rax/rcx/rdx/rsi/rdi/r8/r9/r10/r11 (all caller-saved).
/// 原生 bump 分配器：rdi=字节数 → rax=对齐后的堆地址；R15 为全局堆指针（callee-saved）。 | EN: Native bump allocator: rdi=bytes -> rax=aligned heap address; R15 is the global heap pointer (callee-saved).
fn emit_alloc_helper(a: &mut Assembler) -> Result<(), String> {
    a.define_func("__li_alloc")?;
    a.add_imm8(RDI, 15);
    a.and_imm8(RDI, -16);
    a.mov_rr(RAX, R15);
    a.add_rr(R15, RDI);
    a.ret();
    Ok(())
}

/// 字符串/数组/结构体运行时：统一 24 字节描述符： | EN: String/array/struct runtime: unified 24-byte descriptors:
/// str = { byte_len: u64, data_ptr: u64, char_len: u64 }（字面量与堆串一致）。 | EN: str = { byte_len: u64, data_ptr: u64, char_len: u64 } (same layout for literals and heap strings).
fn emit_string_runtime_helpers(a: &mut Assembler) -> Result<(), String> {
    // memcpy(rdi=dst, rsi=src, rdx=len)
    a.define_func("__li_rt_memcpy")?;
    a.mov_rr(RCX, RDX);
    a.rep_movsb();
    a.ret();

    // byte_off(rdi=str, rsi=char_idx) -> rax=字节偏移（按 UTF-8 跳过续字节） | EN: byte_off(rdi=str, rsi=char_idx) -> rax=byte offset (UTF-8 continuation bytes skipped)
    a.define_func("__li_rt_byte_off")?;
    a.push_r(RBX); a.push_r(R12); a.push_r(R13); a.push_r(R14);
    a.mov_rr(RBX, RDI);
    a.mov_load(R12, RBX, 8);            // data
    a.mov_rr(R13, RSI);                 // idx
    a.mov_load(R14, RBX, 0);            // byte_len
    a.xor_rr(RAX, RAX);                 // pos
    a.xor_rr(RCX, RCX);                 // count
    let l_loop = a.new_label();
    let l_inner = a.new_label();
    let l_done = a.new_label();
    a.bind_label(l_loop);
    a.cmp_rr(RCX, R13);
    a.jcc_label(CC_GE, l_done);
    a.cmp_rr(RAX, R14);
    a.jcc_label(CC_GE, l_done);
    a.add_imm8(RAX, 1);
    a.add_imm8(RCX, 1);
    a.bind_label(l_inner);
    a.cmp_rr(RAX, R14);
    a.jcc_label(CC_GE, l_loop);
    a.mov_rr(R10, R12);
    a.add_rr(R10, RAX);
    a.movzx_load8_0(R8, R10);
    a.mov_imm32(R9, 0xC0);
    a.and_rr(R8, R9);
    a.mov_imm32(R9, 0x80);
    a.cmp_rr(R8, R9);
    a.jcc_label(CC_NE, l_loop);
    a.add_imm8(RAX, 1);
    a.jmp_label(l_inner);
    a.bind_label(l_done);
    a.pop_r(R14); a.pop_r(R13); a.pop_r(R12); a.pop_r(RBX);
    a.ret();

    // str_eq(rdi=a, rsi=b) -> rax=0/1
    a.define_func("__li_rt_str_eq")?;
    a.push_r(RBX); a.push_r(R12);
    a.mov_rr(RBX, RDI);
    a.mov_rr(R12, RSI);
    a.mov_load(RDX, RBX, 0);
    a.mov_load(R10, R12, 0);
    a.cmp_rr(RDX, R10);
    let l_ne = a.new_label();
    let l_eq = a.new_label();
    let l_end = a.new_label();
    let l_cmp = a.new_label();
    a.jcc_label(CC_NE, l_ne);
    a.mov_load(RDI, RBX, 8);
    a.mov_load(RSI, R12, 8);
    a.mov_rr(RCX, RDX);
    a.test_rr(RCX, RCX);
    a.jcc_label(CC_E, l_eq);
    a.bind_label(l_cmp);
    a.movzx_load8_0(RAX, RDI);
    a.movzx_load8_0(R8, RSI);
    a.cmp_rr(RAX, R8);
    a.jcc_label(CC_NE, l_ne);
    a.add_imm8(RDI, 1);
    a.add_imm8(RSI, 1);
    a.sub_imm8(RCX, 1);
    a.jcc_label(CC_NE, l_cmp);
    a.bind_label(l_eq);
    a.mov_imm32(RAX, 1);
    a.jmp_label(l_end);
    a.bind_label(l_ne);
    a.mov_imm32(RAX, 0);
    a.bind_label(l_end);
    a.pop_r(R12); a.pop_r(RBX);
    a.ret();

    // str_concat(rdi=a, rsi=b) -> rax=new_desc
    a.define_func("__li_rt_str_concat")?;
    a.push_r(RBX); a.push_r(R12); a.push_r(R13); a.push_r(R14);
    a.mov_rr(RBX, RDI);
    a.mov_rr(R12, RSI);
    a.mov_load(R13, RBX, 0);
    a.mov_load(R10, R12, 0);
    a.add_rr(R13, R10);                 // total bytes
    a.mov_rr(RDI, R13);
    a.add_imm32(RDI, 24);
    a.call_sym("__li_alloc");
    a.mov_rr(R14, RAX);                 // desc
    a.mov_store(R14, 0, R13);
    a.lea_disp(R10, R14, 24);
    a.mov_store(R14, 8, R10);
    a.mov_load(R10, RBX, 16);
    a.mov_load(R11, R12, 16);
    a.add_rr(R10, R11);
    a.mov_store(R14, 16, R10);
    a.lea_disp(RDI, R14, 24);
    a.mov_load(RSI, RBX, 8);
    a.mov_load(RDX, RBX, 0);
    a.call_sym("__li_rt_memcpy");
    a.lea_disp(RDI, R14, 24);
    a.mov_load(R10, RBX, 0);
    a.add_rr(RDI, R10);
    a.mov_load(RSI, R12, 8);
    a.mov_load(RDX, R12, 0);
    a.call_sym("__li_rt_memcpy");
    a.mov_rr(RAX, R14);
    a.pop_r(R14); a.pop_r(R13); a.pop_r(R12); a.pop_r(RBX);
    a.ret();

    // str_slice(rdi=s, rsi=start_char, rdx=end_char) -> rax=new_desc
    a.define_func("__li_rt_str_slice")?;
    a.push_r(RBX); a.push_r(R12); a.push_r(R13); a.push_r(R14);
    a.mov_rr(RBX, RDI);
    a.mov_rr(R12, RSI);                 // start
    a.mov_rr(R13, RDX);                 // end
    a.mov_rr(RDI, RBX);
    a.mov_rr(RSI, R12);
    a.call_sym("__li_rt_byte_off");
    a.mov_rr(R14, RAX);                 // bs
    a.mov_rr(R10, R13);
    a.sub_rr(R10, R12);                 // char_len
    a.push_r(R10);
    a.mov_rr(RDI, RBX);
    a.mov_rr(RSI, R13);
    a.call_sym("__li_rt_byte_off");
    a.mov_rr(R12, RAX);                 // be
    a.pop_r(R13);                       // char_len
    a.sub_rr(R12, R14);                 // byte_len
    a.mov_rr(RDI, R12);
    a.add_imm32(RDI, 24);
    a.call_sym("__li_alloc");
    a.push_r(RAX);
    a.mov_rr(R10, RAX);
    a.mov_store(R10, 0, R12);
    a.lea_disp(R11, R10, 24);
    a.mov_store(R10, 8, R11);
    a.mov_store(R10, 16, R13);
    a.mov_rr(RDI, R11);
    a.mov_load(RSI, RBX, 8);
    a.add_rr(RSI, R14);
    a.mov_rr(RDX, R12);
    a.call_sym("__li_rt_memcpy");
    a.pop_r(RAX);
    a.pop_r(R14); a.pop_r(R13); a.pop_r(R12); a.pop_r(RBX);
    a.ret();

    // str_ord(rdi=s, rsi=char_idx) -> rax=codepoint（UTF-8 解码） | EN: str_ord(rdi=s, rsi=char_idx) -> rax=codepoint (UTF-8 decode)
    a.define_func("__li_rt_str_ord")?;
    a.push_r(RBX); a.push_r(R12); a.push_r(R13); a.push_r(R14);
    a.mov_rr(RBX, RDI);
    a.mov_rr(R12, RSI);
    a.call_sym("__li_rt_byte_off");
    a.mov_load(R10, RBX, 8);
    a.add_rr(R10, RAX);
    a.movzx_load8_disp(RAX, R10, 0);
    let l_ord_done = a.new_label();
    let l_two = a.new_label();
    let l_three = a.new_label();
    let l_four = a.new_label();
    let l_cont = a.new_label();
    let l_cont_loop = a.new_label();
    a.bind_label(l_cont_loop);
    a.cmp_al_imm(0x80);
    a.jcc_label(CC_L, l_ord_done);
    a.mov_rr(R8, RAX);                  // val = b0
    a.mov_rr(R9, RAX);
    a.and_imm8(R9, 0xE0u8 as i8);
    a.cmp_imm32(R9, 0xC0);
    a.jcc_label(CC_E, l_two);
    a.mov_rr(R9, RAX);
    a.and_imm8(R9, 0xF0u8 as i8);
    a.cmp_imm32(R9, 0xE0);
    a.jcc_label(CC_E, l_three);
    a.mov_rr(R9, RAX);
    a.and_imm8(R9, 0xF8u8 as i8);
    a.cmp_imm32(R9, 0xF0);
    a.jcc_label(CC_E, l_four);
    a.jmp_label(l_ord_done);
    a.bind_label(l_two);
    a.and_imm8(R8, 0x1F);
    a.mov_imm32(R13, 1);
    a.jmp_label(l_cont);
    a.bind_label(l_three);
    a.and_imm8(R8, 0x0F);
    a.mov_imm32(R13, 2);
    a.jmp_label(l_cont);
    a.bind_label(l_four);
    a.and_imm8(R8, 0x07);
    a.mov_imm32(R13, 3);
    a.bind_label(l_cont);
    a.add_imm8(R10, 1);
    a.movzx_load8_0(R11, R10);
    a.mov_rr(R9, R11);
    a.and_imm8(R9, 0x3F);
    a.shl_imm8(R8, 6);
    a.or_rr(R8, R9);
    a.sub_imm8(R13, 1);
    a.jcc_label(CC_NE, l_cont);
    a.mov_rr(RAX, R8);
    a.bind_label(l_ord_done);
    a.pop_r(R14); a.pop_r(R13); a.pop_r(R12); a.pop_r(RBX);
    a.ret();

    // str_from_i64(rdi=i64) -> rax=new_desc（ASCII 十进制） | EN: str_from_i64(rdi=i64) -> rax=new_desc (ASCII decimal)
    a.define_func("__li_rt_str_from_i64")?;
    a.push_r(RBX); a.push_r(R12); a.push_r(R13); a.push_r(R14);
    a.mov_rr(RBX, RDI);
    a.mov_imm32(R12, 0);
    a.test_rr(RBX, RBX);
    let l_nonneg = a.new_label();
    a.jcc_label(CC_GE, l_nonneg);
    a.mov_imm32(R12, 1);
    a.neg_r(RBX);
    a.bind_label(l_nonneg);
    a.mov_imm32(RDI, 128);
    a.call_sym("__li_alloc");
    a.mov_rr(R13, RAX);                 // desc
    a.mov_rr(R14, RAX);
    a.add_imm32(R14, 120);              // digits end
    a.mov_rr(R10, R14);                 // write ptr
    a.mov_rr(RAX, RBX);
    a.mov_imm32(R11, 10);
    let l_dig = a.new_label();
    a.bind_label(l_dig);
    a.xor_rr(RDX, RDX);
    a.div_r(R11);
    a.add_imm8(RDX, 48);
    a.sub_imm8(R10, 1);
    a.mov_byte_store0(R10, RDX);
    a.test_rr(RAX, RAX);
    a.jcc_label(CC_NE, l_dig);
    let l_nosign = a.new_label();
    a.test_rr(R12, R12);
    a.jcc_label(CC_E, l_nosign);
    a.sub_imm8(R10, 1);
    a.mov_imm32(R11, 45);
    a.mov_byte_store0(R10, R11);
    a.bind_label(l_nosign);
    a.mov_rr(RCX, R14);
    a.sub_rr(RCX, R10);                 // len
    a.mov_store(R13, 0, RCX);
    a.mov_store(R13, 8, R10);
    a.mov_store(R13, 16, RCX);
    a.mov_rr(RAX, R13);
    a.pop_r(R14); a.pop_r(R13); a.pop_r(R12); a.pop_r(RBX);
    a.ret();
    Ok(())
}

/// 数组运行时：24 字节描述符 `{ len: u64, data_ptr: u64, cap: u64 }`， | EN: Array runtime: 24-byte descriptor `{ len: u64, data_ptr: u64, cap: u64 }`,
/// 元素按 8 字节值（i64/bool/f64 位模式/str 或 struct 指针）存放。 | EN: Elements stored as 8-byte values (i64/bool/f64 bit pattern/str or struct pointer).
fn emit_array_runtime_helpers(a: &mut Assembler) -> Result<(), String> {
    // arr_new(rdi=len) -> rax=desc（bump 分配的内存由匿名 mmap 保证初始为 0） | EN: arr_new(rdi=len) -> rax=desc (anonymous mmap guarantees zero-initialized bump memory)
    a.define_func("__li_rt_arr_new")?;
    a.push_r(RBX); a.push_r(R12);
    a.mov_rr(RBX, RDI);
    a.mov_rr(RDI, RBX);
    a.shl_imm8(RDI, 3);
    a.add_imm32(RDI, 24);
    a.call_sym("__li_alloc");
    a.mov_rr(R12, RAX);
    a.mov_store(R12, 0, RBX);      // len
    a.lea_disp(R10, R12, 24);
    a.mov_store(R12, 8, R10);      // data_ptr
    a.mov_store(R12, 16, RBX);     // cap = len
    a.mov_rr(RAX, R12);
    a.pop_r(R12); a.pop_r(RBX);
    a.ret();

    // arr_push(rdi=desc, rsi=val) -> rax=desc
    a.define_func("__li_rt_arr_push")?;
    a.push_r(RBX); a.push_r(R12); a.push_r(R13); a.push_r(R14);
    a.mov_rr(RBX, RDI);
    a.mov_rr(R12, RSI);
    a.mov_load(R13, RBX, 0);       // len
    a.mov_load(R14, RBX, 16);      // cap
    a.cmp_rr(R13, R14);
    let l_store = a.new_label();
    let l_double = a.new_label();
    let l_grow_done = a.new_label();
    a.jcc_label(CC_L, l_store);
    // 扩容：cap == 0 ? 4 : cap * 2 | EN: Grow capacity: cap == 0 ? 4 : cap * 2
    a.test_rr(R14, R14);
    a.jcc_label(CC_NE, l_double);
    a.mov_imm32(R14, 4);
    a.jmp_label(l_grow_done);
    a.bind_label(l_double);
    a.shl_imm8(R14, 1);
    a.bind_label(l_grow_done);
    // 分配新的数据区（newcap * 8 字节） | EN: Allocate a new data area (newcap * 8 bytes)
    a.mov_rr(RDI, R14);
    a.shl_imm8(RDI, 3);
    a.call_sym("__li_alloc");
    a.mov_rr(R10, RAX);            // newdata
    a.push_r(R10);
    a.mov_rr(RDI, R10);
    a.mov_load(RSI, RBX, 8);
    a.mov_rr(RDX, R13);
    a.shl_imm8(RDX, 3);
    a.call_sym("__li_rt_memcpy");
    a.pop_r(R10);                  // newdata
    a.mov_store(RBX, 8, R10);
    a.mov_store(RBX, 16, R14);
    // 追加新元素 | EN: Append new element
    a.bind_label(l_store);
    a.mov_load(R10, RBX, 8);
    a.mov_rr(RAX, R13);
    a.shl_imm8(RAX, 3);
    a.add_rr(R10, RAX);
    a.mov_store(R10, 0, R12);
    a.add_imm8(R13, 1);
    a.mov_store(RBX, 0, R13);
    a.mov_rr(RAX, RBX);
    a.pop_r(R14); a.pop_r(R13); a.pop_r(R12); a.pop_r(RBX);
    a.ret();

    // arr_pop(rdi=desc) -> rax=val
    a.define_func("__li_rt_arr_pop")?;
    a.mov_load(R10, RDI, 0);
    a.sub_imm8(R10, 1);
    a.mov_store(RDI, 0, R10);
    a.mov_load(R11, RDI, 8);
    a.mov_rr(RAX, R10);
    a.shl_imm8(RAX, 3);
    a.add_rr(R11, RAX);
    a.mov_load(RAX, R11, 0);
    a.ret();

    // arr_clone(rdi=src_desc) -> rax=new_desc
    a.define_func("__li_rt_arr_clone")?;
    a.push_r(RBX); a.push_r(R12);
    a.mov_rr(RBX, RDI);
    a.mov_load(RDI, RBX, 0);
    a.call_sym("__li_rt_arr_new");
    a.mov_rr(R12, RAX);
    a.mov_load(RDI, R12, 8);
    a.mov_load(RSI, RBX, 8);
    a.mov_load(RDX, RBX, 0);
    a.shl_imm8(RDX, 3);
    a.call_sym("__li_rt_memcpy");
    a.mov_rr(RAX, R12);
    a.pop_r(R12); a.pop_r(RBX);
    a.ret();
    Ok(())
}

fn emit_print_i64_helper(a: &mut Assembler) -> Result<(), String> {
    a.define_func("__li_rt_print_i64")?;
    a.push_rbp();
    a.mov_rbp_rsp();
    a.sub_imm8(RSP, 48); // 栈保持 16 字节对齐；[rsp..rsp+32] 为数字缓冲区 | EN: Stack stays 16-byte aligned; [rsp..rsp+32] is the numeric buffer
    a.mov_rr(RAX, RDI); // rax = 数值 | EN: rax = numeric value
    a.mov_imm32(R9, 0); // r9 = 负号标志 | EN: r9 = negative-sign flag
    a.test_rr(RAX, RAX);
    let l_nonneg = a.new_label();
    a.jcc_label(CC_GE, l_nonneg);
    a.mov_imm32(R9, 1);
    a.neg_r(RAX); // 对 i64::MIN 取反仍得到其无符号幅值（0x8000...） | EN: Negating i64::MIN still yields its unsigned magnitude (0x8000...)
    a.bind_label(l_nonneg);
    a.mov_rr(R10, RSP);
    a.add_imm32(R10, 32); // r10 = 写指针（缓冲区末尾） | EN: r10 = write pointer (end of buffer)
    a.mov_imm32(R11, 10); // 除数 10 | EN: Divisor 10
    let l_loop = a.new_label();
    a.bind_label(l_loop);
    a.xor_rr(RDX, RDX);
    a.div_r(R11);
    a.add_imm8(RDX, 48); // 余数 + '0'（仅低字节有效） | EN: remainder + '0' (only low byte valid)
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

/// 栈槽偏移：vreg i 位于 [rbp - 8*(i+1)]（负偏移） | EN: Stack slot offset: vreg i sits at [rbp - 8*(i+1)] (negative offset)
fn slot_off(v: VReg) -> i32 {
    -(8 * (v as i32 + 1))
}

/// 把 16 字节字符串描述符写入 stdout（fd=1）或 stderr（fd=2） | EN: Write a 16-byte string descriptor to stdout (fd=1) or stderr (fd=2)
fn emit_write_desc(a: &mut Assembler, desc_sym: &str, fd: u32) {
    a.lea_rip_sym(R10, desc_sym);
    a.mov_load(RDX, R10, 0);  // len
    a.mov_load(RSI, R10, 8);  // ptr
    a.mov_imm32(RDI, fd);
    a.mov_imm32(RAX, 1);
    a.syscall();
}

/// f64 运行时：把 IEEE-754 位模式格式化为十进制字符串描述符（12 位小数截断并去除尾零）。 | EN: f64 runtime: format IEEE-754 bit pattern into decimal string descriptor (truncate to 12 fractional digits, trim trailing zeros).
fn emit_f64_runtime_helpers(a: &mut Assembler) -> Result<(), String> {
    let nan_sym = a.add_string("NaN");
    let inf_sym = a.add_string("inf");
    let ninf_sym = a.add_string("-inf");

    a.define_func("__li_rt_format_f64")?;
    a.push_r(RBX); a.push_r(R12); a.push_r(R13); a.push_r(R14);
    a.sub_imm32(RSP, 128);
    a.mov_rr(RBX, RDI);
    a.mov_rr(R12, RBX);
    a.shr_imm8(R12, 63);              // sign
    a.mov_imm64(RAX, 0x7fff_ffff_ffff_ffffu64 as i64);
    a.and_rr(RBX, RAX);               // abs bits
    a.mov_rr(RCX, RBX);
    a.shr_imm8(RCX, 52);
    a.and_imm32(RCX, 0x7FF);
    a.cmp_imm32(RCX, 0x7FF);
    let l_special = a.new_label();
    let l_inf_neg = a.new_label();
    let l_done = a.new_label();
    a.jcc_label(CC_E, l_special);

    a.movq_xmm_r64(0, RBX);
    a.cvttsd2si(RAX, 0);
    a.mov_rr(RBX, RAX);               // integer part
    a.cvtsi2sd(1, RAX);
    a.subsd(0, 1);                    // xmm0 = fraction
    a.mov_imm32(RDI, 384);
    a.call_sym("__li_alloc");
    a.mov_rr(R13, RAX);               // desc
    a.lea_disp(R10, R13, 24);
    a.mov_store(R13, 8, R10);
    a.mov_rr(R14, R10);               // cursor
    a.test_rr(R12, R12);
    let l_nosign = a.new_label();
    a.jcc_label(CC_E, l_nosign);
    a.mov_imm32(RAX, 45);
    a.mov_byte_store0(R14, RAX);
    a.add_imm8(R14, 1);
    a.bind_label(l_nosign);

    a.lea_disp(R11, RSP, 64);
    a.mov_rr(RAX, RBX);
    a.mov_imm32(RCX, 10);
    let l_dig = a.new_label();
    a.bind_label(l_dig);
    a.xor_rr(RDX, RDX);
    a.div_r(RCX);
    a.add_imm8(RDX, 48);
    a.sub_imm8(R11, 1);
    a.mov_byte_store0(R11, RDX);
    a.test_rr(RAX, RAX);
    a.jcc_label(CC_NE, l_dig);
    a.mov_rr(RDI, R14);
    a.mov_rr(RSI, R11);
    a.lea_disp(RDX, RSP, 64);
    a.sub_rr(RDX, R11);
    a.call_sym("__li_rt_memcpy");
    a.add_rr(R14, RDX);
    a.mov_imm32(RAX, 46);
    a.mov_byte_store0(R14, RAX);
    a.add_imm8(R14, 1);

    a.mov_imm32(RBX, 12);
    a.mov_imm64(RCX, 0x4024_0000_0000_0000u64 as i64); // 10.0
    a.movq_xmm_r64(1, RCX);
    let l_frac = a.new_label();
    a.bind_label(l_frac);
    a.mulsd(0, 1);
    a.cvttsd2si(RAX, 0);
    a.cvtsi2sd(2, RAX);
    a.subsd(0, 2);
    a.add_imm8(RAX, 48);
    a.mov_byte_store0(R14, RAX);
    a.add_imm8(R14, 1);
    a.sub_imm8(RBX, 1);
    a.jcc_label(CC_NE, l_frac);

    a.mov_rr(R10, R14);
    a.sub_imm8(R10, 12);              // fraction start
    let l_trim_done = a.new_label();
    let l_trim = a.new_label();
    a.bind_label(l_trim);
    a.lea_disp(R11, R10, 1);
    a.cmp_rr(R14, R11);
    a.jcc_label(CC_LE, l_trim_done);
    a.movzx_load8_disp(RAX, R14, -1);
    a.cmp_al_imm(0x30);
    a.jcc_label(CC_NE, l_trim_done);
    a.sub_imm8(R14, 1);
    a.jmp_label(l_trim);
    a.bind_label(l_trim_done);
    a.mov_load(RDX, R13, 8);
    a.mov_rr(RCX, R14);
    a.sub_rr(RCX, RDX);
    a.mov_store(R13, 0, RCX);
    a.mov_store(R13, 16, RCX);
    a.mov_rr(RAX, R13);
    a.jmp_label(l_done);

    a.bind_label(l_special);
    a.mov_rr(RCX, RBX);
    a.mov_imm64(RDX, 0x000f_ffff_ffff_ffffu64 as i64);
    a.and_rr(RCX, RDX);
    a.test_rr(RCX, RCX);
    let l_inf = a.new_label();
    a.jcc_label(CC_E, l_inf);
    a.lea_rip_sym(RAX, &nan_sym);
    a.jmp_label(l_done);
    a.bind_label(l_inf);
    a.test_rr(R12, R12);
    a.jcc_label(CC_NE, l_inf_neg);
    a.lea_rip_sym(RAX, &inf_sym);
    a.jmp_label(l_done);
    a.bind_label(l_inf_neg);
    a.lea_rip_sym(RAX, &ninf_sym);
    a.bind_label(l_done);
    a.add_imm32(RSP, 128);
    a.pop_r(R14); a.pop_r(R13); a.pop_r(R12); a.pop_r(RBX);
    a.ret();
    Ok(())
}

/// 宿主环境、文件、时钟与 TCP 内建原语的原生运行时（全部走 Linux x86-64 系统调用，无 libc）。 | EN: Native runtime for host env, files, clock, and TCP built-ins (all via Linux x86-64 syscalls, no libc).
fn emit_misc_runtime_helpers(a: &mut Assembler) -> Result<(), String> {
    let empty_sym = a.add_string("");

    // cstr(rdi=str_desc) -> rax=以 NUL 结尾的堆拷贝 | EN: cstr(rdi=str_desc) -> rax=NUL-terminated heap copy
    a.define_func("__li_rt_cstr")?;
    a.push_r(RBX); a.push_r(R12);
    a.mov_rr(RBX, RDI);
    a.mov_load(R12, RBX, 0);
    a.mov_rr(RDI, R12);
    a.add_imm8(RDI, 1);
    a.call_sym("__li_alloc");
    a.mov_rr(R10, RAX);
    a.mov_rr(RDI, R10);
    a.mov_load(RSI, RBX, 8);
    a.mov_rr(RDX, R12);
    a.call_sym("__li_rt_memcpy");
    a.lea_disp(R11, R10, 0);
    a.add_rr(R11, R12);
    a.xor_rr(RAX, RAX);
    a.mov_byte_store0(R11, RAX);
    a.mov_rr(RAX, R10);
    a.pop_r(R12); a.pop_r(RBX);
    a.ret();

    // env(rdi=name_desc) -> rax=value_desc（未找到返回空串） | EN: env(rdi=name_desc) -> rax=value_desc (empty string if not found)
    a.define_func("__li_rt_env")?;
    a.push_r(RBX); a.push_r(R12); a.push_r(R13); a.push_r(R14);
    a.mov_rr(R13, RDI);
    a.mov_rr(R12, R14);               // 入口捕获的 envp 指针 | EN: envp pointer captured at entry
    let l_env_next = a.new_label();
    let l_env_step = a.new_label();
    let l_env_empty = a.new_label();
    let l_env_done = a.new_label();
    let l_env_cmp = a.new_label();
    let l_env_after = a.new_label();
    let l_env_scan = a.new_label();
    let l_env_found = a.new_label();
    let l_env_chars = a.new_label();
    let l_env_skip = a.new_label();
    let l_env_store_chars = a.new_label();
    a.bind_label(l_env_next);
    a.mov_load(RBX, R12, 0);
    a.test_rr(RBX, RBX);
    a.jcc_label(CC_E, l_env_empty);
    a.mov_load(R8, R13, 8);
    a.mov_load(R9, R13, 0);
    a.mov_rr(R10, RBX);
    a.bind_label(l_env_cmp);
    a.test_rr(R9, R9);
    a.jcc_label(CC_E, l_env_after);
    a.movzx_load8_0(RAX, R8);
    a.movzx_load8_0(RCX, R10);
    a.cmp_rr(RAX, RCX);
    a.jcc_label(CC_NE, l_env_step);
    a.add_imm8(R8, 1);
    a.add_imm8(R10, 1);
    a.sub_imm8(R9, 1);
    a.jmp_label(l_env_cmp);
    a.bind_label(l_env_after);
    a.movzx_load8_0(RAX, R10);
    a.cmp_al_imm(61);
    a.jcc_label(CC_NE, l_env_step);
    a.add_imm8(R10, 1);
    a.mov_rr(R8, R10);
    a.xor_rr(R9, R9);
    a.bind_label(l_env_scan);
    a.movzx_load8_0(RAX, R8);
    a.test_rr(RAX, RAX);
    a.jcc_label(CC_E, l_env_found);
    a.add_imm8(R8, 1);
    a.add_imm8(R9, 1);
    a.jmp_label(l_env_scan);
    a.bind_label(l_env_found);
    a.mov_rr(RDI, R9);
    a.add_imm8(RDI, 25);
    a.call_sym("__li_alloc");
    a.mov_rr(RBX, RAX);
    a.lea_disp(R11, RBX, 24);
    a.mov_store(RBX, 8, R11);
    a.mov_store(RBX, 0, R9);
    a.mov_rr(R8, R10);
    a.xor_rr(RCX, RCX);
    a.mov_rr(RAX, R9);
    a.test_rr(RAX, RAX);
    a.jcc_label(CC_E, l_env_store_chars);
    a.bind_label(l_env_chars);
    a.movzx_load8_0(RDX, R8);
    a.and_imm8(RDX, 0xC0u8 as i8);
    a.cmp_imm32(RDX, 0x80);
    a.jcc_label(CC_E, l_env_skip);
    a.add_imm8(RCX, 1);
    a.bind_label(l_env_skip);
    a.add_imm8(R8, 1);
    a.sub_imm8(RAX, 1);
    a.jcc_label(CC_NE, l_env_chars);
    a.bind_label(l_env_store_chars);
    a.mov_store(RBX, 16, RCX);
    a.mov_rr(RDI, R11);
    a.mov_rr(RSI, R10);
    a.mov_rr(RDX, R9);
    a.call_sym("__li_rt_memcpy");
    a.mov_rr(RAX, RBX);
    a.jmp_label(l_env_done);
    a.bind_label(l_env_step);
    a.add_imm8(R12, 8);
    a.jmp_label(l_env_next);
    a.bind_label(l_env_empty);
    a.lea_rip_sym(RAX, &empty_sym);
    a.bind_label(l_env_done);
    a.pop_r(R14); a.pop_r(R13); a.pop_r(R12); a.pop_r(RBX);
    a.ret();

    // read_file(rdi=path_desc) -> rax=desc（最多读取 1MiB；失败返回空串） | EN: read_file(rdi=path_desc) -> rax=desc (reads at most 1 MiB; empty string on failure)
    a.define_func("__li_rt_read_file")?;
    a.push_r(RBX); a.push_r(R12); a.push_r(R13); a.push_r(R14);
    a.call_sym("__li_rt_cstr");
    a.mov_rr(R12, RAX);               // path cstr
    a.mov_imm32(RAX, 257);            // openat
    a.mov_imm64(RDI, -100i64);
    a.mov_rr(RSI, R12);
    a.xor_rr(RDX, RDX);               // O_RDONLY
    a.xor_rr(R10, R10);
    a.syscall();
    a.test_rr(RAX, RAX);
    let l_rf_empty = a.new_label();
    let l_rf_done = a.new_label();
    a.jcc_label(CC_L, l_rf_empty);
    a.mov_rr(RBX, RAX);               // fd
    a.mov_imm32(RDI, 1048600);        // 24 + 1MiB
    a.call_sym("__li_alloc");
    a.mov_rr(R13, RAX);
    a.lea_disp(R11, R13, 24);
    a.mov_store(R13, 8, R11);
    a.xor_rr(R12, R12);               // total
    let l_rf_read = a.new_label();
    let l_rf_done_read = a.new_label();
    a.bind_label(l_rf_read);
    a.xor_rr(RAX, RAX);               // read
    a.mov_rr(RDI, RBX);
    a.mov_load(RSI, R13, 8);
    a.add_rr(RSI, R12);
    a.mov_imm32(RDX, 1048576);
    a.sub_rr(RDX, R12);
    a.test_rr(RDX, RDX);
    a.jcc_label(CC_E, l_rf_done_read);
    a.syscall();
    a.test_rr(RAX, RAX);
    a.jcc_label(CC_LE, l_rf_done_read);
    a.add_rr(R12, RAX);
    a.cmp_imm32(R12, 1048576);
    a.jcc_label(CC_L, l_rf_read);
    a.bind_label(l_rf_done_read);
    a.mov_imm32(RAX, 3);
    a.mov_rr(RDI, RBX);
    a.syscall();
    a.mov_store(R13, 0, R12);
    a.mov_load(R8, R13, 8);
    a.mov_rr(RCX, R12);
    a.xor_rr(RAX, RAX);
    a.test_rr(RCX, RCX);
    let l_rf_chars_done = a.new_label();
    a.jcc_label(CC_E, l_rf_chars_done);
    let l_rf_chars = a.new_label();
    let l_rf_skip = a.new_label();
    a.bind_label(l_rf_chars);
    a.movzx_load8_0(RDX, R8);
    a.mov_rr(R9, RDX);
    a.and_imm8(R9, 0xC0u8 as i8);
    a.cmp_imm32(R9, 0x80);
    a.jcc_label(CC_E, l_rf_skip);
    a.add_imm8(RAX, 1);
    a.bind_label(l_rf_skip);
    a.add_imm8(R8, 1);
    a.sub_imm8(RCX, 1);
    a.jcc_label(CC_NE, l_rf_chars);
    a.bind_label(l_rf_chars_done);
    a.mov_store(R13, 16, RAX);
    a.mov_rr(RAX, R13);
    a.jmp_label(l_rf_done);
    a.bind_label(l_rf_empty);
    a.lea_rip_sym(RAX, &empty_sym);
    a.bind_label(l_rf_done);
    a.pop_r(R14); a.pop_r(R13); a.pop_r(R12); a.pop_r(RBX);
    a.ret();

    // write_file(rdi=path_desc, rsi=data_desc) -> rax=0/-1
    a.define_func("__li_rt_write_file")?;
    a.push_r(RBX); a.push_r(R12); a.push_r(R13); a.push_r(R14);
    a.mov_rr(R13, RSI);               // data desc
    a.call_sym("__li_rt_cstr");
    a.mov_rr(R12, RAX);
    a.mov_imm32(RAX, 257);
    a.mov_imm64(RDI, -100i64);
    a.mov_rr(RSI, R12);
    a.mov_imm32(RDX, 577);            // O_WRONLY|O_CREAT|O_TRUNC
    a.mov_imm32(R10, 420);            // 0644
    a.syscall();
    a.test_rr(RAX, RAX);
    let l_wf_fail = a.new_label();
    let l_wf_done = a.new_label();
    a.jcc_label(CC_L, l_wf_fail);
    a.mov_rr(RBX, RAX);
    a.mov_imm32(RAX, 1);
    a.mov_rr(RDI, RBX);
    a.mov_load(RSI, R13, 8);
    a.mov_load(RDX, R13, 0);
    a.syscall();
    a.test_rr(RAX, RAX);
    let l_wf_close_fail = a.new_label();
    let l_wf_close = a.new_label();
    a.jcc_label(CC_L, l_wf_close_fail);
    a.xor_rr(R12, R12);
    a.jmp_label(l_wf_close);
    a.bind_label(l_wf_close_fail);
    a.mov_imm64(R12, -1i64);
    a.bind_label(l_wf_close);
    a.mov_imm32(RAX, 3);
    a.mov_rr(RDI, RBX);
    a.syscall();
    a.mov_rr(RAX, R12);
    a.jmp_label(l_wf_done);
    a.bind_label(l_wf_fail);
    a.mov_imm64(RAX, -1i64);
    a.bind_label(l_wf_done);
    a.pop_r(R14); a.pop_r(R13); a.pop_r(R12); a.pop_r(RBX);
    a.ret();

    // time_ms() -> rax=Unix 毫秒 | EN: time_ms() -> rax=Unix milliseconds
    a.define_func("__li_rt_time_ms")?;
    a.sub_imm32(RSP, 16);
    a.mov_imm32(RAX, 228);            // clock_gettime
    a.xor_rr(RDI, RDI);               // CLOCK_REALTIME
    a.mov_rr(RSI, RSP);
    a.syscall();
    a.test_rr(RAX, RAX);
    let l_tm_zero = a.new_label();
    let l_tm_done = a.new_label();
    a.jcc_label(CC_L, l_tm_zero);
    a.mov_load(RAX, RSP, 0);
    a.mov_imm32(RCX, 1000);
    a.imul_rr(RAX, RCX);
    a.mov_rr(R8, RAX);
    a.mov_load(RAX, RSP, 8);
    a.xor_rr(RDX, RDX);
    a.mov_imm32(RCX, 1000000);
    a.div_r(RCX);
    a.add_rr(RAX, R8);
    a.jmp_label(l_tm_done);
    a.bind_label(l_tm_zero);
    a.xor_rr(RAX, RAX);
    a.bind_label(l_tm_done);
    a.add_imm32(RSP, 16);
    a.ret();

    // tcp_connect(rdi=host_desc, rsi=port) -> rax=fd/-1（支持点分 IPv4 与 localhost→127.0.0.1） | EN: tcp_connect(rdi=host_desc, rsi=port) -> rax=fd/-1 (supports dotted IPv4 and localhost->127.0.0.1)
    a.define_func("__li_rt_tcp_connect")?;
    a.push_r(RBX); a.push_r(R12); a.push_r(R13); a.push_r(R14);
    a.sub_imm32(RSP, 32);
    a.xor_rr(RAX, RAX);
    a.mov_store(RSP, 0, RAX);
    a.mov_store(RSP, 8, RAX);
    a.mov_rr(R12, RSI);               // port
    a.mov_load(R8, RDI, 8);           // host ptr
    a.mov_load(R9, RDI, 0);           // host len
    a.xor_rr(RBX, RBX);               // addr accumulator
    a.xor_rr(R11, R11);               // octet value
    a.xor_rr(R10, R10);               // octet count
    let l_tc_loop = a.new_label();
    let l_tc_digit = a.new_label();
    let l_tc_dot = a.new_label();
    let l_tc_check_dot = a.new_label();
    let l_tc_advance = a.new_label();
    let l_tc_finish = a.new_label();
    let l_tc_fallback = a.new_label();
    let l_tc_store = a.new_label();
    let l_tc_fail = a.new_label();
    let l_tc_done = a.new_label();
    a.bind_label(l_tc_loop);
    a.test_rr(R9, R9);
    a.jcc_label(CC_E, l_tc_finish);
    a.movzx_load8_0(RAX, R8);
    a.cmp_al_imm(0x30);
    a.jcc_label(CC_L, l_tc_fallback);
    a.cmp_al_imm(0x39);
    a.jcc_label(CC_G, l_tc_check_dot);
    a.bind_label(l_tc_digit);
    a.sub_imm8(RAX, 48);
    a.mov_imm32(RCX, 10);
    a.imul_rr(R11, RCX);
    a.add_rr(R11, RAX);
    a.jmp_label(l_tc_advance);
    a.bind_label(l_tc_check_dot);
    a.cmp_al_imm(0x2E);
    a.jcc_label(CC_NE, l_tc_fallback);
    a.bind_label(l_tc_dot);
    a.shl_imm8(RBX, 8);
    a.or_rr(RBX, R11);
    a.xor_rr(R11, R11);
    a.add_imm8(R10, 1);
    a.bind_label(l_tc_advance);
    a.add_imm8(R8, 1);
    a.sub_imm8(R9, 1);
    a.jmp_label(l_tc_loop);
    a.bind_label(l_tc_finish);
    a.shl_imm8(RBX, 8);
    a.or_rr(RBX, R11);
    a.add_imm8(R10, 1);
    a.cmp_imm32(R10, 4);
    a.jcc_label(CC_NE, l_tc_fallback);
    a.mov_rr(RAX, RBX);
    a.bswap32(RAX);
    a.mov_rr(RDX, RAX);
    a.jmp_label(l_tc_store);
    a.bind_label(l_tc_fallback);
    a.mov_imm32(RDX, 0x0100007f);     // 127.0.0.1（网络字节序） | EN: 127.0.0.1 (network byte order)
    a.bind_label(l_tc_store);
    a.mov_store32(RSP, 4, RDX);
    // 首个 dword：family=2 与网络字节序端口（port 16 位交换） | EN: First dword: family=2 and network-byte-order port (16-bit port swap)
    a.mov_rr(RAX, R12);
    a.bswap32(RAX);
    a.shr_imm8(RAX, 16);
    a.shl_imm8(RAX, 16);
    a.mov_imm32(RCX, 2);
    a.or_rr(RAX, RCX);
    a.mov_store32(RSP, 0, RAX);
    a.mov_imm32(RAX, 41);             // socket
    a.mov_imm32(RDI, 2);              // AF_INET
    a.mov_imm32(RSI, 1);              // SOCK_STREAM
    a.xor_rr(RDX, RDX);
    a.syscall();
    a.test_rr(RAX, RAX);
    a.jcc_label(CC_L, l_tc_fail);
    a.mov_rr(RBX, RAX);
    a.mov_imm32(RAX, 42);             // connect
    a.mov_rr(RDI, RBX);
    a.mov_rr(RSI, RSP);
    a.mov_imm32(RDX, 16);
    a.syscall();
    a.test_rr(RAX, RAX);
    let l_tc_conn_fail = a.new_label();
    a.jcc_label(CC_L, l_tc_conn_fail);
    a.mov_rr(RAX, RBX);
    a.jmp_label(l_tc_done);
    a.bind_label(l_tc_conn_fail);
    a.mov_imm32(RAX, 3);
    a.mov_rr(RDI, RBX);
    a.syscall();
    a.bind_label(l_tc_fail);
    a.mov_imm64(RAX, -1i64);
    a.bind_label(l_tc_done);
    a.add_imm32(RSP, 32);
    a.pop_r(R14); a.pop_r(R13); a.pop_r(R12); a.pop_r(RBX);
    a.ret();

    // tcp_send(rdi=fd, rsi=str_desc) -> rax=写入字节数/-1 | EN: tcp_send(rdi=fd, rsi=str_desc) -> rax=bytes written/-1
    a.define_func("__li_rt_tcp_send")?;
    a.mov_load(RDX, RSI, 0);
    a.mov_load(RSI, RSI, 8);
    a.mov_imm32(RAX, 1);
    a.syscall();
    a.test_rr(RAX, RAX);
    let l_ts_done = a.new_label();
    a.jcc_label(CC_GE, l_ts_done);
    a.mov_imm64(RAX, -1i64);
    a.bind_label(l_ts_done);
    a.ret();

    // tcp_recv(rdi=fd, rsi=max) -> rax=str_desc（EOF/失败返回空串） | EN: tcp_recv(rdi=fd, rsi=max) -> rax=str_desc (empty string on EOF/failure)
    a.define_func("__li_rt_tcp_recv")?;
    a.push_r(RBX); a.push_r(R12); a.push_r(R13); a.push_r(R14);
    a.mov_rr(R12, RDI);
    a.mov_rr(RBX, RSI);
    let l_tr_empty = a.new_label();
    let l_tr_done = a.new_label();
    a.test_rr(RBX, RBX);
    a.jcc_label(CC_LE, l_tr_empty);
    a.mov_rr(RDI, RBX);
    a.add_imm8(RDI, 25);
    a.call_sym("__li_alloc");
    a.mov_rr(R13, RAX);
    a.lea_disp(R11, R13, 24);
    a.mov_store(R13, 8, R11);
    a.xor_rr(RAX, RAX);
    a.mov_rr(RDI, R12);
    a.mov_rr(RSI, R11);
    a.mov_rr(RDX, RBX);
    a.syscall();
    a.test_rr(RAX, RAX);
    a.jcc_label(CC_LE, l_tr_empty);
    a.mov_store(R13, 0, RAX);
    a.mov_store(R13, 16, RAX);
    a.mov_rr(RAX, R13);
    a.jmp_label(l_tr_done);
    a.bind_label(l_tr_empty);
    a.lea_rip_sym(RAX, &empty_sym);
    a.bind_label(l_tr_done);
    a.pop_r(R14); a.pop_r(R13); a.pop_r(R12); a.pop_r(RBX);
    a.ret();

    // tcp_close(rdi=fd) -> rax=0/-1
    a.define_func("__li_rt_tcp_close")?;
    a.mov_rr(R10, RDI);
    a.test_rr(R10, R10);
    let l_tcl_fail = a.new_label();
    let l_tcl_done = a.new_label();
    a.jcc_label(CC_L, l_tcl_fail);
    a.mov_imm32(RAX, 3);
    a.mov_rr(RDI, R10);
    a.syscall();
    a.test_rr(RAX, RAX);
    a.jcc_label(CC_L, l_tcl_fail);
    a.xor_rr(RAX, RAX);
    a.jmp_label(l_tcl_done);
    a.bind_label(l_tcl_fail);
    a.mov_imm64(RAX, -1i64);
    a.bind_label(l_tcl_done);
    a.ret();
    Ok(())
}

fn compile_function(a: &mut Assembler, f: &LirFunc) -> Result<(), String> {
    let fail = |what: &str| format!("原生后端 M2 子集暂不支持 {}（函数 {}）", what, f.sym);
    a.define_func(&f.sym)?;
    // 序言：push rbp; mov rbp, rsp; sub rsp, frame（frame 为 16 的倍数） | EN: Prologue: push rbp; mov rbp, rsp; sub rsp, frame (frame is a multiple of 16)
    a.push_rbp();
    a.mov_rbp_rsp();
    let frame = ((f.vreg_count as usize * 8 + 15) / 16 * 16) as i32;
    if frame > 0 {
        if frame > 1_000_000 {
            return Err(fail("栈帧大于 1MB"));
        }
        a.sub_imm32(RSP, frame);
    }
    // System V 整数参数寄存器（本后端最多 6 个参数） | EN: System V integer argument registers (six register args, later args on stack)
    const ARG_REGS: [u8; 6] = [RDI, RSI, RDX, RCX, R8, R9];
    for i in 0..f.params.len() {
        if i < 6 {
            a.mov_store(RBP, slot_off(i as u32), ARG_REGS[i]);
        } else {
            // 第 7 个及之后的整数参数位于 [rbp+16] 起（返回地址 rbp+8 之后）。 | EN: The 7th and later integer arguments start at [rbp+16] (after the return address at rbp+8).
            a.mov_load(RAX, RBP, 16 + ((i - 6) as i32) * 8);
            a.mov_store(RBP, slot_off(i as u32), RAX);
        }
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
                    LBinOp::AddStr => {
                        a.mov_rr(RDI, RAX);
                        a.mov_rr(RSI, RCX);
                        a.call_sym("__li_rt_str_concat");
                    }
                    LBinOp::EqStr | LBinOp::NeStr => {
                        a.mov_rr(RDI, RAX);
                        a.mov_rr(RSI, RCX);
                        a.call_sym("__li_rt_str_eq");
                        if matches!(op, LBinOp::NeStr) {
                            a.mov_imm32(RCX, 1);
                            a.xor_rr(RAX, RCX);
                        }
                    }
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
                                // ZF=1 且 PF=0（排除 NaN） | EN: ZF=1 and PF=0 (excludes NaN)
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
                const ARG_REGS: [u8; 6] = [RDI, RSI, RDX, RCX, R8, R9];
                let extra = args.len().saturating_sub(6);
                // System V：第 7 个及之后参数由调用者从右到左压栈； | EN: System V: the 7th and later arguments are pushed right-to-left by the caller;
                // 若额外参数个数为奇数，先补 8 字节保证 call 前 rsp 16 字节对齐。 | EN: If the number of extra arguments is odd, add 8 bytes so rsp is 16-byte aligned before call.
                let pad = if extra % 2 == 1 { 8 } else { 0 };
                if pad > 0 {
                    a.sub_imm32(RSP, 8);
                }
                for arg in args.iter().skip(6).rev() {
                    a.mov_load(RAX, RBP, slot_off(*arg));
                    a.push_r(RAX);
                }
                for (i, arg) in args.iter().take(6).enumerate() {
                    a.mov_load(ARG_REGS[i], RBP, slot_off(*arg));
                }
                a.call_sym(func);
                if extra > 0 || pad > 0 {
                    a.add_imm32(RSP, (extra * 8 + pad) as i32);
                }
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
                        if name == "__panic" {
                            let prefix = a.add_string("panic: ");
                            emit_write_desc(a, &prefix, 2);
                        }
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
                    "__str_byte" => {
                        if args.len() != 2 { return Err(fail("内建原语参数个数")); }
                        a.mov_load(R10, RBP, slot_off(args[0]));
                        a.mov_load(R10, R10, 8);
                        a.mov_load(RAX, RBP, slot_off(args[1]));
                        a.add_rr(R10, RAX);
                        a.movzx_load8_0(RAX, R10);
                        if let Some(d) = dst { a.mov_store(RBP, slot_off(*d), RAX); }
                    }
                    "__str_slice" => {
                        if args.len() != 3 { return Err(fail("内建原语参数个数")); }
                        a.mov_load(RDI, RBP, slot_off(args[0]));
                        a.mov_load(RSI, RBP, slot_off(args[1]));
                        a.mov_load(RDX, RBP, slot_off(args[2]));
                        a.call_sym("__li_rt_str_slice");
                        if let Some(d) = dst { a.mov_store(RBP, slot_off(*d), RAX); }
                    }
                    "__str_ord" => {
                        if args.len() != 2 { return Err(fail("内建原语参数个数")); }
                        a.mov_load(RDI, RBP, slot_off(args[0]));
                        a.mov_load(RSI, RBP, slot_off(args[1]));
                        a.call_sym("__li_rt_str_ord");
                        if let Some(d) = dst { a.mov_store(RBP, slot_off(*d), RAX); }
                    }
                    "__str_from_i64" => {
                        if args.len() != 1 { return Err(fail("内建原语参数个数")); }
                        a.mov_load(RDI, RBP, slot_off(args[0]));
                        a.call_sym("__li_rt_str_from_i64");
                        if let Some(d) = dst { a.mov_store(RBP, slot_off(*d), RAX); }
                    }
                    "__println_f64" => {
                        if args.len() != 1 { return Err(fail("内建原语参数个数")); }
                        a.mov_load(RDI, RBP, slot_off(args[0]));
                        a.call_sym("__li_rt_format_f64");
                        a.mov_rr(R10, RAX);
                        a.mov_load(RDX, R10, 0);
                        a.mov_load(RSI, R10, 8);
                        a.mov_imm32(RDI, 1);
                        a.mov_imm32(RAX, 1);
                        a.syscall();
                        let nl = a.add_string("\n");
                        emit_write_desc(a, &nl, 1);
                        if let Some(d) = dst { a.mov_imm32(RAX, 0); a.mov_store(RBP, slot_off(*d), RAX); }
                    }
                    "__str_from_f64" => {
                        if args.len() != 1 { return Err(fail("内建原语参数个数")); }
                        a.mov_load(RDI, RBP, slot_off(args[0]));
                        a.call_sym("__li_rt_format_f64");
                        if let Some(d) = dst { a.mov_store(RBP, slot_off(*d), RAX); }
                    }
                    "__target" => {
                        let sym = a.add_string("x86_64-unknown-linux-gnu");
                        a.lea_rip_sym(RAX, &sym);
                        if let Some(d) = dst { a.mov_store(RBP, slot_off(*d), RAX); }
                    }
                    "__stage" => {
                        if let Some(d) = dst { a.mov_imm32(RAX, 1); a.mov_store(RBP, slot_off(*d), RAX); }
                    }
                    "__env" => {
                        if args.len() != 1 { return Err(fail("内建原语参数个数")); }
                        a.mov_load(RDI, RBP, slot_off(args[0]));
                        a.call_sym("__li_rt_env");
                        if let Some(d) = dst { a.mov_store(RBP, slot_off(*d), RAX); }
                    }
                    "__sys_read_file" => {
                        if args.len() != 1 { return Err(fail("内建原语参数个数")); }
                        a.mov_load(RDI, RBP, slot_off(args[0]));
                        a.call_sym("__li_rt_read_file");
                        if let Some(d) = dst { a.mov_store(RBP, slot_off(*d), RAX); }
                    }
                    "__sys_write_file" => {
                        if args.len() != 2 { return Err(fail("内建原语参数个数")); }
                        a.mov_load(RDI, RBP, slot_off(args[0]));
                        a.mov_load(RSI, RBP, slot_off(args[1]));
                        a.call_sym("__li_rt_write_file");
                        if let Some(d) = dst { a.mov_store(RBP, slot_off(*d), RAX); }
                    }
                    "__sys_time_ms" => {
                        a.call_sym("__li_rt_time_ms");
                        if let Some(d) = dst { a.mov_store(RBP, slot_off(*d), RAX); }
                    }
                    "__tcp_connect" => {
                        if args.len() != 2 { return Err(fail("内建原语参数个数")); }
                        a.mov_load(RDI, RBP, slot_off(args[0]));
                        a.mov_load(RSI, RBP, slot_off(args[1]));
                        a.call_sym("__li_rt_tcp_connect");
                        if let Some(d) = dst { a.mov_store(RBP, slot_off(*d), RAX); }
                    }
                    "__tcp_send" => {
                        if args.len() != 2 { return Err(fail("内建原语参数个数")); }
                        a.mov_load(RDI, RBP, slot_off(args[0]));
                        a.mov_load(RSI, RBP, slot_off(args[1]));
                        a.call_sym("__li_rt_tcp_send");
                        if let Some(d) = dst { a.mov_store(RBP, slot_off(*d), RAX); }
                    }
                    "__tcp_recv" => {
                        if args.len() != 2 { return Err(fail("内建原语参数个数")); }
                        a.mov_load(RDI, RBP, slot_off(args[0]));
                        a.mov_load(RSI, RBP, slot_off(args[1]));
                        a.call_sym("__li_rt_tcp_recv");
                        if let Some(d) = dst { a.mov_store(RBP, slot_off(*d), RAX); }
                    }
                    "__tcp_close" => {
                        if args.len() != 1 { return Err(fail("内建原语参数个数")); }
                        a.mov_load(RDI, RBP, slot_off(args[0]));
                        a.call_sym("__li_rt_tcp_close");
                        if let Some(d) = dst { a.mov_store(RBP, slot_off(*d), RAX); }
                    }
                    "__test_begin" => {
                        if args.len() != 1 { return Err(fail("内建原语参数个数")); }
                        let pre = a.add_string("[测试] ");
                        emit_write_desc(a, &pre, 1);
                        a.mov_load(R10, RBP, slot_off(args[0]));
                        a.mov_load(RDX, R10, 0);
                        a.mov_load(RSI, R10, 8);
                        a.mov_imm32(RDI, 1);
                        a.mov_imm32(RAX, 1);
                        a.syscall();
                        let suf = a.add_string(" ... ");
                        emit_write_desc(a, &suf, 1);
                        if let Some(d) = dst { a.mov_imm32(RAX, 0); a.mov_store(RBP, slot_off(*d), RAX); }
                    }
                    "__test_end" => {
                        let ok = a.add_string("通过\n");
                        emit_write_desc(a, &ok, 1);
                        if let Some(d) = dst { a.mov_imm32(RAX, 0); a.mov_store(RBP, slot_off(*d), RAX); }
                    }
                    other => return Err(fail(&format!("内建原语 `{}`", other))),
                }
            }
            LInst::ArrNew { dst, len } => {
                a.mov_load(RDI, RBP, slot_off(*len));
                a.call_sym("__li_rt_arr_new");
                a.mov_store(RBP, slot_off(*dst), RAX);
            }
            LInst::ArrLit { dst, items } => {
                a.mov_imm32(RDI, items.len() as u32);
                a.call_sym("__li_rt_arr_new");
                a.mov_rr(R10, RAX);            // desc
                a.mov_load(R11, R10, 8);       // data_ptr
                for (i, iv) in items.iter().enumerate() {
                    a.mov_load(RAX, RBP, slot_off(*iv));
                    a.mov_store(R11, (i as i32) * 8, RAX);
                }
                a.mov_store(RBP, slot_off(*dst), R10);
            }
            LInst::ArrGet { dst, arr, idx } => {
                a.mov_load(R10, RBP, slot_off(*arr));
                a.mov_load(R10, R10, 8);       // data_ptr
                a.mov_load(RAX, RBP, slot_off(*idx));
                a.shl_imm8(RAX, 3);
                a.add_rr(R10, RAX);
                a.mov_load(RAX, R10, 0);
                a.mov_store(RBP, slot_off(*dst), RAX);
            }
            LInst::ArrSet { arr, idx, val } => {
                a.mov_load(R10, RBP, slot_off(*arr));
                a.mov_load(R10, R10, 8);
                a.mov_load(R11, RBP, slot_off(*idx));
                a.shl_imm8(R11, 3);
                a.add_rr(R10, R11);
                a.mov_load(RAX, RBP, slot_off(*val));
                a.mov_store(R10, 0, RAX);
            }
            LInst::ArrLen { dst, arr } => {
                a.mov_load(R10, RBP, slot_off(*arr));
                a.mov_load(RAX, R10, 0);
                a.mov_store(RBP, slot_off(*dst), RAX);
            }
            LInst::ArrPush { arr, val } => {
                a.mov_load(RDI, RBP, slot_off(*arr));
                a.mov_load(RSI, RBP, slot_off(*val));
                a.call_sym("__li_rt_arr_push");
            }
            LInst::ArrPop { dst, arr } => {
                a.mov_load(RDI, RBP, slot_off(*arr));
                a.call_sym("__li_rt_arr_pop");
                a.mov_store(RBP, slot_off(*dst), RAX);
            }
            LInst::ArrClone { dst, arr } => {
                a.mov_load(RDI, RBP, slot_off(*arr));
                a.call_sym("__li_rt_arr_clone");
                a.mov_store(RBP, slot_off(*dst), RAX);
            }
            LInst::StructNew { dst, fields, .. } => {
                a.mov_imm32(RDI, (fields.len() as u32) * 8);
                a.call_sym("__li_alloc");
                a.mov_rr(R10, RAX);
                for (i, fv) in fields.iter().enumerate() {
                    a.mov_load(RAX, RBP, slot_off(*fv));
                    a.mov_store(R10, (i as i32) * 8, RAX);
                }
                a.mov_store(RBP, slot_off(*dst), R10);
            }
            LInst::FieldGet { dst, st, idx, .. } => {
                a.mov_load(R10, RBP, slot_off(*st));
                a.mov_load(RAX, R10, (*idx as i32) * 8);
                a.mov_store(RBP, slot_off(*dst), RAX);
            }
            LInst::FieldSet { st, idx, val, .. } => {
                a.mov_load(R10, RBP, slot_off(*st));
                a.mov_load(RAX, RBP, slot_off(*val));
                a.mov_store(R10, (*idx as i32) * 8, RAX);
            }
            LInst::StrClone { dst, s: src } => {
                a.mov_load(RAX, RBP, slot_off(*src));
                a.mov_store(RBP, slot_off(*dst), RAX);
            }
            LInst::StrLen { dst, s: src } => {
                a.mov_load(RAX, RBP, slot_off(*src));
                a.mov_load(RAX, RAX, 16);
                a.mov_store(RBP, slot_off(*dst), RAX);
            }
            LInst::StrByte { dst, s: src, idx } => {
                a.mov_load(R10, RBP, slot_off(*src));
                a.mov_load(R10, R10, 8);
                a.mov_load(RAX, RBP, slot_off(*idx));
                a.add_rr(R10, RAX);
                a.movzx_load8_0(RAX, R10);
                a.mov_store(RBP, slot_off(*dst), RAX);
            }
            LInst::StrSlice { dst, s: src, start, end } => {
                a.mov_load(RDI, RBP, slot_off(*src));
                a.mov_load(RSI, RBP, slot_off(*start));
                a.mov_load(RDX, RBP, slot_off(*end));
                a.call_sym("__li_rt_str_slice");
                a.mov_store(RBP, slot_off(*dst), RAX);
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
        }
    }
    Ok(())
}
