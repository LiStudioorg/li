//! # li-runtime
//!
//! “李 / li”语言 freestanding x86-64 Linux 运行时。
//!
//! 本 crate 直接生成机器码字节，不依赖任何汇编器：
//! - `_start`：对齐栈、调用入口符号 `主`、以其 `rax` 低 8 位作为
//!   `exit_group`/`exit` 退出码；
//! - `__li_write_str(ptr, len)`：`write(1, ptr, len)` 输出 UTF-8 字节到 stdout；
//! - `__li_print_i64(value)`：把有符号 64 位整数格式化为十进制 ASCII 后写到 stdout；
//! - `__li_assert_fail(ptr, len)`：写消息到 stderr（fd 2），然后以 1 退出；
//! - `__li_exit(code)`：`exit_group(code)`（带回退 `exit`）。
//!
//! 所有辅助函数遵循 System V AMD64 调用约定（参数 rdi/rsi/…，返回 rax），
//! 并不修改被调用者保存寄存器。

use std::collections::HashMap;

/// 运行时机器码中的外部重定位（当前仅 32 位相对调用）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeRelocation {
    /// 需要写入 rel32 的字节偏移（相对代码段起始）。
    pub offset: usize,
    /// 目标符号名。
    pub symbol: String,
    /// 附加常数。
    pub addend: i64,
}

/// 运行时导出的符号。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeSymbol {
    /// 符号名。
    pub name: String,
    /// 符号在代码段内的字节偏移。
    pub offset: usize,
}

/// 运行时目标代码对象。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeObject {
    /// 机器码字节。
    pub code: Vec<u8>,
    /// 导出符号表。
    pub symbols: Vec<RuntimeSymbol>,
    /// 需要链接器解析的重定位。
    pub relocations: Vec<RuntimeRelocation>,
}

struct Builder {
    code: Vec<u8>,
    labels: HashMap<&'static str, usize>,
    branches: Vec<(usize, &'static str)>,
    relocations: Vec<RuntimeRelocation>,
}

impl Builder {
    fn new() -> Self {
        Self {
            code: Vec::new(),
            labels: HashMap::new(),
            branches: Vec::new(),
            relocations: Vec::new(),
        }
    }

    fn raw(&mut self, bytes: &[u8]) {
        self.code.extend_from_slice(bytes);
    }

    fn label(&mut self, name: &'static str) {
        self.labels.insert(name, self.code.len());
    }

    /// 发出 `0F 8x rel32` 条件跳转（`cc` 为 0x84=jz、0x85=jnz、0x89=jns）。
    fn jcc_rel32(&mut self, cc: u8, target: &'static str) {
        self.raw(&[0x0F, cc]);
        let disp_offset = self.code.len();
        self.raw(&[0, 0, 0, 0]);
        self.branches.push((disp_offset, target));
    }

    /// 发出 `E9 rel32` 无条件相对跳转（目标为内部标签）。
    fn jmp(&mut self, target: &'static str) {
        self.raw(&[0xE9]);
        let disp_offset = self.code.len();
        self.raw(&[0, 0, 0, 0]);
        self.branches.push((disp_offset, target));
    }

    /// 发出 `E8 rel32` 调用外部符号。
    fn call_external(&mut self, symbol: &str) {
        self.raw(&[0xE8]);
        let disp_offset = self.code.len();
        self.raw(&[0, 0, 0, 0]);
        self.relocations.push(RuntimeRelocation {
            offset: disp_offset,
            symbol: symbol.to_string(),
            addend: 0,
        });
    }

    fn rip_disp(&mut self, prefix: &[u8], label: &'static str) {
        self.raw(prefix);
        let disp_offset = self.code.len();
        self.raw(&[0, 0, 0, 0]);
        self.branches.push((disp_offset, label));
    }

    fn finish(mut self) -> (Vec<u8>, Vec<RuntimeRelocation>) {
        for (disp_offset, target) in self.branches {
            let target_offset = *self
                .labels
                .get(target)
                .unwrap_or_else(|| panic!("内部运行时标签缺失: {target}"));
            let next = disp_offset + 4;
            let displacement = target_offset as i64 - next as i64;
            let bytes = (displacement as i32).to_le_bytes();
            self.code[disp_offset..disp_offset + 4].copy_from_slice(&bytes);
        }
        (self.code, self.relocations)
    }
}

/// 生成 M1 运行时对象；`main_symbol` 通常是 `"主"`。
pub fn runtime_object(main_symbol: &str) -> RuntimeObject {
    let mut symbols = Vec::new();
    let mut code = Vec::new();
    let mut relocations = Vec::new();

    // ------------------------------------------------------------------
    // _start
    // ------------------------------------------------------------------
    let mut start = Builder::new();
    start.raw(&[0x31, 0xED]); // xor ebp, ebp
    start.raw(&[0x48, 0x83, 0xE4, 0xF0]); // and rsp, -16
    start.call_external(main_symbol); // call 主
    start.raw(&[0x48, 0x89, 0xC7]); // mov rdi, rax（退出码）
    start.raw(&[0xB8, 0xE7, 0x00, 0x00, 0x00]); // mov eax, 231 (exit_group)
    start.raw(&[0x0F, 0x05]); // syscall
    start.raw(&[0xB8, 0x3C, 0x00, 0x00, 0x00]); // mov eax, 60 (exit，回退)
    start.raw(&[0x0F, 0x05]); // syscall
    let (start_code, start_relocs) = start.finish();
    symbols.push(RuntimeSymbol {
        name: "_start".to_string(),
        offset: 0,
    });
    code.extend_from_slice(&start_code);
    relocations.extend(start_relocs);

    // ------------------------------------------------------------------
    // __li_write_str(rdi=ptr, rsi=len) -> write(1, ptr, len)
    // ------------------------------------------------------------------
    let write_str_offset = code.len();
    symbols.push(RuntimeSymbol {
        name: "__li_write_str".to_string(),
        offset: write_str_offset,
    });
    code.extend_from_slice(&[
        0x48, 0x89, 0xF2, // mov rdx, rsi
        0x48, 0x89, 0xFE, // mov rsi, rdi
        0xBF, 0x01, 0x00, 0x00, 0x00, // mov edi, 1
        0xB8, 0x01, 0x00, 0x00, 0x00, // mov eax, 1 (write)
        0x0F, 0x05, // syscall
        0xC3, // ret
    ]);

    // ------------------------------------------------------------------
    // __li_print_i64(rdi=value) -> 十进制打印到 stdout
    // ------------------------------------------------------------------
    let print_i64_offset = code.len();
    symbols.push(RuntimeSymbol {
        name: "__li_print_i64".to_string(),
        offset: print_i64_offset,
    });
    let mut print = Builder::new();
    print.raw(&[0x48, 0x83, 0xEC, 0x20]); // sub rsp, 32
    print.raw(&[0x48, 0x89, 0xF8]); // mov rax, rdi
    print.raw(&[0x41, 0xBA, 0x00, 0x00, 0x00, 0x00]); // mov r10d, 0
    print.raw(&[0x48, 0x85, 0xC0]); // test rax, rax
    print.jcc_rel32(0x89, "not_neg"); // jns not_neg
    print.raw(&[0x41, 0xBA, 0x01, 0x00, 0x00, 0x00]); // mov r10d, 1
    print.raw(&[0x48, 0xF7, 0xD8]); // neg rax
    print.label("not_neg");
    print.raw(&[0x4C, 0x8D, 0x44, 0x24, 0x20]); // lea r8, [rsp+0x20]（缓冲区末尾）
    print.raw(&[0x4D, 0x89, 0xC1]); // mov r9, r8（记录末尾用于计算长度）
    print.raw(&[0x48, 0xC7, 0xC1, 0x0A, 0x00, 0x00, 0x00]); // mov rcx, 10
    print.label("digit_loop");
    print.raw(&[0x31, 0xD2]); // xor edx, edx
    print.raw(&[0x48, 0xF7, 0xF1]); // div rcx
    print.raw(&[0x80, 0xC2, 0x30]); // add dl, '0'
    print.raw(&[0x49, 0xFF, 0xC8]); // dec r8
    print.raw(&[0x41, 0x88, 0x10]); // mov byte [r8], dl
    print.raw(&[0x48, 0x85, 0xC0]); // test rax, rax
    print.jcc_rel32(0x85, "digit_loop"); // jnz digit_loop
    print.raw(&[0x45, 0x85, 0xD2]); // test r10d, r10d
    print.jcc_rel32(0x84, "no_sign"); // jz no_sign
    print.raw(&[0x49, 0xFF, 0xC8]); // dec r8
    print.raw(&[0x41, 0xC6, 0x00, 0x2D]); // mov byte [r8], '-'
    print.label("no_sign");
    print.raw(&[0x4C, 0x89, 0xCA]); // mov rdx, r9
    print.raw(&[0x4C, 0x29, 0xC2]); // sub rdx, r8
    print.raw(&[0x4C, 0x89, 0xC6]); // mov rsi, r8
    print.raw(&[0xBF, 0x01, 0x00, 0x00, 0x00]); // mov edi, 1
    print.raw(&[0xB8, 0x01, 0x00, 0x00, 0x00]); // mov eax, 1 (write)
    print.raw(&[0x0F, 0x05]); // syscall
    print.raw(&[0x48, 0x83, 0xC4, 0x20]); // add rsp, 32
    print.raw(&[0xC3]); // ret
    let (print_code, print_relocs) = print.finish();
    debug_assert!(print_relocs.is_empty());
    code.extend_from_slice(&print_code);

    // ------------------------------------------------------------------
    // __li_assert_fail(rdi=ptr, rsi=len) -> write stderr + exit(1)
    // ------------------------------------------------------------------
    let assert_offset = code.len();
    symbols.push(RuntimeSymbol {
        name: "__li_assert_fail".to_string(),
        offset: assert_offset,
    });
    code.extend_from_slice(&[
        0x48, 0x89, 0xF2, // mov rdx, rsi
        0x48, 0x89, 0xFE, // mov rsi, rdi
        0xBF, 0x02, 0x00, 0x00, 0x00, // mov edi, 2 (stderr)
        0xB8, 0x01, 0x00, 0x00, 0x00, // mov eax, 1 (write)
        0x0F, 0x05, // syscall
        0xBF, 0x01, 0x00, 0x00, 0x00, // mov edi, 1
        0xB8, 0xE7, 0x00, 0x00, 0x00, // mov eax, 231 (exit_group)
        0x0F, 0x05, // syscall
        0xB8, 0x3C, 0x00, 0x00, 0x00, // mov eax, 60 (exit 回退)
        0x0F, 0x05, // syscall
    ]);

    // ------------------------------------------------------------------
    // __li_exit(rdi=code) -> exit_group(code)
    // ------------------------------------------------------------------
    let exit_offset = code.len();
    symbols.push(RuntimeSymbol {
        name: "__li_exit".to_string(),
        offset: exit_offset,
    });
    code.extend_from_slice(&[
        0xB8, 0xE7, 0x00, 0x00, 0x00, // mov eax, 231 (exit_group)
        0x0F, 0x05, // syscall
        0xB8, 0x3C, 0x00, 0x00, 0x00, // mov eax, 60 (exit 回退)
        0x0F, 0x05, // syscall
    ]);

    // ------------------------------------------------------------------
    // __li_print_bool(rdi=0/1) -> 输出 “真”/“假” 到 stdout
    // ------------------------------------------------------------------
    let print_bool_offset = code.len();
    symbols.push(RuntimeSymbol {
        name: "__li_print_bool".to_string(),
        offset: print_bool_offset,
    });
    let mut pb = Builder::new();
    pb.raw(&[0x48, 0x83, 0xEC, 0x10]); // sub rsp, 16
    pb.raw(&[0x48, 0x85, 0xFF]); // test rdi, rdi
    pb.jcc_rel32(0x84, "pb_false"); // jz pb_false
    pb.raw(&[0xC7, 0x04, 0x24, 0xE7, 0x9C, 0x9F, 0x00]); // 真
    pb.jmp("pb_go");
    pb.label("pb_false");
    pb.raw(&[0xC7, 0x04, 0x24, 0xE5, 0x81, 0x87, 0x00]); // 假
    pb.label("pb_go");
    pb.raw(&[0x48, 0x89, 0xE6]); // mov rsi, rsp
    pb.raw(&[0xBA, 0x03, 0x00, 0x00, 0x00]); // mov edx, 3
    pb.raw(&[0xBF, 0x01, 0x00, 0x00, 0x00]); // mov edi, 1
    pb.raw(&[0xB8, 0x01, 0x00, 0x00, 0x00]); // mov eax, 1
    pb.raw(&[0x0F, 0x05]); // syscall
    pb.raw(&[0x48, 0x83, 0xC4, 0x10]); // add rsp, 16
    pb.raw(&[0xC3]);
    let (pb_code, pb_relocs) = pb.finish();
    debug_assert!(pb_relocs.is_empty());
    code.extend_from_slice(&pb_code);

    // ------------------------------------------------------------------
    // __li_print_char(rdi=codepoint) -> 编码 UTF-8 后写到 stdout
    // ------------------------------------------------------------------
    let print_char_offset = code.len();
    symbols.push(RuntimeSymbol {
        name: "__li_print_char".to_string(),
        offset: print_char_offset,
    });
    let mut pc = Builder::new();
    pc.raw(&[0x48, 0x83, 0xEC, 0x10]); // sub rsp, 16
    pc.raw(&[0x48, 0x89, 0xF8]); // mov rax, rdi
    pc.raw(&[0x48, 0x3D, 0x7F, 0x00, 0x00, 0x00]); // cmp rax, 0x7F
    pc.jcc_rel32(0x87, "pc_two"); // ja
    pc.raw(&[0x88, 0x04, 0x24]); // mov [rsp], al
    pc.raw(&[0xBA, 0x01, 0x00, 0x00, 0x00]); // mov edx, 1
    pc.jmp("pc_write");
    pc.label("pc_two");
    pc.raw(&[0x48, 0x3D, 0xFF, 0x07, 0x00, 0x00]); // cmp rax, 0x7FF
    pc.jcc_rel32(0x87, "pc_three"); // ja
                                    // b1 = 0xC0 | (rax >> 6)
    pc.raw(&[0x48, 0x89, 0xC1]); // mov rcx, rax
    pc.raw(&[0x48, 0xC1, 0xE9, 0x06]); // shr rcx, 6
    pc.raw(&[0x80, 0xC9, 0xC0]); // or cl, 0xC0
    pc.raw(&[0x88, 0x0C, 0x24]); // mov [rsp], cl
                                 // b2 = 0x80 | (rax & 0x3F)
    pc.raw(&[0x48, 0x89, 0xC1]);
    pc.raw(&[0x80, 0xE1, 0x3F]); // and cl, 0x3F
    pc.raw(&[0x80, 0xC9, 0x80]); // or cl, 0x80
    pc.raw(&[0x88, 0x4C, 0x24, 0x01]); // mov [rsp+1], cl
    pc.raw(&[0xBA, 0x02, 0x00, 0x00, 0x00]); // mov edx, 2
    pc.jmp("pc_write");
    pc.label("pc_three");
    pc.raw(&[0x48, 0x3D, 0xFF, 0xFF, 0x00, 0x00]); // cmp rax, 0xFFFF
    pc.jcc_rel32(0x87, "pc_four"); // ja
                                   // b1 = 0xE0 | (rax >> 12)
    pc.raw(&[0x48, 0x89, 0xC1]);
    pc.raw(&[0x48, 0xC1, 0xE9, 0x0C]); // shr rcx, 12
    pc.raw(&[0x80, 0xC9, 0xE0]);
    pc.raw(&[0x88, 0x0C, 0x24]);
    // b2 = 0x80 | ((rax >> 6) & 0x3F)
    pc.raw(&[0x48, 0x89, 0xC1]);
    pc.raw(&[0x48, 0xC1, 0xE9, 0x06]);
    pc.raw(&[0x80, 0xE1, 0x3F]);
    pc.raw(&[0x80, 0xC9, 0x80]);
    pc.raw(&[0x88, 0x4C, 0x24, 0x01]);
    // b3 = 0x80 | (rax & 0x3F)
    pc.raw(&[0x48, 0x89, 0xC1]);
    pc.raw(&[0x80, 0xE1, 0x3F]);
    pc.raw(&[0x80, 0xC9, 0x80]);
    pc.raw(&[0x88, 0x4C, 0x24, 0x02]);
    pc.raw(&[0xBA, 0x03, 0x00, 0x00, 0x00]);
    pc.jmp("pc_write");
    pc.label("pc_four");
    // b1 = 0xF0 | (rax >> 18)
    pc.raw(&[0x48, 0x89, 0xC1]);
    pc.raw(&[0x48, 0xC1, 0xE9, 0x12]); // shr rcx, 18
    pc.raw(&[0x80, 0xC9, 0xF0]);
    pc.raw(&[0x88, 0x0C, 0x24]);
    // b2 = 0x80 | ((rax >> 12) & 0x3F)
    pc.raw(&[0x48, 0x89, 0xC1]);
    pc.raw(&[0x48, 0xC1, 0xE9, 0x0C]);
    pc.raw(&[0x80, 0xE1, 0x3F]);
    pc.raw(&[0x80, 0xC9, 0x80]);
    pc.raw(&[0x88, 0x4C, 0x24, 0x01]);
    // b3 = 0x80 | ((rax >> 6) & 0x3F)
    pc.raw(&[0x48, 0x89, 0xC1]);
    pc.raw(&[0x48, 0xC1, 0xE9, 0x06]);
    pc.raw(&[0x80, 0xE1, 0x3F]);
    pc.raw(&[0x80, 0xC9, 0x80]);
    pc.raw(&[0x88, 0x4C, 0x24, 0x02]);
    // b4 = 0x80 | (rax & 0x3F)
    pc.raw(&[0x48, 0x89, 0xC1]);
    pc.raw(&[0x80, 0xE1, 0x3F]);
    pc.raw(&[0x80, 0xC9, 0x80]);
    pc.raw(&[0x88, 0x4C, 0x24, 0x03]);
    pc.raw(&[0xBA, 0x04, 0x00, 0x00, 0x00]);
    pc.label("pc_write");
    pc.raw(&[0x48, 0x89, 0xE6]); // mov rsi, rsp
    pc.raw(&[0xBF, 0x01, 0x00, 0x00, 0x00]); // mov edi, 1
    pc.raw(&[0xB8, 0x01, 0x00, 0x00, 0x00]); // mov eax, 1
    pc.raw(&[0x0F, 0x05]);
    pc.raw(&[0x48, 0x83, 0xC4, 0x10]); // add rsp, 16
    pc.raw(&[0xC3]);
    let (pc_code, pc_relocs) = pc.finish();
    debug_assert!(pc_relocs.is_empty());
    code.extend_from_slice(&pc_code);

    // ------------------------------------------------------------------
    // __li_print_f64(rdi=bits) -> 稳定十进制输出（至多 6 位小数，去掉尾随 0）
    // ------------------------------------------------------------------
    let print_f64_offset = code.len();
    symbols.push(RuntimeSymbol {
        name: "__li_print_f64".to_string(),
        offset: print_f64_offset,
    });
    let mut pf = Builder::new();
    pf.raw(&[0x48, 0x83, 0xEC, 0x40]); // sub rsp, 64
    pf.raw(&[0x48, 0x89, 0xF8]); // mov rax, rdi（bits）
    pf.raw(&[0x48, 0x89, 0xC1]); // mov rcx, rax
    pf.raw(&[0x48, 0xC1, 0xE9, 0x34]); // shr rcx, 52
    pf.raw(&[0x81, 0xE1, 0xFF, 0x07, 0x00, 0x00]); // and ecx, 0x7FF
    pf.raw(&[0x81, 0xF9, 0xFF, 0x07, 0x00, 0x00]); // cmp ecx, 0x7FF
    pf.jcc_rel32(0x84, "pf_special"); // je
                                      // sign in r8
    pf.raw(&[0x49, 0x89, 0xC0]); // mov r8, rax
    pf.raw(&[0x49, 0xC1, 0xE8, 0x3F]); // shr r8, 63
                                       // abs bits in rdx
    pf.raw(&[0x48, 0x89, 0xC2]); // mov rdx, rax
    pf.raw(&[0x48, 0xB9, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x7F]); // movabs rcx, 0x7FFF...
    pf.raw(&[0x48, 0x21, 0xCA]); // and rdx, rcx
    pf.raw(&[0x66, 0x48, 0x0F, 0x6E, 0xC2]); // movq xmm0, rdx
    pf.raw(&[0xF2, 0x48, 0x0F, 0x2C, 0xC0]); // cvttsd2si rax, xmm0
    pf.raw(&[0xF2, 0x48, 0x0F, 0x2A, 0xC8]); // cvtsi2sd xmm1, rax
    pf.raw(&[0xF2, 0x0F, 0x5C, 0xC1]); // subsd xmm0, xmm1
    pf.raw(&[0x48, 0xC7, 0xC2, 0x40, 0x42, 0x0F, 0x00]); // mov rdx, 1000000
    pf.raw(&[0xF2, 0x48, 0x0F, 0x2A, 0xD2]); // cvtsi2sd xmm2, rdx
    pf.raw(&[0xF2, 0x0F, 0x59, 0xC2]); // mulsd xmm0, xmm2
    pf.raw(&[0x48, 0xBA, 0, 0, 0, 0, 0, 0, 0xE0, 0x3F]); // movabs rdx, 0.5 bits
    pf.raw(&[0x66, 0x48, 0x0F, 0x6E, 0xDA]); // movq xmm3, rdx
    pf.raw(&[0xF2, 0x0F, 0x58, 0xC3]); // addsd xmm0, xmm3
    pf.raw(&[0xF2, 0x48, 0x0F, 0x2C, 0xC8]); // cvttsd2si rcx, xmm0
    pf.raw(&[0x48, 0xC7, 0xC2, 0x40, 0x42, 0x0F, 0x00]); // mov rdx, 1000000
    pf.raw(&[0x48, 0x39, 0xD1]); // cmp rcx, rdx
    pf.jcc_rel32(0x82, "pf_no_carry"); // jb
    pf.raw(&[0x48, 0x29, 0xD1]); // sub rcx, rdx
    pf.raw(&[0x48, 0xFF, 0xC0]); // inc rax
    pf.label("pf_no_carry");
    pf.raw(&[0x48, 0x89, 0xC2]); // mov rdx, rax
    pf.raw(&[0x48, 0x09, 0xCA]); // or rdx, rcx
    pf.jcc_rel32(0x85, "pf_keep_sign"); // jne
    pf.raw(&[0x45, 0x31, 0xC0]); // xor r8d, r8d
    pf.label("pf_keep_sign");
    pf.raw(&[0x48, 0x89, 0xC6]); // mov rsi, rax（保存整数部分）
    pf.raw(&[0x4C, 0x8D, 0x4C, 0x24, 0x40]); // lea r9, [rsp+64]
    pf.raw(&[0x4D, 0x89, 0xCA]); // mov r10, r9
    pf.raw(&[0x48, 0x85, 0xC9]); // test rcx, rcx
    pf.jcc_rel32(0x84, "pf_int_start"); // jz
                                        // 去掉小数尾随 0
    pf.raw(&[0x49, 0xC7, 0xC3, 0x0A, 0x00, 0x00, 0x00]); // mov r11, 10
    pf.label("pf_trim");
    pf.raw(&[0x48, 0x89, 0xC8]); // mov rax, rcx
    pf.raw(&[0x31, 0xD2]); // xor edx, edx
    pf.raw(&[0x49, 0xF7, 0xF3]); // div r11
    pf.raw(&[0x48, 0x85, 0xD2]); // test rdx, rdx
    pf.jcc_rel32(0x85, "pf_frac_digits"); // jnz（余数非 0，停止去零）
    pf.raw(&[0x48, 0x89, 0xC1]); // mov rcx, rax
    pf.jmp("pf_trim");
    pf.label("pf_frac_digits");
    pf.raw(&[0x48, 0x89, 0xC8]); // mov rax, rcx
    pf.raw(&[0x31, 0xD2]); // xor edx, edx
    pf.raw(&[0x49, 0xF7, 0xF3]); // div r11
    pf.raw(&[0x80, 0xC2, 0x30]); // add dl, '0'
    pf.raw(&[0x49, 0xFF, 0xCA]); // dec r10
    pf.raw(&[0x41, 0x88, 0x12]); // mov [r10], dl
    pf.raw(&[0x48, 0x89, 0xC1]); // mov rcx, rax
    pf.raw(&[0x48, 0x85, 0xC9]); // test rcx, rcx
    pf.jcc_rel32(0x85, "pf_frac_digits"); // jnz
    pf.raw(&[0x49, 0xFF, 0xCA]); // dec r10
    pf.raw(&[0x41, 0xC6, 0x02, 0x2E]); // mov byte [r10], '.'
    pf.label("pf_int_start");
    pf.raw(&[0x48, 0x89, 0xF0]); // mov rax, rsi
    pf.raw(&[0x49, 0xC7, 0xC3, 0x0A, 0x00, 0x00, 0x00]); // mov r11, 10
    pf.label("pf_int_digits");
    pf.raw(&[0x31, 0xD2]); // xor edx, edx
    pf.raw(&[0x49, 0xF7, 0xF3]); // div r11
    pf.raw(&[0x80, 0xC2, 0x30]); // add dl, '0'
    pf.raw(&[0x49, 0xFF, 0xCA]); // dec r10
    pf.raw(&[0x41, 0x88, 0x12]); // mov [r10], dl
    pf.raw(&[0x48, 0x85, 0xC0]); // test rax, rax
    pf.jcc_rel32(0x85, "pf_int_digits"); // jnz
    pf.raw(&[0x4D, 0x85, 0xC0]); // test r8, r8
    pf.jcc_rel32(0x84, "pf_write"); // jz
    pf.raw(&[0x49, 0xFF, 0xCA]); // dec r10
    pf.raw(&[0x41, 0xC6, 0x02, 0x2D]); // mov byte [r10], '-'
    pf.label("pf_write");
    pf.raw(&[0x4C, 0x89, 0xCA]); // mov rdx, r9
    pf.raw(&[0x4C, 0x29, 0xD2]); // sub rdx, r10
    pf.raw(&[0x4C, 0x89, 0xD6]); // mov rsi, r10
    pf.raw(&[0xBF, 0x01, 0x00, 0x00, 0x00]); // mov edi, 1
    pf.raw(&[0xB8, 0x01, 0x00, 0x00, 0x00]); // mov eax, 1
    pf.raw(&[0x0F, 0x05]);
    pf.raw(&[0x48, 0x83, 0xC4, 0x40]); // add rsp, 64
    pf.raw(&[0xC3]);

    // 特殊值：NaN / inf / -inf
    pf.label("pf_special");
    pf.raw(&[0x49, 0x89, 0xC0]); // mov r8, rax
    pf.raw(&[0x49, 0xC1, 0xE8, 0x3F]); // shr r8, 63
    pf.raw(&[0x48, 0x89, 0xC2]); // mov rdx, rax
    pf.raw(&[0x49, 0xBB, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x0F, 0x00]); // movabs r11, 0x000FFFFF...
    pf.raw(&[0x4C, 0x21, 0xDA]); // and rdx, r11
    pf.jcc_rel32(0x85, "pf_nan"); // jnz
    pf.raw(&[0x4D, 0x85, 0xC0]); // test r8, r8
    pf.jcc_rel32(0x84, "pf_inf_pos"); // jz
    pf.raw(&[0xC7, 0x04, 0x24, 0x2D, 0x69, 0x6E, 0x66]); // "-inf"
    pf.raw(&[0x48, 0xC7, 0xC2, 0x04, 0x00, 0x00, 0x00]); // mov rdx, 4
    pf.jmp("pf_special_write");
    pf.label("pf_inf_pos");
    pf.raw(&[0xC7, 0x04, 0x24, 0x69, 0x6E, 0x66, 0x00]); // "inf"
    pf.raw(&[0x48, 0xC7, 0xC2, 0x03, 0x00, 0x00, 0x00]); // mov rdx, 3
    pf.jmp("pf_special_write");
    pf.label("pf_nan");
    pf.raw(&[0xC7, 0x04, 0x24, 0x4E, 0x61, 0x4E, 0x00]); // "NaN"
    pf.raw(&[0x48, 0xC7, 0xC2, 0x03, 0x00, 0x00, 0x00]); // mov rdx, 3
    pf.label("pf_special_write");
    pf.raw(&[0x48, 0x89, 0xE6]); // mov rsi, rsp
    pf.raw(&[0xBF, 0x01, 0x00, 0x00, 0x00]); // mov edi, 1
    pf.raw(&[0xB8, 0x01, 0x00, 0x00, 0x00]); // mov eax, 1
    pf.raw(&[0x0F, 0x05]);
    pf.raw(&[0x48, 0x83, 0xC4, 0x40]); // add rsp, 64
    pf.raw(&[0xC3]);
    let (pf_code, pf_relocs) = pf.finish();
    debug_assert!(pf_relocs.is_empty());
    code.extend_from_slice(&pf_code);

    // ------------------------------------------------------------------
    // __li_panic(rdi=ptr, rsi=len, rdx=line, rcx=col) -> 写 stderr 并退出 1
    // ------------------------------------------------------------------
    let panic_offset = code.len();
    symbols.push(RuntimeSymbol {
        name: "__li_panic".to_string(),
        offset: panic_offset,
    });
    code.extend_from_slice(&[
        0x48, 0x89, 0xF2, // mov rdx, rsi
        0x48, 0x89, 0xFE, // mov rsi, rdi
        0xBF, 0x02, 0x00, 0x00, 0x00, // mov edi, 2 (stderr)
        0xB8, 0x01, 0x00, 0x00, 0x00, // mov eax, 1 (write)
        0x0F, 0x05, // syscall
        0xBF, 0x01, 0x00, 0x00, 0x00, // mov edi, 1
        0xB8, 0xE7, 0x00, 0x00, 0x00, // mov eax, 231 (exit_group)
        0x0F, 0x05, // syscall
        0xB8, 0x3C, 0x00, 0x00, 0x00, // mov eax, 60
        0x0F, 0x05, // syscall
    ]);

    // ------------------------------------------------------------------
    // __li_str_eq(rdi=p1, rsi=len1, rdx=p2, rcx=len2) -> rax=0/1
    // ------------------------------------------------------------------
    let str_eq_offset = code.len();
    symbols.push(RuntimeSymbol {
        name: "__li_str_eq".to_string(),
        offset: str_eq_offset,
    });
    let mut se = Builder::new();
    se.raw(&[0x48, 0x39, 0xCE]); // cmp rsi, rcx
    se.jcc_rel32(0x85, "se_no"); // jne
    se.raw(&[0x48, 0x85, 0xF6]); // test rsi, rsi
    se.jcc_rel32(0x84, "se_yes"); // jz
    se.label("se_loop");
    se.raw(&[0x8A, 0x07]); // mov al, [rdi]
    se.raw(&[0x3A, 0x02]); // cmp al, [rdx]
    se.jcc_rel32(0x85, "se_no"); // jne
    se.raw(&[0x48, 0xFF, 0xC7]); // inc rdi
    se.raw(&[0x48, 0xFF, 0xC2]); // inc rdx
    se.raw(&[0x48, 0xFF, 0xCE]); // dec rsi
    se.jcc_rel32(0x85, "se_loop"); // jnz
    se.label("se_yes");
    se.raw(&[0xB8, 0x01, 0x00, 0x00, 0x00]); // mov eax, 1
    se.raw(&[0xC3]);
    se.label("se_no");
    se.raw(&[0x31, 0xC0]); // xor eax, eax
    se.raw(&[0xC3]);
    let (se_code, se_relocs) = se.finish();
    debug_assert!(se_relocs.is_empty());
    code.extend_from_slice(&se_code);

    append_m3_runtime(&mut code, &mut symbols, &mut relocations);

    // 运行时内部调用在生成后直接回填相对位移，不产生链接器重定位，
    // 从而保持旧有“仅 _start 调用 主 一条重定位”的接口约定。
    let symbol_offsets: HashMap<String, usize> = symbols
        .iter()
        .map(|symbol| (symbol.name.clone(), symbol.offset))
        .collect();
    let mut kept_relocations = Vec::new();
    for reloc in relocations {
        if let Some(target_offset) = symbol_offsets.get(&reloc.symbol) {
            let next = reloc.offset + 4;
            let displacement = *target_offset as i64 - next as i64;
            let bytes = (displacement as i32).to_le_bytes();
            code[reloc.offset..reloc.offset + 4].copy_from_slice(&bytes);
        } else {
            kept_relocations.push(reloc);
        }
    }

    RuntimeObject {
        code,
        symbols,
        relocations: kept_relocations,
    }
}

/// 追加 M3 运行时辅助符号（分配器、内存、原子、字符串、格式化）。
fn append_m3_runtime(
    code: &mut Vec<u8>,
    symbols: &mut Vec<RuntimeSymbol>,
    relocations: &mut Vec<RuntimeRelocation>,
) {
    macro_rules! emit {
        ($name:expr, $builder:expr) => {{
            let offset = code.len();
            symbols.push(RuntimeSymbol {
                name: $name.to_string(),
                offset,
            });
            let (bytes, relocs) = $builder.finish();
            for mut reloc in relocs {
                reloc.offset += offset;
                relocations.push(reloc);
            }
            code.extend_from_slice(&bytes);
        }};
    }

    // __li_identity(rdi=value) -> rax：用于地址/引用/指针身份转换。
    emit!("__li_identity", {
        let mut b = Builder::new();
        b.raw(&[0x48, 0x89, 0xF8, 0xC3]);
        b
    });

    // __li_alloc(rdi=size, rsi=align) -> rax=ptr/0：mmap 大块 + bump 分配。
    {
        let mut b = Builder::new();
        b.raw(&[0x56]); // push rsi (align)
        b.raw(&[0x48, 0x89, 0xF8]); // mov rax, rdi (size)
        b.raw(&[0x48, 0x83, 0xC0, 0x07]); // add rax, 7
        b.raw(&[0x48, 0x83, 0xE0, 0xF8]); // and rax, -8
        b.raw(&[0x50]); // push rax (aligned size)
        b.rip_disp(&[0x48, 0x8B, 0x05], "alloc_cur"); // mov rax, [rip+cur]
        b.raw(&[0x48, 0x85, 0xC0]); // test rax, rax
        b.jcc_rel32(0x84, "alloc_mmap"); // jz
        b.raw(&[0x48, 0x89, 0xC2]); // mov rdx, rax
        b.raw(&[0x48, 0x8B, 0x0C, 0x24]); // mov rcx, [rsp] (size)
        b.raw(&[0x48, 0x01, 0xCA]); // add rdx, rcx
        b.raw(&[0x48, 0x8B, 0x4C, 0x24, 0x08]); // mov rcx, [rsp+8] (align)
        b.raw(&[0x48, 0x01, 0xCA]); // add rdx, rcx
        b.rip_disp(&[0x48, 0x8B, 0x0D], "alloc_end"); // mov rcx, [rip+end]
        b.raw(&[0x48, 0x39, 0xCA]); // cmp rdx, rcx
        b.jcc_rel32(0x87, "alloc_mmap"); // ja
        b.jmp("alloc_have");
        b.label("alloc_mmap");
        b.raw(&[0xB8, 0x09, 0, 0, 0]); // mov eax, 9 (mmap)
        b.raw(&[0x31, 0xFF]); // xor edi, edi
        b.raw(&[0xBE, 0x00, 0x00, 0x00, 0x04]); // mov esi, 0x04000000 (64 MiB)
        b.raw(&[0xBA, 0x03, 0, 0, 0]); // mov edx, 3 (PROT_READ|WRITE)
        b.raw(&[0x41, 0xBA, 0x22, 0, 0, 0]); // mov r10d, 0x22 (PRIVATE|ANON)
        b.raw(&[0x49, 0xC7, 0xC0, 0xFF, 0xFF, 0xFF, 0xFF]); // mov r8, -1
        b.raw(&[0x45, 0x31, 0xC9]); // xor r9d, r9d
        b.raw(&[0x0F, 0x05]); // syscall
        b.raw(&[0x48, 0x85, 0xC0]); // test rax, rax
        b.jcc_rel32(0x88, "alloc_fail"); // js
        b.rip_disp(&[0x48, 0x89, 0x05], "alloc_cur"); // mov [rip+cur], rax
        b.raw(&[0x48, 0x89, 0xC1]); // mov rcx, rax
        b.raw(&[0x48, 0x81, 0xC1, 0x00, 0x00, 0x00, 0x04]); // add rcx, 0x04000000
        b.rip_disp(&[0x48, 0x89, 0x0D], "alloc_end"); // mov [rip+end], rcx
        b.label("alloc_have");
        b.raw(&[0x48, 0x8B, 0x4C, 0x24, 0x08]); // mov rcx, [rsp+8] (align)
        b.raw(&[0x48, 0x89, 0xC2]); // mov rdx, rax
        b.raw(&[0x48, 0x01, 0xCA]); // add rdx, rcx
        b.raw(&[0x48, 0xFF, 0xCA]); // dec rdx
        b.raw(&[0x48, 0xFF, 0xC9]); // dec rcx (mask = ~(align - 1))
        b.raw(&[0x48, 0xF7, 0xD1]); // not rcx
        b.raw(&[0x48, 0x21, 0xCA]); // and rdx, rcx
        b.raw(&[0x48, 0x8B, 0x0C, 0x24]); // mov rcx, [rsp] (size)
        b.raw(&[0x48, 0x01, 0xD1]); // add rcx, rdx
        b.rip_disp(&[0x48, 0x89, 0x0D], "alloc_cur"); // mov [rip+cur], rcx
        b.raw(&[0x48, 0x89, 0xD0]); // mov rax, rdx
        b.raw(&[0x59, 0x59, 0xC3]); // pop rcx; pop rcx; ret
        b.label("alloc_fail");
        b.raw(&[0x59, 0x59]); // pop rcx; pop rcx
        b.raw(&[0x31, 0xC0, 0xC3]); // xor eax, eax; ret
        b.label("alloc_cur");
        b.raw(&[0u8; 8]);
        b.label("alloc_end");
        b.raw(&[0u8; 8]);
        emit!("__li_alloc", b);
    }

    // __li_free(rdi=ptr, rsi=size, rdx=align)：bump 分配器空操作。
    emit!("__li_free", {
        let mut b = Builder::new();
        b.raw(&[0xC3]);
        b
    });

    // __li_memcpy(rdi=dst, rsi=src, rdx=n)
    emit!("__li_memcpy", {
        let mut b = Builder::new();
        b.raw(&[0x48, 0x89, 0xD1, 0xF3, 0xA4, 0xC3]);
        b
    });

    // __li_memset(rdi=dst, rsi=byte, rdx=n)
    emit!("__li_memset", {
        let mut b = Builder::new();
        b.raw(&[0x48, 0x89, 0xD1, 0x88, 0xF0, 0xF3, 0xAA, 0xC3]);
        b
    });

    // __li_read8(rdi=addr) -> rax
    emit!("__li_read8", {
        let mut b = Builder::new();
        b.raw(&[0x0F, 0xB6, 0x07, 0xC3]);
        b
    });

    // __li_write8(rdi=addr, rsi=byte)
    emit!("__li_write8", {
        let mut b = Builder::new();
        b.raw(&[0x40, 0x88, 0x37, 0xC3]);
        b
    });

    // __li_atomic_add(rdi=ptr, rsi=delta) -> rax=old
    emit!("__li_atomic_add", {
        let mut b = Builder::new();
        b.raw(&[0x48, 0x89, 0xF0]); // mov rax, rsi
        b.raw(&[0xF0, 0x48, 0x0F, 0xC1, 0x07]); // lock xadd [rdi], rax
        b.raw(&[0xC3]);
        b
    });

    // __li_atomic_sub(rdi=ptr, rsi=delta) -> rax=old
    emit!("__li_atomic_sub", {
        let mut b = Builder::new();
        b.raw(&[0x48, 0x89, 0xF0]); // mov rax, rsi
        b.raw(&[0x48, 0xF7, 0xD8]); // neg rax
        b.raw(&[0xF0, 0x48, 0x0F, 0xC1, 0x07]); // lock xadd [rdi], rax
        b.raw(&[0xC3]);
        b
    });

    // __li_atomic_load(rdi=ptr) -> rax
    emit!("__li_atomic_load", {
        let mut b = Builder::new();
        b.raw(&[0x48, 0x8B, 0x07, 0xC3]);
        b
    });

    // __li_atomic_store(rdi=ptr, rsi=value)：xchg 保证原子存储
    emit!("__li_atomic_store", {
        let mut b = Builder::new();
        b.raw(&[0x48, 0x87, 0x37, 0xC3]); // xchg [rdi], rsi
        b
    });

    // __li_atomic_swap(rdi=ptr, rsi=value) -> rax=old
    emit!("__li_atomic_swap", {
        let mut b = Builder::new();
        b.raw(&[0x48, 0x89, 0xF0]); // mov rax, rsi
        b.raw(&[0x48, 0x87, 0x07]); // xchg [rdi], rax
        b.raw(&[0xC3]);
        b
    });

    // __li_string_ptr(rdi=ptr to 16-byte) -> rax
    emit!("__li_string_ptr", {
        let mut b = Builder::new();
        b.raw(&[0x48, 0x8B, 0x07, 0xC3]);
        b
    });

    // __li_string_len(rdi=ptr to 16-byte) -> rax
    emit!("__li_string_len", {
        let mut b = Builder::new();
        b.raw(&[0x48, 0x8B, 0x47, 0x08, 0xC3]);
        b
    });

    // __li_make_slice(rdi=ptr, rsi=len) -> sret r10
    emit!("__li_make_slice", {
        let mut b = Builder::new();
        b.raw(&[0x49, 0x89, 0x3A]); // mov [r10], rdi
        b.raw(&[0x49, 0x89, 0x72, 0x08]); // mov [r10+8], rsi
        b.raw(&[0x4C, 0x89, 0xD0, 0xC3]); // mov rax, r10; ret
        b
    });

    // __li_make_string(rdi=ptr, rsi=len) -> sret r10（非空时复制到堆）
    emit!("__li_make_string", {
        let mut b = Builder::new();
        b.raw(&[0x41, 0x52]); // push r10
        b.raw(&[0x48, 0x85, 0xF6]); // test rsi, rsi
        b.jcc_rel32(0x84, "ms_empty");
        b.raw(&[0x57, 0x56]); // push rdi; push rsi
        b.raw(&[0x48, 0x89, 0xF7]); // mov rdi, rsi
        b.raw(&[0xBE, 0x08, 0, 0, 0]); // mov esi, 8
        b.call_external("__li_alloc");
        b.raw(&[0x5A, 0x5E]); // pop rdx (len); pop rsi (src)
        b.raw(&[0x41, 0x5A]); // pop r10 (sret)
        b.raw(&[0x48, 0x85, 0xC0]); // test rax, rax
        b.jcc_rel32(0x84, "ms_zero");
        b.raw(&[0x49, 0x89, 0x02]); // mov [r10], rax
        b.raw(&[0x49, 0x89, 0x52, 0x08]); // mov [r10+8], rdx
        b.raw(&[0x48, 0x89, 0xC7]); // mov rdi, rax
        b.raw(&[0x48, 0x89, 0xD1]); // mov rcx, rdx
        b.raw(&[0xF3, 0xA4]); // rep movsb
        b.raw(&[0x4C, 0x89, 0xD0, 0xC3]); // mov rax, r10; ret
        b.label("ms_empty");
        b.raw(&[0x41, 0x5A]); // pop r10
        b.label("ms_zero");
        b.raw(&[0x49, 0xC7, 0x02, 0, 0, 0, 0]); // mov qword [r10], 0
        b.raw(&[0x49, 0xC7, 0x42, 0x08, 0, 0, 0, 0]); // mov qword [r10+8], 0
        b.raw(&[0x4C, 0x89, 0xD0, 0xC3]); // mov rax, r10; ret
        b
    });

    // __li_string_clone(rdi=src 16-byte) -> sret r10
    emit!("__li_string_clone", {
        let mut b = Builder::new();
        b.raw(&[0x41, 0x52]); // push r10
        b.raw(&[0x48, 0x8B, 0x77, 0x08]); // mov rsi, [rdi+8] (len)
        b.raw(&[0x48, 0x85, 0xF6]); // test rsi, rsi
        b.jcc_rel32(0x84, "sc_empty");
        b.raw(&[0x48, 0x8B, 0x3F]); // mov rdi, [rdi] (src ptr)
        b.raw(&[0x57, 0x56]); // push rdi; push rsi
        b.raw(&[0x48, 0x89, 0xF7]); // mov rdi, rsi
        b.raw(&[0xBE, 0x08, 0, 0, 0]); // mov esi, 8
        b.call_external("__li_alloc");
        b.raw(&[0x5A, 0x5E]); // pop rdx (len); pop rsi (src)
        b.raw(&[0x41, 0x5A]); // pop r10 (sret)
        b.raw(&[0x48, 0x85, 0xC0]); // test rax, rax
        b.jcc_rel32(0x84, "sc_zero_after");
        b.raw(&[0x49, 0x89, 0x02]); // mov [r10], rax
        b.raw(&[0x49, 0x89, 0x52, 0x08]); // mov [r10+8], rdx
        b.raw(&[0x48, 0x89, 0xC7]); // mov rdi, rax
        b.raw(&[0x48, 0x89, 0xD1]); // mov rcx, rdx
        b.raw(&[0xF3, 0xA4]); // rep movsb
        b.raw(&[0x4C, 0x89, 0xD0, 0xC3]); // mov rax, r10; ret
        b.label("sc_empty");
        b.raw(&[0x41, 0x5A]); // pop r10
        b.label("sc_zero_after");
        b.raw(&[0x49, 0xC7, 0x02, 0, 0, 0, 0]);
        b.raw(&[0x49, 0xC7, 0x42, 0x08, 0, 0, 0, 0]);
        b.raw(&[0x4C, 0x89, 0xD0, 0xC3]);
        b
    });

    // __li_string_free(rdi=ptr to OwnedString)：清零（bump 分配器释放为空操作）
    emit!("__li_string_free", {
        let mut b = Builder::new();
        b.raw(&[0x48, 0xC7, 0x07, 0, 0, 0, 0]);
        b.raw(&[0x48, 0xC7, 0x47, 0x08, 0, 0, 0, 0]);
        b.raw(&[0xC3]);
        b
    });

    // __li_char_count(rdi=ptr, rsi=len) -> rax：统计 UTF-8 字符数
    emit!("__li_char_count", {
        let mut b = Builder::new();
        b.raw(&[0x31, 0xC0]); // xor eax, eax
        b.raw(&[0x31, 0xD2]); // xor edx, edx
        b.label("cc_loop");
        b.raw(&[0x48, 0x39, 0xF2]); // cmp rdx, rsi
        b.jcc_rel32(0x83, "cc_done"); // jae
        b.raw(&[0x0F, 0xB6, 0x0C, 0x17]); // movzx ecx, byte [rdi+rdx]
        b.raw(&[0x81, 0xE1, 0xC0, 0, 0, 0]); // and ecx, 0xC0
        b.raw(&[0x81, 0xF9, 0x80, 0, 0, 0]); // cmp ecx, 0x80
        b.jcc_rel32(0x84, "cc_skip"); // je
        b.raw(&[0x48, 0xFF, 0xC0]); // inc rax
        b.label("cc_skip");
        b.raw(&[0x48, 0xFF, 0xC2]); // inc rdx
        b.jmp("cc_loop");
        b.label("cc_done");
        b.raw(&[0xC3]);
        b
    });

    // __li_string_eq(rdi=a16, rsi=b16) -> bool
    emit!("__li_string_eq", {
        let mut b = Builder::new();
        b.raw(&[0x48, 0x8B, 0x4E, 0x08]); // mov rcx, [rsi+8]
        b.raw(&[0x48, 0x8B, 0x16]); // mov rdx, [rsi]
        b.raw(&[0x48, 0x8B, 0x77, 0x08]); // mov rsi, [rdi+8]
        b.raw(&[0x48, 0x8B, 0x3F]); // mov rdi, [rdi]
        b.raw(&[0x48, 0x83, 0xEC, 0x08]); // sub rsp, 8
        b.call_external("__li_str_eq");
        b.raw(&[0x48, 0x83, 0xC4, 0x08, 0xC3]); // add rsp, 8; ret
        b
    });

    // __li_write_string(rdi=ptr to 16-byte)
    emit!("__li_write_string", {
        let mut b = Builder::new();
        b.raw(&[0x48, 0x8B, 0x57, 0x08]); // mov rdx, [rdi+8]
        b.raw(&[0x48, 0x8B, 0x37]); // mov rsi, [rdi]
        b.raw(&[0xBF, 0x01, 0, 0, 0]); // mov edi, 1
        b.raw(&[0xB8, 0x01, 0, 0, 0]); // mov eax, 1
        b.raw(&[0x0F, 0x05, 0xC3]); // syscall; ret
        b
    });

    // __li_string_push_str(rdi=self ptr, rsi=add slice ptr)
    emit!("__li_string_push_str", {
        let mut b = Builder::new();
        b.raw(&[0x48, 0x8B, 0x07]); // mov rax, [rdi] (oldptr)
        b.raw(&[0x4C, 0x8B, 0x47, 0x08]); // mov r8, [rdi+8] (oldlen)
        b.raw(&[0x4C, 0x8B, 0x4E, 0x08]); // mov r9, [rsi+8] (addlen)
        b.raw(&[0x4C, 0x89, 0xC1]); // mov rcx, r8
        b.raw(&[0x4C, 0x01, 0xC9]); // add rcx, r9
        b.raw(&[0x48, 0x85, 0xC9]); // test rcx, rcx
        b.jcc_rel32(0x84, "ps_done"); // jz
        b.raw(&[0x57, 0x50, 0x41, 0x50, 0x56, 0x51]); // push rdi,rax,r8,rsi,rcx
        b.raw(&[0x48, 0x89, 0xCF]); // mov rdi, rcx
        b.raw(&[0xBE, 0x08, 0, 0, 0]); // mov esi, 8
        b.call_external("__li_alloc");
        b.raw(&[0x41, 0x59, 0x41, 0x5A, 0x5A, 0x41, 0x58, 0x5F]); // pop r9,r10,rdx,r8,rdi
        b.raw(&[0x48, 0x85, 0xC0]); // test rax, rax
        b.jcc_rel32(0x84, "ps_done"); // jz
        b.raw(&[0x48, 0x89, 0x07]); // mov [rdi], rax
        b.raw(&[0x4C, 0x89, 0x4F, 0x08]); // mov [rdi+8], r9
        b.raw(&[0x4C, 0x89, 0xC6]); // mov rsi, r8
        b.raw(&[0x48, 0x89, 0xC7]); // mov rdi, rax
        b.raw(&[0x48, 0x89, 0xD1]); // mov rcx, rdx
        b.raw(&[0xF3, 0xA4]); // rep movsb
        b.raw(&[0x49, 0x8B, 0x32]); // mov rsi, [r10]
        b.raw(&[0x49, 0x8B, 0x4A, 0x08]); // mov rcx, [r10+8]
        b.raw(&[0xF3, 0xA4]); // rep movsb
        b.label("ps_done");
        b.raw(&[0xC3]);
        b
    });

    // __li_string_push_i64(rdi=self ptr, rsi=value)：追加十进制整数
    emit!("__li_string_push_i64", {
        let mut b = Builder::new();
        b.raw(&[0x41, 0x54]); // push r12
        b.raw(&[0x41, 0x55]); // push r13
        b.raw(&[0x48, 0x83, 0xEC, 0x38]); // sub rsp, 56
        b.raw(&[0x49, 0x89, 0xFC]); // mov r12, rdi (self)
        b.raw(&[0x48, 0x89, 0xF0]); // mov rax, rsi (value)
        b.raw(&[0x45, 0x31, 0xED]); // xor r13d, r13d
        b.raw(&[0x48, 0x85, 0xC0]); // test rax, rax
        b.jcc_rel32(0x89, "pi_pos"); // jns
        b.raw(&[0x41, 0xBD, 0x01, 0, 0, 0]); // mov r13d, 1
        b.raw(&[0x48, 0xF7, 0xD8]); // neg rax
        b.label("pi_pos");
        b.raw(&[0x4C, 0x8D, 0x44, 0x24, 0x38]); // lea r8, [rsp+56]
        b.raw(&[0x4D, 0x89, 0xC1]); // mov r9, r8
        b.raw(&[0x48, 0xC7, 0xC1, 0x0A, 0, 0, 0]); // mov rcx, 10
        b.label("pi_loop");
        b.raw(&[0x31, 0xD2]); // xor edx, edx
        b.raw(&[0x48, 0xF7, 0xF1]); // div rcx
        b.raw(&[0x80, 0xC2, 0x30]); // add dl, '0'
        b.raw(&[0x49, 0xFF, 0xC8]); // dec r8
        b.raw(&[0x41, 0x88, 0x10]); // mov [r8], dl
        b.raw(&[0x48, 0x85, 0xC0]); // test rax, rax
        b.jcc_rel32(0x85, "pi_loop"); // jnz
        b.raw(&[0x45, 0x85, 0xED]); // test r13d, r13d
        b.jcc_rel32(0x84, "pi_nosign"); // jz
        b.raw(&[0x49, 0xFF, 0xC8]); // dec r8
        b.raw(&[0x41, 0xC6, 0x00, 0x2D]); // mov byte [r8], '-'
        b.label("pi_nosign");
        b.raw(&[0x4C, 0x89, 0x04, 0x24]); // mov [rsp], r8 (ptr)
        b.raw(&[0x4C, 0x89, 0xCA]); // mov rdx, r9
        b.raw(&[0x4C, 0x29, 0xC2]); // sub rdx, r8
        b.raw(&[0x48, 0x89, 0x54, 0x24, 0x08]); // mov [rsp+8], rdx (len)
        b.raw(&[0x4C, 0x89, 0xE7]); // mov rdi, r12
        b.raw(&[0x48, 0x89, 0xE6]); // mov rsi, rsp
        b.call_external("__li_string_push_str");
        b.raw(&[0x48, 0x83, 0xC4, 0x38]); // add rsp, 56
        b.raw(&[0x41, 0x5D, 0x41, 0x5C, 0xC3]); // pop r13; pop r12; ret
        b
    });

    // __li_string_push_f64(rdi=self ptr, rsi=f64 bits)：追加浮点十进制表示
    // 复用与 __li_print_f64 一致的舍入规则，但把结果写入字符串而不是 stdout。
    emit!("__li_string_push_f64", {
        let mut b = Builder::new();
        b.raw(&[0x41, 0x54]); // push r12
        b.raw(&[0x48, 0x83, 0xEC, 0x40]); // sub rsp, 64
        b.raw(&[0x49, 0x89, 0xFC]); // mov r12, rdi (self)
        b.raw(&[0x48, 0x89, 0xF0]); // mov rax, rsi（bits）
        b.raw(&[0x48, 0x89, 0xC1]); // mov rcx, rax
        b.raw(&[0x48, 0xC1, 0xE9, 0x34]); // shr rcx, 52
        b.raw(&[0x81, 0xE1, 0xFF, 0x07, 0x00, 0x00]); // and ecx, 0x7FF
        b.raw(&[0x81, 0xF9, 0xFF, 0x07, 0x00, 0x00]); // cmp ecx, 0x7FF
        b.jcc_rel32(0x84, "pfd_special"); // je
        b.raw(&[0x49, 0x89, 0xC0]); // mov r8, rax
        b.raw(&[0x49, 0xC1, 0xE8, 0x3F]); // shr r8, 63
        b.raw(&[0x48, 0x89, 0xC2]); // mov rdx, rax
        b.raw(&[0x48, 0xB9, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x7F]); // movabs rcx, 0x7FFF...
        b.raw(&[0x48, 0x21, 0xCA]); // and rdx, rcx
        b.raw(&[0x66, 0x48, 0x0F, 0x6E, 0xC2]); // movq xmm0, rdx
        b.raw(&[0xF2, 0x48, 0x0F, 0x2C, 0xC0]); // cvttsd2si rax, xmm0
        b.raw(&[0xF2, 0x48, 0x0F, 0x2A, 0xC8]); // cvtsi2sd xmm1, rax
        b.raw(&[0xF2, 0x0F, 0x5C, 0xC1]); // subsd xmm0, xmm1
        b.raw(&[0x48, 0xC7, 0xC2, 0x40, 0x42, 0x0F, 0x00]); // mov rdx, 1000000
        b.raw(&[0xF2, 0x48, 0x0F, 0x2A, 0xD2]); // cvtsi2sd xmm2, rdx
        b.raw(&[0xF2, 0x0F, 0x59, 0xC2]); // mulsd xmm0, xmm2
        b.raw(&[0x48, 0xBA, 0, 0, 0, 0, 0, 0, 0xE0, 0x3F]); // movabs rdx, 0.5 bits
        b.raw(&[0x66, 0x48, 0x0F, 0x6E, 0xDA]); // movq xmm3, rdx
        b.raw(&[0xF2, 0x0F, 0x58, 0xC3]); // addsd xmm0, xmm3
        b.raw(&[0xF2, 0x48, 0x0F, 0x2C, 0xC8]); // cvttsd2si rcx, xmm0
        b.raw(&[0x48, 0xC7, 0xC2, 0x40, 0x42, 0x0F, 0x00]); // mov rdx, 1000000
        b.raw(&[0x48, 0x39, 0xD1]); // cmp rcx, rdx
        b.jcc_rel32(0x82, "pfd_no_carry"); // jb
        b.raw(&[0x48, 0x29, 0xD1]); // sub rcx, rdx
        b.raw(&[0x48, 0xFF, 0xC0]); // inc rax
        b.label("pfd_no_carry");
        b.raw(&[0x48, 0x89, 0xC2]); // mov rdx, rax
        b.raw(&[0x48, 0x09, 0xCA]); // or rdx, rcx
        b.jcc_rel32(0x85, "pfd_keep_sign"); // jne
        b.raw(&[0x45, 0x31, 0xC0]); // xor r8d, r8d
        b.label("pfd_keep_sign");
        b.raw(&[0x48, 0x89, 0xC6]); // mov rsi, rax（保存整数部分）
        b.raw(&[0x4C, 0x8D, 0x4C, 0x24, 0x40]); // lea r9, [rsp+64]
        b.raw(&[0x4D, 0x89, 0xCA]); // mov r10, r9
        b.raw(&[0x48, 0x85, 0xC9]); // test rcx, rcx
        b.jcc_rel32(0x84, "pfd_int_start"); // jz
        b.raw(&[0x49, 0xC7, 0xC3, 0x0A, 0x00, 0x00, 0x00]); // mov r11, 10
        b.label("pfd_trim");
        b.raw(&[0x48, 0x89, 0xC8]); // mov rax, rcx
        b.raw(&[0x31, 0xD2]); // xor edx, edx
        b.raw(&[0x49, 0xF7, 0xF3]); // div r11
        b.raw(&[0x48, 0x85, 0xD2]); // test rdx, rdx
        b.jcc_rel32(0x85, "pfd_frac_digits"); // jnz
        b.raw(&[0x48, 0x89, 0xC1]); // mov rcx, rax
        b.jmp("pfd_trim");
        b.label("pfd_frac_digits");
        b.raw(&[0x48, 0x89, 0xC8]); // mov rax, rcx
        b.raw(&[0x31, 0xD2]); // xor edx, edx
        b.raw(&[0x49, 0xF7, 0xF3]); // div r11
        b.raw(&[0x80, 0xC2, 0x30]); // add dl, '0'
        b.raw(&[0x49, 0xFF, 0xCA]); // dec r10
        b.raw(&[0x41, 0x88, 0x12]); // mov [r10], dl
        b.raw(&[0x48, 0x89, 0xC1]); // mov rcx, rax
        b.raw(&[0x48, 0x85, 0xC9]); // test rcx, rcx
        b.jcc_rel32(0x85, "pfd_frac_digits"); // jnz
        b.raw(&[0x49, 0xFF, 0xCA]); // dec r10
        b.raw(&[0x41, 0xC6, 0x02, 0x2E]); // mov byte [r10], '.'
        b.label("pfd_int_start");
        b.raw(&[0x48, 0x89, 0xF0]); // mov rax, rsi
        b.raw(&[0x49, 0xC7, 0xC3, 0x0A, 0x00, 0x00, 0x00]); // mov r11, 10
        b.label("pfd_int_digits");
        b.raw(&[0x31, 0xD2]); // xor edx, edx
        b.raw(&[0x49, 0xF7, 0xF3]); // div r11
        b.raw(&[0x80, 0xC2, 0x30]); // add dl, '0'
        b.raw(&[0x49, 0xFF, 0xCA]); // dec r10
        b.raw(&[0x41, 0x88, 0x12]); // mov [r10], dl
        b.raw(&[0x48, 0x85, 0xC0]); // test rax, rax
        b.jcc_rel32(0x85, "pfd_int_digits"); // jnz
        b.raw(&[0x4D, 0x85, 0xC0]); // test r8, r8
        b.jcc_rel32(0x84, "pfd_finish"); // jz
        b.raw(&[0x49, 0xFF, 0xCA]); // dec r10
        b.raw(&[0x41, 0xC6, 0x02, 0x2D]); // mov byte [r10], '-'
        b.label("pfd_finish");
        b.raw(&[0x4C, 0x89, 0xCA]); // mov rdx, r9
        b.raw(&[0x4C, 0x29, 0xD2]); // sub rdx, r10
        b.jmp("pfd_push");
        b.label("pfd_special");
        b.raw(&[0x49, 0x89, 0xC0]); // mov r8, rax
        b.raw(&[0x49, 0xC1, 0xE8, 0x3F]); // shr r8, 63
        b.raw(&[0x48, 0x89, 0xC2]); // mov rdx, rax
        b.raw(&[0x49, 0xBB, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x0F, 0x00]); // movabs r11, 0x000FFFFF...
        b.raw(&[0x4C, 0x21, 0xDA]); // and rdx, r11
        b.jcc_rel32(0x85, "pfd_nan"); // jnz
        b.raw(&[0x4D, 0x85, 0xC0]); // test r8, r8
        b.jcc_rel32(0x84, "pfd_inf_pos"); // jz
        b.raw(&[0xC7, 0x44, 0x24, 0x10, 0x2D, 0x69, 0x6E, 0x66]); // "-inf" at rsp+16
        b.raw(&[0x48, 0xC7, 0xC2, 0x04, 0x00, 0x00, 0x00]); // mov rdx, 4
        b.jmp("pfd_special_push");
        b.label("pfd_inf_pos");
        b.raw(&[0xC7, 0x44, 0x24, 0x10, 0x69, 0x6E, 0x66, 0x00]); // "inf"
        b.raw(&[0x48, 0xC7, 0xC2, 0x03, 0x00, 0x00, 0x00]); // mov rdx, 3
        b.jmp("pfd_special_push");
        b.label("pfd_nan");
        b.raw(&[0xC7, 0x44, 0x24, 0x10, 0x4E, 0x61, 0x4E, 0x00]); // "NaN"
        b.raw(&[0x48, 0xC7, 0xC2, 0x03, 0x00, 0x00, 0x00]); // mov rdx, 3
        b.label("pfd_special_push");
        b.raw(&[0x4C, 0x8D, 0x54, 0x24, 0x10]); // lea r10, [rsp+16]
        b.label("pfd_push");
        b.raw(&[0x4C, 0x89, 0x14, 0x24]); // mov [rsp], r10 (slice.ptr)
        b.raw(&[0x48, 0x89, 0x54, 0x24, 0x08]); // mov [rsp+8], rdx (slice.len)
        b.raw(&[0x4C, 0x89, 0xE7]); // mov rdi, r12 (self)
        b.raw(&[0x48, 0x89, 0xE6]); // mov rsi, rsp (slice ptr)
        b.call_external("__li_string_push_str");
        b.raw(&[0x48, 0x83, 0xC4, 0x40]); // add rsp, 64
        b.raw(&[0x41, 0x5C, 0xC3]); // pop r12; ret
        b
    });

    // __li_string_push_bool(rdi=self ptr, rsi=0/1)：追加 真/假
    emit!("__li_string_push_bool", {
        let mut b = Builder::new();
        b.raw(&[0x85, 0xF6]); // test esi, esi
        b.raw(&[0xB8, 0x1F, 0x77, 0, 0]); // mov eax, 0x771F ('真')
        b.jcc_rel32(0x85, "pb_true"); // jnz
        b.raw(&[0xB8, 0x47, 0x50, 0, 0]); // mov eax, 0x5047 ('假')
        b.label("pb_true");
        b.raw(&[0x89, 0xC6]); // mov esi, eax
        b.call_external("__li_string_push_char");
        b.raw(&[0xC3]);
        b
    });

    // __li_string_push_char(rdi=self ptr, rsi=char code point)
    emit!("__li_string_push_char", {
        let mut b = Builder::new();
        b.raw(&[0x48, 0x83, 0xEC, 0x28]); // sub rsp, 40
        b.raw(&[0x49, 0x89, 0xF8]); // mov r8, rdi (self)
        b.raw(&[0x48, 0x8D, 0x44, 0x24, 0x10]); // lea rax, [rsp+16]
        b.raw(&[0x48, 0x89, 0x04, 0x24]); // mov [rsp], rax (slice.ptr)
        b.raw(&[0x81, 0xFE, 0x80, 0, 0, 0]); // cmp esi, 0x80
        b.jcc_rel32(0x83, "pc_two"); // jae
        b.raw(&[0x40, 0x88, 0x74, 0x24, 0x10]); // mov [rsp+16], sil
        b.raw(&[0x48, 0xC7, 0x44, 0x24, 0x08, 0x01, 0, 0, 0]); // mov qword [rsp+8], 1
        b.jmp("pc_push");
        b.label("pc_two");
        b.raw(&[0x81, 0xFE, 0x00, 0x08, 0, 0]); // cmp esi, 0x800
        b.jcc_rel32(0x83, "pc_three"); // jae
        b.raw(&[0x89, 0xF0]); // mov eax, esi
        b.raw(&[0xC1, 0xE8, 0x06]); // shr eax, 6
        b.raw(&[0x0D, 0xC0, 0, 0, 0]); // or eax, 0xC0
        b.raw(&[0x88, 0x44, 0x24, 0x10]); // mov [rsp+16], al
        b.raw(&[0x89, 0xF0]); // mov eax, esi
        b.raw(&[0x25, 0x3F, 0, 0, 0]); // and eax, 0x3F
        b.raw(&[0x0D, 0x80, 0, 0, 0]); // or eax, 0x80
        b.raw(&[0x88, 0x44, 0x24, 0x11]); // mov [rsp+17], al
        b.raw(&[0x48, 0xC7, 0x44, 0x24, 0x08, 0x02, 0, 0, 0]); // mov qword [rsp+8], 2
        b.jmp("pc_push");
        b.label("pc_three");
        b.raw(&[0x81, 0xFE, 0x00, 0x00, 0x01, 0x00]); // cmp esi, 0x10000
        b.jcc_rel32(0x83, "pc_four"); // jae
        b.raw(&[0x89, 0xF0]); // mov eax, esi
        b.raw(&[0xC1, 0xE8, 0x0C]); // shr eax, 12
        b.raw(&[0x0D, 0xE0, 0, 0, 0]); // or eax, 0xE0
        b.raw(&[0x88, 0x44, 0x24, 0x10]); // mov [rsp+16], al
        b.raw(&[0x89, 0xF0]);
        b.raw(&[0xC1, 0xE8, 0x06]); // shr eax, 6
        b.raw(&[0x25, 0x3F, 0, 0, 0]);
        b.raw(&[0x0D, 0x80, 0, 0, 0]);
        b.raw(&[0x88, 0x44, 0x24, 0x11]); // mov [rsp+17], al
        b.raw(&[0x89, 0xF0]);
        b.raw(&[0x25, 0x3F, 0, 0, 0]);
        b.raw(&[0x0D, 0x80, 0, 0, 0]);
        b.raw(&[0x88, 0x44, 0x24, 0x12]); // mov [rsp+18], al
        b.raw(&[0x48, 0xC7, 0x44, 0x24, 0x08, 0x03, 0, 0, 0]);
        b.jmp("pc_push");
        b.label("pc_four");
        b.raw(&[0x89, 0xF0]);
        b.raw(&[0xC1, 0xE8, 0x12]); // shr eax, 18
        b.raw(&[0x0D, 0xF0, 0, 0, 0]); // or eax, 0xF0
        b.raw(&[0x88, 0x44, 0x24, 0x10]);
        b.raw(&[0x89, 0xF0]);
        b.raw(&[0xC1, 0xE8, 0x0C]); // shr eax, 12
        b.raw(&[0x25, 0x3F, 0, 0, 0]);
        b.raw(&[0x0D, 0x80, 0, 0, 0]);
        b.raw(&[0x88, 0x44, 0x24, 0x11]);
        b.raw(&[0x89, 0xF0]);
        b.raw(&[0xC1, 0xE8, 0x06]);
        b.raw(&[0x25, 0x3F, 0, 0, 0]);
        b.raw(&[0x0D, 0x80, 0, 0, 0]);
        b.raw(&[0x88, 0x44, 0x24, 0x12]);
        b.raw(&[0x89, 0xF0]);
        b.raw(&[0x25, 0x3F, 0, 0, 0]);
        b.raw(&[0x0D, 0x80, 0, 0, 0]);
        b.raw(&[0x88, 0x44, 0x24, 0x13]); // mov [rsp+19], al
        b.raw(&[0x48, 0xC7, 0x44, 0x24, 0x08, 0x04, 0, 0, 0]);
        b.label("pc_push");
        b.raw(&[0x4C, 0x89, 0xC7]); // mov rdi, r8
        b.raw(&[0x48, 0x8D, 0x34, 0x24]); // lea rsi, [rsp]
        b.call_external("__li_string_push_str");
        b.raw(&[0x48, 0x83, 0xC4, 0x28, 0xC3]); // add rsp, 40; ret
        b
    });

    // __li_string_slice(rdi=ptr, rsi=len, rdx=start, rcx=end) -> sret r10
    emit!("__li_string_slice", {
        let mut b = Builder::new();
        b.raw(&[0x48, 0x85, 0xD2]); // test rdx, rdx
        b.jcc_rel32(0x88, "ss_panic"); // js
        b.raw(&[0x48, 0x85, 0xC9]); // test rcx, rcx
        b.jcc_rel32(0x88, "ss_panic"); // js
        b.raw(&[0x48, 0x39, 0xCA]); // cmp rdx, rcx
        b.jcc_rel32(0x87, "ss_panic"); // ja
        b.raw(&[0x48, 0x39, 0xF1]); // cmp rcx, rsi
        b.jcc_rel32(0x87, "ss_panic"); // ja
        b.raw(&[0x48, 0x39, 0xF2]); // cmp rdx, rsi
        b.jcc_rel32(0x83, "ss_start_ok"); // jae
        b.raw(&[0x0F, 0xB6, 0x04, 0x17]); // movzx eax, byte [rdi+rdx]
        b.raw(&[0x25, 0xC0, 0, 0, 0]); // and eax, 0xC0
        b.raw(&[0x3D, 0x80, 0, 0, 0]); // cmp eax, 0x80
        b.jcc_rel32(0x84, "ss_panic"); // je
        b.label("ss_start_ok");
        b.raw(&[0x48, 0x39, 0xF1]); // cmp rcx, rsi
        b.jcc_rel32(0x83, "ss_end_ok"); // jae
        b.raw(&[0x0F, 0xB6, 0x04, 0x0F]); // movzx eax, byte [rdi+rcx]
        b.raw(&[0x25, 0xC0, 0, 0, 0]);
        b.raw(&[0x3D, 0x80, 0, 0, 0]);
        b.jcc_rel32(0x84, "ss_panic"); // je
        b.label("ss_end_ok");
        b.raw(&[0x48, 0x01, 0xD7]); // add rdi, rdx
        b.raw(&[0x48, 0x29, 0xD1]); // sub rcx, rdx
        b.raw(&[0x49, 0x89, 0x3A]); // mov [r10], rdi
        b.raw(&[0x49, 0x89, 0x4A, 0x08]); // mov [r10+8], rcx
        b.raw(&[0x4C, 0x89, 0xD0, 0xC3]); // mov rax, r10; ret
        b.label("ss_panic");
        b.rip_disp(&[0x48, 0x8D, 0x3D], "ss_msg"); // lea rdi, [rip+msg]
        let msg = "字符串切片越界或不在 UTF-8 字符边界 (string slice out of bounds or not on a UTF-8 char boundary)\n";
        b.raw(&[0xBE]);
        b.raw(&(msg.len() as u32).to_le_bytes());
        b.call_external("__li_panic");
        b.label("ss_msg");
        b.raw(msg.as_bytes());
        b
    });

    // __li_string_concat(rdi=lhs16, rsi=rhs16) -> sret r10
    emit!("__li_string_concat", {
        let mut b = Builder::new();
        b.raw(&[0x41, 0x52]); // push r10
        b.raw(&[0x4C, 0x8B, 0x47, 0x08]); // mov r8, [rdi+8] (l1)
        b.raw(&[0x4C, 0x8B, 0x4E, 0x08]); // mov r9, [rsi+8] (l2)
        b.raw(&[0x4C, 0x89, 0xC1]); // mov rcx, r8
        b.raw(&[0x4C, 0x01, 0xC9]); // add rcx, r9
        b.raw(&[0x48, 0x85, 0xC9]); // test rcx, rcx
        b.jcc_rel32(0x84, "ct_empty"); // jz
        b.raw(&[0x57, 0x56, 0x41, 0x50, 0x41, 0x51]); // push rdi,rsi,r8,r9
        b.raw(&[0x48, 0x89, 0xCF]); // mov rdi, rcx
        b.raw(&[0xBE, 0x08, 0, 0, 0]);
        b.call_external("__li_alloc");
        b.raw(&[0x41, 0x59, 0x41, 0x58, 0x5E, 0x5F]); // pop r9,r8,rsi,rdi
        b.raw(&[0x41, 0x5A]); // pop r10
        b.raw(&[0x48, 0x85, 0xC0]); // test rax, rax
        b.jcc_rel32(0x84, "ct_zero"); // jz
        b.raw(&[0x48, 0x89, 0xFA]); // mov rdx, rdi (lhs)
        b.raw(&[0x49, 0x89, 0xF3]); // mov r11, rsi (rhs)
        b.raw(&[0x49, 0x89, 0x02]); // mov [r10], rax
        b.raw(&[0x4C, 0x89, 0xC1]); // mov rcx, r8
        b.raw(&[0x4C, 0x01, 0xC9]); // add rcx, r9
        b.raw(&[0x49, 0x89, 0x4A, 0x08]); // mov [r10+8], rcx
        b.raw(&[0x48, 0x8B, 0x32]); // mov rsi, [rdx]
        b.raw(&[0x48, 0x89, 0xC7]); // mov rdi, rax
        b.raw(&[0x4C, 0x89, 0xC1]); // mov rcx, r8
        b.raw(&[0xF3, 0xA4]); // rep movsb
        b.raw(&[0x49, 0x8B, 0x33]); // mov rsi, [r11]
        b.raw(&[0x4C, 0x89, 0xC9]); // mov rcx, r9
        b.raw(&[0xF3, 0xA4]); // rep movsb
        b.raw(&[0x4C, 0x89, 0xD0, 0xC3]); // mov rax, r10; ret
        b.label("ct_empty");
        b.raw(&[0x41, 0x5A]); // pop r10
        b.label("ct_zero");
        b.raw(&[0x49, 0xC7, 0x02, 0, 0, 0, 0]);
        b.raw(&[0x49, 0xC7, 0x42, 0x08, 0, 0, 0, 0]);
        b.raw(&[0x4C, 0x89, 0xD0, 0xC3]);
        b
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runtime_exports_expected_symbols_and_main_call_relocation() {
        let object = runtime_object("主");
        let names: Vec<&str> = object.symbols.iter().map(|s| s.name.as_str()).collect();
        assert!(names.contains(&"_start"));
        assert!(names.contains(&"__li_write_str"));
        assert!(names.contains(&"__li_print_i64"));
        assert!(names.contains(&"__li_assert_fail"));
        assert!(names.contains(&"__li_exit"));
        assert_eq!(object.symbols[0].name, "_start");
        assert_eq!(object.symbols[0].offset, 0);
        assert_eq!(object.relocations.len(), 1);
        assert_eq!(object.relocations[0].symbol, "主");
        assert_eq!(object.relocations[0].offset, 7);
        // call 主 的操作码位于偏移 6
        assert_eq!(object.code[6], 0xE8);
    }

    #[test]
    fn runtime_machine_code_is_non_empty_and_offsets_are_in_range() {
        let object = runtime_object("主");
        assert!(object.code.len() > 100);
        for reloc in &object.relocations {
            assert!(reloc.offset + 4 <= object.code.len());
        }
        for symbol in &object.symbols {
            assert!(symbol.offset < object.code.len());
        }
    }
}
