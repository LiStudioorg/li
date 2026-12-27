//! AArch64 模拟执行器：仅用于在非 macOS 宿主上交叉验证原生后端产出的 Mach-O 可执行文件语义。 | EN: AArch64 emulator: used only to cross-check the semantics of Mach-O executables produced by the native backend on non-macOS hosts.
//! 支持自研后端发射的指令子集、LC_UNIXTHREAD 入口、write/exit 系统调用。 | EN: Supports the instruction subset emitted by the in-house backend, LC_UNIXTHREAD entry, and write/exit syscalls.
//! 它不是 li 的正式执行引擎（正式执行引擎是自研原生编译链）。 | EN: It is the cross-check/emulation helper, not the production execution engine (which is the native compiler).

use crate::macho_link;

pub struct EmuResult {
    pub exit_code: i32,
    pub stdout: String,
    pub stderr: String,
    pub steps: u64,
}

const STACK_SIZE: u64 = 64 * 1024;

struct Machine {
    text_mem: Vec<u8>, // 从 MACHO_IMAGE_BASE 起映射的 __TEXT 文件镜像（按页补齐） | EN: __TEXT file image mapped from MACHO_IMAGE_BASE (padded by page)
    vm_base: u64,
    stack: Vec<u8>,
    stack_base: u64,
    x: [u64; 31],
    sp: u64,
    pc: u64,
    flag_n: bool,
    flag_z: bool,
    flag_c: bool,
    flag_v: bool,
    stdout: String,
    stderr: String,
}

fn sext(v: u64, bits: u32) -> i64 {
    let shift = 64 - bits;
    ((v << shift) as i64) >> shift
}

impl Machine {
    fn reg(&self, r: u32) -> u64 {
        if r == 31 {
            0
        } else {
            self.x[r as usize]
        }
    }
    fn set_reg(&mut self, r: u32, v: u64) {
        if r != 31 {
            self.x[r as usize] = v;
        }
    }
    fn reg_or_sp(&self, r: u32) -> u64 {
        if r == 31 {
            self.sp
        } else {
            self.x[r as usize]
        }
    }
    fn set_reg_or_sp(&mut self, r: u32, v: u64) {
        if r == 31 {
            self.sp = v;
        } else {
            self.x[r as usize] = v;
        }
    }

    fn map_read(&self, addr: u64, len: usize) -> Result<(bool, usize), String> {
        if addr >= self.vm_base && addr + len as u64 <= self.vm_base + self.text_mem.len() as u64 {
            return Ok((true, (addr - self.vm_base) as usize));
        }
        if addr >= self.stack_base && addr + len as u64 <= self.stack_base + self.stack.len() as u64 {
            return Ok((false, (addr - self.stack_base) as usize));
        }
        Err(format!("模拟器内存越界：读取地址 0x{:X} 长度 {}", addr, len))
    }

    fn read_bytes(&self, addr: u64, len: usize) -> Result<Vec<u8>, String> {
        let (is_text, off) = self.map_read(addr, len)?;
        let buf = if is_text { &self.text_mem } else { &self.stack };
        Ok(buf[off..off + len].to_vec())
    }
    fn load_u64(&self, addr: u64) -> Result<u64, String> {
        if addr % 8 != 0 {
            return Err(format!("模拟器：未对齐的 64 位加载地址 0x{:X}", addr));
        }
        let b = self.read_bytes(addr, 8)?;
        let mut a = [0u8; 8];
        a.copy_from_slice(&b);
        Ok(u64::from_le_bytes(a))
    }
    fn store_u64(&mut self, addr: u64, v: u64) -> Result<(), String> {
        if addr % 8 != 0 {
            return Err(format!("模拟器：未对齐的 64 位存储地址 0x{:X}", addr));
        }
        let (is_text, off) = self.map_read(addr, 8)?;
        if is_text {
            return Err(format!("模拟器：拒绝写入 __TEXT 地址 0x{:X}（只读段）", addr));
        }
        self.stack[off..off + 8].copy_from_slice(&v.to_le_bytes());
        Ok(())
    }

    fn cmp_flags(&mut self, a: u64, b: u64) {
        let res = a.wrapping_sub(b);
        self.flag_n = (res as i64) < 0;
        self.flag_z = res == 0;
        self.flag_c = a >= b;
        let sa = a as i64;
        let sb = b as i64;
        self.flag_v = ((sa ^ sb) & (sa ^ (res as i64))) < 0;
    }

    fn cond(&self, c: u32) -> bool {
        match c {
            0 => self.flag_z,                 // EQ
            1 => !self.flag_z,                // NE
            2 => self.flag_c,                 // HS
            3 => !self.flag_c,                // LO
            10 => self.flag_n == self.flag_v, // GE
            11 => self.flag_n != self.flag_v, // LT
            12 => !self.flag_z && self.flag_n == self.flag_v, // GT
            13 => self.flag_z || self.flag_n != self.flag_v,  // LE
            _ => false,
        }
    }
}

/// 运行 Mach-O 可执行文件镜像（仅自研后端生成的指令子集） | EN: Run a Mach-O executable image (only the instruction subset produced by the in-house backend)
pub fn run_executable(exe: &[u8], max_steps: u64) -> Result<EmuResult, String> {
    let info = macho_link::inspect_executable(exe)?;
    let mut text_mem = exe.to_vec();
    let pages = ((text_mem.len() as u64 + 0x3FFF) / 0x4000) * 0x4000;
    text_mem.resize(pages as usize, 0);
    let stack_top = 0x0000_0000_7FFF_0000u64;
    let mut m = Machine {
        text_mem,
        vm_base: info.vm_base,
        stack: vec![0u8; STACK_SIZE as usize],
        stack_base: stack_top - STACK_SIZE,
        x: [0u64; 31],
        sp: stack_top,
        pc: info.entry_pc,
        flag_n: false,
        flag_z: false,
        flag_c: false,
        flag_v: false,
        stdout: String::new(),
        stderr: String::new(),
    };
    let mut steps = 0u64;
    loop {
        if steps >= max_steps {
            return Err(format!("模拟器：执行步数超过上限 {}（可能死循环）", max_steps));
        }
        steps += 1;
        if m.pc % 4 != 0 {
            return Err(format!("模拟器：PC 0x{:X} 未对齐", m.pc));
        }
        let (is_text, off) = m.map_read(m.pc, 4)?;
        if !is_text {
            return Err(format!("模拟器：PC 0x{:X} 不在 __TEXT 段", m.pc));
        }
        let insn = u32::from_le_bytes([
            m.text_mem[off],
            m.text_mem[off + 1],
            m.text_mem[off + 2],
            m.text_mem[off + 3],
        ]);
        let pc = m.pc;
        let next_pc = pc + 4;

        // ---- 分支与返回 ---- | EN: branches and returns
        if insn == 0xD503201F || insn == 0xD65F03C0 {
            if insn == 0xD503201F {
                m.pc = next_pc;
            } else {
                let lr = m.reg(30);
                if lr == 0 {
                    return Ok(EmuResult { exit_code: 0, stdout: m.stdout, stderr: m.stderr, steps });
                }
                m.pc = lr;
            }
            continue;
        }
        if (insn & 0xFC00_0000) == 0x1400_0000 {
            let imm26 = sext((insn & 0x03FF_FFFF) as u64, 26);
            m.pc = (pc as i64 + imm26 * 4) as u64;
            continue;
        }
        if (insn & 0xFC00_0000) == 0x9400_0000 {
            let imm26 = sext((insn & 0x03FF_FFFF) as u64, 26);
            m.x[30] = next_pc;
            m.pc = (pc as i64 + imm26 * 4) as u64;
            continue;
        }
        if (insn & 0xFF00_0010) == 0x5400_0000 {
            let imm19 = sext(((insn >> 5) & 0x7FFFF) as u64, 19);
            let cond = insn & 15;
            m.pc = if m.cond(cond) { (pc as i64 + imm19 * 4) as u64 } else { next_pc };
            continue;
        }
        // ---- 系统调用 ---- | EN: system calls
        if (insn & 0xFFE0_001F) == 0xD400_0001 {
            let imm = (insn >> 5) & 0xFFFF;
            if imm != 0x80 {
                return Err(format!("模拟器：不支持的 svc #{}", imm));
            }
            let nr = m.reg(16);
            match nr {
                1 => {
                    let code = m.reg(0) as i64 as i32;
                    return Ok(EmuResult { exit_code: code, stdout: m.stdout, stderr: m.stderr, steps });
                }
                4 => {
                    let fd = m.reg(0) as i64;
                    let buf = m.reg(1);
                    let len = m.reg(2) as usize;
                    let bytes = m.read_bytes(buf, len)?;
                    let s = String::from_utf8_lossy(&bytes).to_string();
                    if fd == 2 {
                        m.stderr.push_str(&s);
                    } else {
                        m.stdout.push_str(&s);
                    }
                    m.set_reg(0, len as u64);
                    m.pc = next_pc;
                    continue;
                }
                other => return Err(format!("模拟器：不支持的 macOS 系统调用号 {}", other)),
            }
        }
        // ---- MOVZ / MOVK ----
        if (insn & 0x7F80_0000) == 0x5280_0000 {
            let hw = (insn >> 21) & 3;
            let imm16 = ((insn >> 5) & 0xFFFF) as u64;
            let rd = insn & 31;
            m.set_reg(rd, imm16 << (16 * hw));
            m.pc = next_pc;
            continue;
        }
        if (insn & 0x7F80_0000) == 0x7280_0000 {
            let hw = (insn >> 21) & 3;
            let imm16 = ((insn >> 5) & 0xFFFF) as u64;
            let rd = insn & 31;
            let old = m.reg(rd);
            let mask = !(0xFFFFu64 << (16 * hw));
            m.set_reg(rd, (old & mask) | (imm16 << (16 * hw)));
            m.pc = next_pc;
            continue;
        }
        // ---- CSET / CSINC ----
        if (insn & 0xFFFF_0FE0) == 0x9A9F_07E0 {
            let rd = insn & 31;
            let enc_cond = (insn >> 12) & 15;
            let real_cond = enc_cond ^ 1;
            let v = if m.cond(real_cond) { 1u64 } else { 0u64 };
            m.set_reg(rd, v);
            m.pc = next_pc;
            continue;
        }
        // ---- 立即数算术 ---- | EN: immediate arithmetic
        if (insn & 0xFF80_0000) == 0x9100_0000 || (insn & 0xFF80_0000) == 0xD100_0000 || (insn & 0xFF80_0000) == 0xF100_0000 {
            let is_sub = (insn & 0x4000_0000) != 0;
            let is_subs = (insn & 0x2000_0000) != 0; // bit 29 置位表示 SUBS | EN: bit 29 set means SUBS
            let imm12 = ((insn >> 10) & 0xFFF) as u64;
            let rn = (insn >> 5) & 31;
            let rd = insn & 31;
            let a = m.reg_or_sp(rn);
            let res = if is_sub { a.wrapping_sub(imm12) } else { a.wrapping_add(imm12) };
            if is_subs {
                m.cmp_flags(a, imm12);
                if rd != 31 {
                    m.set_reg(rd, res);
                }
            } else {
                m.set_reg_or_sp(rd, res);
            }
            m.pc = next_pc;
            continue;
        }
        // ---- 寄存器算术 ---- | EN: register arithmetic
        if (insn & 0xFFE0_FC00) == 0x8B00_0000
            || (insn & 0xFFE0_FC00) == 0xCB00_0000
            || (insn & 0xFFE0_FC00) == 0xEB00_0000
            || (insn & 0xFFE0_FC00) == 0x8A00_0000
            || (insn & 0xFFE0_FC00) == 0xAA00_0000
            || (insn & 0xFFE0_FC00) == 0xCA00_0000
        {
            let op = insn & 0xFFE0_FC00;
            let rm = (insn >> 16) & 31;
            let rn = (insn >> 5) & 31;
            let rd = insn & 31;
            let a = m.reg(rn);
            let b = m.reg(rm);
            match op {
                0x8B00_0000 => m.set_reg(rd, a.wrapping_add(b)),
                0xCB00_0000 => m.set_reg(rd, a.wrapping_sub(b)),
                0xEB00_0000 => {
                    m.cmp_flags(a, b);
                    if rd != 31 {
                        m.set_reg(rd, a.wrapping_sub(b));
                    }
                }
                0x8A00_0000 => m.set_reg(rd, a & b),
                0xAA00_0000 => m.set_reg(rd, a | b),
                _ => m.set_reg(rd, a ^ b),
            }
            m.pc = next_pc;
            continue;
        }
        // ---- MUL / MADD ----
        if (insn & 0xFFE0_FC00) == 0x9B00_7C00 {
            let rm = (insn >> 16) & 31;
            let rn = (insn >> 5) & 31;
            let ra = (insn >> 10) & 31;
            let rd = insn & 31;
            let v = m.reg(ra).wrapping_add(m.reg(rn).wrapping_mul(m.reg(rm)));
            m.set_reg(rd, v);
            m.pc = next_pc;
            continue;
        }
        // ---- MSUB ----
        if (insn & 0xFFE0_8000) == 0x9B00_8000 {
            let rm = (insn >> 16) & 31;
            let ra = (insn >> 10) & 31;
            let rn = (insn >> 5) & 31;
            let rd = insn & 31;
            let v = m.reg(ra).wrapping_sub(m.reg(rn).wrapping_mul(m.reg(rm)));
            m.set_reg(rd, v);
            m.pc = next_pc;
            continue;
        }
        // ---- SDIV ----
        if (insn & 0xFFE0_FC00) == 0x9AC0_0C00 {
            let rm = (insn >> 16) & 31;
            let rn = (insn >> 5) & 31;
            let rd = insn & 31;
            let a = m.reg(rn) as i64;
            let b = m.reg(rm) as i64;
            if b == 0 {
                return Err(format!("模拟器：SDIV 除以零（PC=0x{:X}）", pc));
            }
            let v = if a == i64::MIN && b == -1 { i64::MIN } else { a / b };
            m.set_reg(rd, v as u64);
            m.pc = next_pc;
            continue;
        }
        // ---- UDIV ----
        if (insn & 0xFFE0_FC00) == 0x9AC0_0800 {
            let rm = (insn >> 16) & 31;
            let rn = (insn >> 5) & 31;
            let rd = insn & 31;
            let b = m.reg(rm);
            let a = m.reg(rn);
            let v = if b == 0 { 0 } else { a / b };
            m.set_reg(rd, v);
            m.pc = next_pc;
            continue;
        }
        // ---- STRB (unsigned offset) ----
        if (insn & 0xFFC0_0000) == 0x3900_0000 {
            let rt = insn & 31;
            let rn = (insn >> 5) & 31;
            let imm12 = ((insn >> 10) & 0xFFF) as u64;
            let addr = m.reg_or_sp(rn).wrapping_add(imm12);
            let val = (m.reg(rt) & 0xFF) as u8;
            let (is_text, off) = m.map_read(addr, 1)?;
            if is_text {
                return Err(format!("模拟器：拒绝写入 __TEXT 地址 0x{:X}（只读段）", addr));
            }
            m.stack[off] = val;
            m.pc = next_pc;
            continue;
        }
        // ---- 移位 ---- | EN: shifts
        if (insn & 0xFFE0_FC00) == 0x9AC0_2000 || (insn & 0xFFE0_FC00) == 0x9AC0_2400 || (insn & 0xFFE0_FC00) == 0x9AC0_2800 {
            let op = insn & 0xFFE0_FC00;
            let rm = ((insn >> 16) & 31) as u32;
            let rn = (insn >> 5) & 31;
            let rd = insn & 31;
            let sh = (m.reg(rm) as u32) & 63;
            let v = match op {
                0x9AC0_2000 => m.reg(rn) << sh,
                0x9AC0_2400 => m.reg(rn) >> sh,
                _ => ((m.reg(rn) as i64) >> sh) as u64,
            };
            m.set_reg(rd, v);
            m.pc = next_pc;
            continue;
        }
        // ---- LDR / STR (unsigned offset) ----
        if (insn & 0xFFC0_0000) == 0xF940_0000 || (insn & 0xFFC0_0000) == 0xF900_0000 {
            let is_load = (insn & 0xFFC0_0000) == 0xF940_0000;
            let rt = insn & 31;
            let rn = (insn >> 5) & 31;
            let imm12 = ((insn >> 10) & 0xFFF) as u64 * 8;
            let addr = m.reg_or_sp(rn).wrapping_add(imm12);
            if is_load {
                let v = m.load_u64(addr)?;
                m.set_reg(rt, v);
            } else {
                m.store_u64(addr, m.reg(rt))?;
            }
            m.pc = next_pc;
            continue;
        }
        // ---- STP pre-index ----
        if (insn & 0xFFC0_0000) == 0xA980_0000 {
            let rt1 = insn & 31;
            let rn = (insn >> 5) & 31;
            let rt2 = (insn >> 10) & 31;
            let imm7 = sext(((insn >> 15) & 0x7F) as u64, 7) * 8;
            let base = m.reg_or_sp(rn).wrapping_add(imm7 as u64);
            m.store_u64(base, m.reg(rt1))?;
            m.store_u64(base + 8, m.reg(rt2))?;
            m.set_reg_or_sp(rn, base);
            m.pc = next_pc;
            continue;
        }
        // ---- LDP post-index ----
        if (insn & 0xFFC0_0000) == 0xA8C0_0000 {
            let rt1 = insn & 31;
            let rn = (insn >> 5) & 31;
            let rt2 = (insn >> 10) & 31;
            let imm7 = sext(((insn >> 15) & 0x7F) as u64, 7) * 8;
            let base = m.reg_or_sp(rn);
            let v1 = m.load_u64(base)?;
            let v2 = m.load_u64(base + 8)?;
            m.set_reg(rt1, v1);
            m.set_reg(rt2, v2);
            m.set_reg_or_sp(rn, base.wrapping_add(imm7 as u64));
            m.pc = next_pc;
            continue;
        }
        // ---- ADRP ----
        if (insn & 0x9F00_0000) == 0x9000_0000 {
            let rd = insn & 31;
            let immlo = ((insn >> 29) & 3) as u64;
            let immhi = ((insn >> 5) & 0x7FFFF) as u64;
            let imm = sext((immhi << 2) | immlo, 21) << 12;
            let base = pc & !0xFFF;
            m.set_reg(rd, (base as i64 + imm) as u64);
            m.pc = next_pc;
            continue;
        }
        return Err(format!("模拟器：不支持的指令 0x{:08X}（PC=0x{:X}）", insn, pc));
    }
}