//! 自研字节码格式（LIBC v1）、函数对象序列化、字节码链接器与字节码验证器。
//!
//! 设计要点：
//! - 所有指令为 1 字节操作码 + 定长操作数（u32 / i64 / f64），小端序；
//! - 函数对象（FunctionObj）是可重定位单元：CALL 以符号重定位，字符串引用函数内局部池；
//! - 链接器负责：符号解析、CALL 重定位、字符串池合并去重、不可达函数消除、测试入口合成；
//! - 链接产物 `.libc` 带分区表与 CRC32 校验，验证器做结构 + 栈深度数据流校验。

use crate::lir::*;
use std::collections::{HashMap, VecDeque};

// ============================ 内建原语表 ============================

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Builtin {
    Print = 0,
    Println = 1,
    PrintI64 = 2,
    PrintlnI64 = 3,
    PrintlnF64 = 4,
    Panic = 5,
    Target = 6,
    Stage = 7,
    Env = 8,
    StrFromI64 = 9,
    StrFromF64 = 10,
    SysExit = 11,
    ReadFile = 12,
    WriteFile = 13,
    TimeMs = 14,
    TcpConnect = 15,
    TcpSend = 16,
    TcpRecv = 17,
    TcpClose = 18,
    TestBegin = 19,
    TestEnd = 20,
    StrByte = 21,
    StrSlice = 22,
    StrOrd = 23,
}

impl Builtin {
    pub fn from_name(s: &str) -> Option<Builtin> {
        Some(match s {
            "__print" => Builtin::Print,
            "__println" => Builtin::Println,
            "__print_i64" => Builtin::PrintI64,
            "__println_i64" => Builtin::PrintlnI64,
            "__println_f64" => Builtin::PrintlnF64,
            "__panic" => Builtin::Panic,
            "__target" => Builtin::Target,
            "__stage" => Builtin::Stage,
            "__env" => Builtin::Env,
            "__str_from_i64" => Builtin::StrFromI64,
            "__str_from_f64" => Builtin::StrFromF64,
            "__sys_exit" => Builtin::SysExit,
            "__sys_read_file" => Builtin::ReadFile,
            "__sys_write_file" => Builtin::WriteFile,
            "__sys_time_ms" => Builtin::TimeMs,
            "__tcp_connect" => Builtin::TcpConnect,
            "__tcp_send" => Builtin::TcpSend,
            "__tcp_recv" => Builtin::TcpRecv,
            "__tcp_close" => Builtin::TcpClose,
            "__test_begin" => Builtin::TestBegin,
            "__test_end" => Builtin::TestEnd,
            "__str_byte" => Builtin::StrByte,
            "__str_slice" => Builtin::StrSlice,
            "__str_ord" => Builtin::StrOrd,
            _ => return None,
        })
    }

    pub fn from_id(id: u32) -> Option<Builtin> {
        Some(match id {
            0 => Builtin::Print,
            1 => Builtin::Println,
            2 => Builtin::PrintI64,
            3 => Builtin::PrintlnI64,
            4 => Builtin::PrintlnF64,
            5 => Builtin::Panic,
            6 => Builtin::Target,
            7 => Builtin::Stage,
            8 => Builtin::Env,
            9 => Builtin::StrFromI64,
            10 => Builtin::StrFromF64,
            11 => Builtin::SysExit,
            12 => Builtin::ReadFile,
            13 => Builtin::WriteFile,
            14 => Builtin::TimeMs,
            15 => Builtin::TcpConnect,
            16 => Builtin::TcpSend,
            17 => Builtin::TcpRecv,
            18 => Builtin::TcpClose,
            19 => Builtin::TestBegin,
            20 => Builtin::TestEnd,
            21 => Builtin::StrByte,
            22 => Builtin::StrSlice,
            23 => Builtin::StrOrd,
            _ => return None,
        })
    }

    pub fn name(&self) -> &'static str {
        match self {
            Builtin::Print => "__print",
            Builtin::Println => "__println",
            Builtin::PrintI64 => "__print_i64",
            Builtin::PrintlnI64 => "__println_i64",
            Builtin::PrintlnF64 => "__println_f64",
            Builtin::Panic => "__panic",
            Builtin::Target => "__target",
            Builtin::Stage => "__stage",
            Builtin::Env => "__env",
            Builtin::StrFromI64 => "__str_from_i64",
            Builtin::StrFromF64 => "__str_from_f64",
            Builtin::SysExit => "__sys_exit",
            Builtin::ReadFile => "__sys_read_file",
            Builtin::WriteFile => "__sys_write_file",
            Builtin::TimeMs => "__sys_time_ms",
            Builtin::TcpConnect => "__tcp_connect",
            Builtin::TcpSend => "__tcp_send",
            Builtin::TcpRecv => "__tcp_recv",
            Builtin::TcpClose => "__tcp_close",
            Builtin::TestBegin => "__test_begin",
            Builtin::TestEnd => "__test_end",
            Builtin::StrByte => "__str_byte",
            Builtin::StrSlice => "__str_slice",
            Builtin::StrOrd => "__str_ord",
        }
    }

}

// 上面 arity 写法容易出错，改用显式查表函数。
pub fn builtin_arity(id: Builtin) -> usize {
    match id {
        Builtin::Print => 1,
        Builtin::Println => 1,
        Builtin::PrintI64 => 1,
        Builtin::PrintlnI64 => 1,
        Builtin::PrintlnF64 => 1,
        Builtin::Panic => 1,
        Builtin::Target => 0,
        Builtin::Stage => 0,
        Builtin::Env => 1,
        Builtin::StrFromI64 => 1,
        Builtin::StrFromF64 => 1,
        Builtin::SysExit => 1,
        Builtin::ReadFile => 1,
        Builtin::WriteFile => 2,
        Builtin::TimeMs => 0,
        Builtin::TcpConnect => 2,
        Builtin::TcpSend => 2,
        Builtin::TcpRecv => 2,
        Builtin::TcpClose => 1,
        Builtin::TestBegin => 1,
        Builtin::TestEnd => 0,
        Builtin::StrByte => 2,
        Builtin::StrSlice => 3,
        Builtin::StrOrd => 2,
    }
}

/// 返回内建原语对应的“不安全操作类别”，None 表示安全原语
pub fn builtin_unsafe_kind(id: Builtin) -> Option<&'static str> {
    match id {
        Builtin::SysExit => Some("syscall.exit"),
        Builtin::ReadFile => Some("syscall.read_file"),
        Builtin::WriteFile => Some("syscall.write_file"),
        Builtin::TimeMs => Some("syscall.time_ms"),
        Builtin::TcpConnect => Some("syscall.tcp_connect"),
        Builtin::TcpSend => Some("syscall.tcp_send"),
        Builtin::TcpRecv => Some("syscall.tcp_recv"),
        Builtin::TcpClose => Some("syscall.tcp_close"),
        _ => None,
    }
}

// ============================ 操作码定义 ============================

pub const OP_NOP: u8 = 0;
pub const OP_PUSH_I64: u8 = 1;
pub const OP_PUSH_F64: u8 = 2;
pub const OP_PUSH_STR: u8 = 3;
pub const OP_PUSH_TRUE: u8 = 4;
pub const OP_PUSH_FALSE: u8 = 5;
pub const OP_PUSH_UNIT: u8 = 6;
pub const OP_POP: u8 = 7;
pub const OP_DUP: u8 = 8;
pub const OP_LOAD: u8 = 9;
pub const OP_STORE: u8 = 10;

pub const OP_ADD_I: u8 = 16;
pub const OP_SUB_I: u8 = 17;
pub const OP_MUL_I: u8 = 18;
pub const OP_DIV_I: u8 = 19;
pub const OP_REM_I: u8 = 20;
pub const OP_NEG_I: u8 = 21;
pub const OP_ADD_F: u8 = 22;
pub const OP_SUB_F: u8 = 23;
pub const OP_MUL_F: u8 = 24;
pub const OP_DIV_F: u8 = 25;
pub const OP_NEG_F: u8 = 26;
pub const OP_ADD_S: u8 = 27;
pub const OP_EQ_I: u8 = 28;
pub const OP_NE_I: u8 = 29;
pub const OP_LT_I: u8 = 30;
pub const OP_LE_I: u8 = 31;
pub const OP_GT_I: u8 = 32;
pub const OP_GE_I: u8 = 33;
pub const OP_EQ_F: u8 = 34;
pub const OP_NE_F: u8 = 35;
pub const OP_LT_F: u8 = 36;
pub const OP_LE_F: u8 = 37;
pub const OP_GT_F: u8 = 38;
pub const OP_GE_F: u8 = 39;
pub const OP_EQ_S: u8 = 40;
pub const OP_NE_S: u8 = 41;
pub const OP_NOT: u8 = 42;
pub const OP_AND: u8 = 43;
pub const OP_OR: u8 = 44;
pub const OP_EQ_B: u8 = 45;
pub const OP_NE_B: u8 = 46;
pub const OP_CAST_I2F: u8 = 47;
pub const OP_CAST_F2I: u8 = 48;
pub const OP_BIT_AND: u8 = 49;
pub const OP_BIT_OR: u8 = 50;
pub const OP_BIT_XOR: u8 = 51;
pub const OP_SHL: u8 = 52;
pub const OP_SHR: u8 = 53;

pub const OP_JMP: u8 = 60;
pub const OP_JZ: u8 = 61;
pub const OP_JNZ: u8 = 62;
pub const OP_CALL: u8 = 63;
pub const OP_CALL_BUILTIN: u8 = 64;
pub const OP_RET: u8 = 65;

pub const OP_ARR_NEW: u8 = 70;
pub const OP_ARR_LIT: u8 = 71;
pub const OP_ARR_GET: u8 = 72;
pub const OP_ARR_SET: u8 = 73;
pub const OP_ARR_LEN: u8 = 74;
pub const OP_ARR_PUSH: u8 = 75;
pub const OP_ARR_POP: u8 = 76;
pub const OP_ARR_CLONE: u8 = 77;
pub const OP_STR_CLONE: u8 = 78;
pub const OP_STR_LEN: u8 = 79;
pub const OP_STR_BYTE: u8 = 80;
pub const OP_STR_SLICE: u8 = 81;
pub const OP_STRUCT_NEW: u8 = 82;
pub const OP_FIELD_GET: u8 = 83;
pub const OP_FIELD_SET: u8 = 84;

/// 返回操作码后随的操作数字节数；非指令首字节返回 None
pub fn operand_size(op: u8) -> Option<usize> {
    Some(match op {
        // 无操作数指令
        OP_NOP | OP_PUSH_TRUE | OP_PUSH_FALSE | OP_PUSH_UNIT | OP_POP | OP_DUP | OP_ADD_I
        | OP_SUB_I | OP_MUL_I | OP_DIV_I | OP_REM_I | OP_NEG_I | OP_ADD_F | OP_SUB_F
        | OP_MUL_F | OP_DIV_F | OP_NEG_F | OP_ADD_S | OP_EQ_I | OP_NE_I | OP_LT_I | OP_LE_I
        | OP_GT_I | OP_GE_I | OP_EQ_F | OP_NE_F | OP_LT_F | OP_LE_F | OP_GT_F | OP_GE_F
        | OP_EQ_S | OP_NE_S | OP_NOT | OP_AND | OP_OR | OP_EQ_B | OP_NE_B | OP_CAST_I2F
        | OP_CAST_F2I | OP_BIT_AND | OP_BIT_OR | OP_BIT_XOR | OP_SHL | OP_SHR | OP_RET
        | OP_ARR_GET | OP_ARR_SET | OP_ARR_LEN | OP_ARR_PUSH | OP_ARR_POP | OP_ARR_CLONE
        | OP_STR_CLONE | OP_STR_LEN | OP_STR_BYTE | OP_STR_SLICE => 0,
        // 8 字节立即数
        OP_PUSH_I64 | OP_PUSH_F64 => 8,
        // 4 字节操作数
        OP_PUSH_STR | OP_LOAD | OP_STORE | OP_JMP | OP_JZ | OP_JNZ | OP_CALL
        | OP_CALL_BUILTIN | OP_ARR_NEW | OP_ARR_LIT | OP_STRUCT_NEW | OP_FIELD_GET | OP_FIELD_SET => 4,
        _ => return None,
    })
}

// ============================ 函数对象 ============================

#[derive(Clone, Debug)]
pub struct CallReloc {
    pub offset: u32, // CALL 指令 u32 操作数在 code 中的偏移
    pub sym: String,
}

#[derive(Clone, Debug)]
pub struct FunctionObj {
    pub sym: String,
    pub params: Vec<Ty>,
    pub ret: Ty,
    pub local_count: u32,
    pub max_stack: u32,
    pub code: Vec<u8>,
    pub relocs: Vec<CallReloc>,
    pub strings: Vec<String>,
    pub is_test: bool,
}

fn put_u32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}
fn put_i64(out: &mut Vec<u8>, v: i64) {
    out.extend_from_slice(&v.to_le_bytes());
}
fn put_f64(out: &mut Vec<u8>, v: f64) {
    out.extend_from_slice(&v.to_bits().to_le_bytes());
}
fn read_u32(code: &[u8], p: usize) -> Result<u32, String> {
    if p + 4 > code.len() {
        return Err("字节码越界：u32 操作数不完整".into());
    }
    Ok(u32::from_le_bytes([code[p], code[p + 1], code[p + 2], code[p + 3]]))
}
fn read_i64(code: &[u8], p: usize) -> Result<i64, String> {
    if p + 8 > code.len() {
        return Err("字节码越界：i64 操作数不完整".into());
    }
    let mut b = [0u8; 8];
    b.copy_from_slice(&code[p..p + 8]);
    Ok(i64::from_le_bytes(b))
}

fn bin_opcode(op: LBinOp) -> u8 {
    match op {
        LBinOp::AddI => OP_ADD_I,
        LBinOp::SubI => OP_SUB_I,
        LBinOp::MulI => OP_MUL_I,
        LBinOp::DivI => OP_DIV_I,
        LBinOp::RemI => OP_REM_I,
        LBinOp::AddF => OP_ADD_F,
        LBinOp::SubF => OP_SUB_F,
        LBinOp::MulF => OP_MUL_F,
        LBinOp::DivF => OP_DIV_F,
        LBinOp::AddStr => OP_ADD_S,
        LBinOp::EqI => OP_EQ_I,
        LBinOp::NeI => OP_NE_I,
        LBinOp::LtI => OP_LT_I,
        LBinOp::LeI => OP_LE_I,
        LBinOp::GtI => OP_GT_I,
        LBinOp::GeI => OP_GE_I,
        LBinOp::EqF => OP_EQ_F,
        LBinOp::NeF => OP_NE_F,
        LBinOp::LtF => OP_LT_F,
        LBinOp::LeF => OP_LE_F,
        LBinOp::GtF => OP_GT_F,
        LBinOp::GeF => OP_GE_F,
        LBinOp::EqStr => OP_EQ_S,
        LBinOp::NeStr => OP_NE_S,
        LBinOp::EqBool => OP_EQ_B,
        LBinOp::NeBool => OP_NE_B,
        LBinOp::AndBool => OP_AND,
        LBinOp::OrBool => OP_OR,
        LBinOp::BitAnd => OP_BIT_AND,
        LBinOp::BitOr => OP_BIT_OR,
        LBinOp::BitXor => OP_BIT_XOR,
        LBinOp::Shl => OP_SHL,
        LBinOp::Shr => OP_SHR,
    }
}

/// 把单个 LIR 函数编码为可重定位函数对象
pub fn encode_lir_func(f: &LirFunc) -> Result<FunctionObj, String> {
    let mut code: Vec<u8> = Vec::new();
    let mut relocs: Vec<CallReloc> = Vec::new();
    let mut strings: Vec<String> = Vec::new();
    let mut label_pos: HashMap<u32, u32> = HashMap::new();
    // 待回填的跳转：(操作数偏移, 标签号)
    let mut jumps: Vec<(u32, u32)> = Vec::new();

    let ld = |code: &mut Vec<u8>, r: VReg| {
        code.push(OP_LOAD);
        put_u32(code, r);
    };
    let st = |code: &mut Vec<u8>, r: VReg| {
        code.push(OP_STORE);
        put_u32(code, r);
    };

    for inst in &f.insts {
        match inst {
            LInst::Const { dst, val } => {
                match val {
                    ConstVal::I64(v) => {
                        code.push(OP_PUSH_I64);
                        put_i64(&mut code, *v);
                    }
                    ConstVal::F64(v) => {
                        code.push(OP_PUSH_F64);
                        put_f64(&mut code, *v);
                    }
                    ConstVal::Bool(true) => code.push(OP_PUSH_TRUE),
                    ConstVal::Bool(false) => code.push(OP_PUSH_FALSE),
                    ConstVal::Unit => code.push(OP_PUSH_UNIT),
                    ConstVal::Str(s) => {
                        let idx = strings.len() as u32;
                        strings.push(s.clone());
                        code.push(OP_PUSH_STR);
                        put_u32(&mut code, idx);
                    }
                }
                st(&mut code, *dst);
            }
            LInst::Copy { dst, src } => {
                ld(&mut code, *src);
                st(&mut code, *dst);
            }
            LInst::Bin { op, dst, a, b } => {
                ld(&mut code, *a);
                ld(&mut code, *b);
                code.push(bin_opcode(*op));
                st(&mut code, *dst);
            }
            LInst::Un { op, dst, a } => {
                ld(&mut code, *a);
                code.push(match op {
                    LUnOp::NegI => OP_NEG_I,
                    LUnOp::NegF => OP_NEG_F,
                    LUnOp::NotBool => OP_NOT,
                });
                st(&mut code, *dst);
            }
            LInst::Cast { dst, src, to_f64 } => {
                ld(&mut code, *src);
                code.push(if *to_f64 { OP_CAST_I2F } else { OP_CAST_F2I });
                st(&mut code, *dst);
            }
            LInst::Call { dst, func, args, .. } => {
                for a in args {
                    ld(&mut code, *a);
                }
                code.push(OP_CALL);
                let off = code.len() as u32;
                put_u32(&mut code, 0);
                relocs.push(CallReloc { offset: off, sym: func.clone() });
                match dst {
                    Some(d) => st(&mut code, *d),
                    None => code.push(OP_POP),
                }
            }
            LInst::Builtin { dst, id, args, .. } => {
                for a in args {
                    ld(&mut code, *a);
                }
                code.push(OP_CALL_BUILTIN);
                put_u32(&mut code, *id);
                match dst {
                    Some(d) => st(&mut code, *d),
                    None => code.push(OP_POP),
                }
            }
            LInst::ArrNew { dst, len } => {
                ld(&mut code, *len);
                code.push(OP_ARR_NEW);
                st(&mut code, *dst);
            }
            LInst::ArrLit { dst, items } => {
                for it in items {
                    ld(&mut code, *it);
                }
                code.push(OP_ARR_LIT);
                put_u32(&mut code, items.len() as u32);
                st(&mut code, *dst);
            }
            LInst::ArrGet { dst, arr, idx } => {
                ld(&mut code, *arr);
                ld(&mut code, *idx);
                code.push(OP_ARR_GET);
                st(&mut code, *dst);
            }
            LInst::ArrSet { arr, idx, val } => {
                ld(&mut code, *arr);
                ld(&mut code, *idx);
                ld(&mut code, *val);
                code.push(OP_ARR_SET);
            }
            LInst::ArrLen { dst, arr } => {
                ld(&mut code, *arr);
                code.push(OP_ARR_LEN);
                st(&mut code, *dst);
            }
            LInst::ArrPush { arr, val } => {
                ld(&mut code, *arr);
                ld(&mut code, *val);
                code.push(OP_ARR_PUSH);
            }
            LInst::ArrPop { dst, arr } => {
                ld(&mut code, *arr);
                code.push(OP_ARR_POP);
                st(&mut code, *dst);
            }
            LInst::ArrClone { dst, arr } => {
                ld(&mut code, *arr);
                code.push(OP_ARR_CLONE);
                st(&mut code, *dst);
            }
            LInst::StrClone { dst, s } => {
                ld(&mut code, *s);
                code.push(OP_STR_CLONE);
                st(&mut code, *dst);
            }
            LInst::StrLen { dst, s } => {
                ld(&mut code, *s);
                code.push(OP_STR_LEN);
                st(&mut code, *dst);
            }
            LInst::StrByte { dst, s, idx } => {
                ld(&mut code, *s);
                ld(&mut code, *idx);
                code.push(OP_STR_BYTE);
                st(&mut code, *dst);
            }
            LInst::StrSlice { dst, s, start, end } => {
                ld(&mut code, *s);
                ld(&mut code, *start);
                ld(&mut code, *end);
                code.push(OP_STR_SLICE);
                st(&mut code, *dst);
            }
            LInst::StructNew { dst, fields, .. } => {
                for fv in fields {
                    ld(&mut code, *fv);
                }
                code.push(OP_STRUCT_NEW);
                put_u32(&mut code, fields.len() as u32);
                st(&mut code, *dst);
            }
            LInst::FieldGet { dst, st: s, idx, .. } => {
                ld(&mut code, *s);
                code.push(OP_FIELD_GET);
                put_u32(&mut code, *idx);
                st(&mut code, *dst);
            }
            LInst::FieldSet { st: s, idx, val, .. } => {
                ld(&mut code, *s);
                ld(&mut code, *val);
                code.push(OP_FIELD_SET);
                put_u32(&mut code, *idx);
            }
            LInst::Label(id) => {
                if label_pos.insert(*id, code.len() as u32).is_some() {
                    return Err(format!("函数 {} 标签 {} 重复定义", f.sym, id));
                }
            }
            LInst::Jump(id) => {
                code.push(OP_JMP);
                let off = code.len() as u32;
                put_u32(&mut code, 0);
                jumps.push((off, *id));
            }
            LInst::JumpIfFalse { cond, target } => {
                ld(&mut code, *cond);
                code.push(OP_JZ);
                let off = code.len() as u32;
                put_u32(&mut code, 0);
                jumps.push((off, *target));
            }
            LInst::JumpIfTrue { cond, target } => {
                ld(&mut code, *cond);
                code.push(OP_JNZ);
                let off = code.len() as u32;
                put_u32(&mut code, 0);
                jumps.push((off, *target));
            }
            LInst::Return(Some(v)) => {
                ld(&mut code, *v);
                code.push(OP_RET);
            }
            LInst::Return(None) => {
                code.push(OP_PUSH_UNIT);
                code.push(OP_RET);
            }
            LInst::Nop => code.push(OP_NOP),
        }
    }
    // 回填函数内跳转
    for (off, id) in jumps {
        let target = label_pos
            .get(&id)
            .ok_or_else(|| format!("函数 {} 引用了未定义标签 {}", f.sym, id))?;
        code[off as usize..off as usize + 4].copy_from_slice(&target.to_le_bytes());
    }
    // 估算最大栈深：每条 LIR 指令结束时栈为空，取单条指令的最大压栈数
    let mut max_stack = 4u32;
    for inst in &f.insts {
        let d = match inst {
            LInst::Call { args, .. } => args.len() as u32 + 1,
            LInst::Builtin { args, .. } => args.len() as u32 + 1,
            LInst::ArrLit { items, .. } => items.len() as u32 + 1,
            LInst::StructNew { fields, .. } => fields.len() as u32 + 1,
            LInst::ArrSet { .. } => 4,
            LInst::StrSlice { .. } => 4,
            LInst::FieldSet { .. } => 3,
            LInst::ArrPush { .. } => 3,
            LInst::Bin { .. } => 3,
            LInst::JumpIfFalse { .. } | LInst::JumpIfTrue { .. } => 2,
            _ => 2,
        };
        if d > max_stack {
            max_stack = d;
        }
    }
    Ok(FunctionObj {
        sym: f.sym.clone(),
        params: f.params.clone(),
        ret: f.ret.clone(),
        local_count: f.vreg_count.max(f.params.len() as u32),
        max_stack,
        code,
        relocs,
        strings,
        is_test: f.is_test,
    })
}

// ============================ 函数对象（缓存文件）序列化 ============================

fn write_ty(out: &mut Vec<u8>, t: &Ty) {
    match t {
        Ty::I64 => out.push(0),
        Ty::F64 => out.push(1),
        Ty::Bool => out.push(2),
        Ty::Str => out.push(3),
        Ty::Unit => out.push(4),
        Ty::Array(x) => {
            out.push(5);
            write_ty(out, x);
        }
        Ty::Struct(s) => {
            out.push(6);
            write_str(out, s);
        }
        Ty::Ref(x) => {
            out.push(7);
            write_ty(out, x);
        }
        Ty::Never => out.push(8),
        Ty::Enum(s) => {
            out.push(9);
            write_str(out, s);
        }
        Ty::RefMut(x) => {
            out.push(10);
            write_ty(out, x);
        }
    }
}

fn write_str(out: &mut Vec<u8>, s: &str) {
    put_u32(out, s.len() as u32);
    out.extend_from_slice(s.as_bytes());
}

fn read_str(b: &[u8], p: &mut usize) -> Result<String, String> {
    let n = read_u32(b, *p)? as usize;
    *p += 4;
    if *p + n > b.len() {
        return Err("函数对象损坏：字符串越界".into());
    }
    let s = String::from_utf8(b[*p..*p + n].to_vec()).map_err(|_| "函数对象损坏：非法 UTF-8".to_string())?;
    *p += n;
    Ok(s)
}

fn read_ty(b: &[u8], p: &mut usize) -> Result<Ty, String> {
    if *p >= b.len() {
        return Err("函数对象损坏：类型标记缺失".into());
    }
    let tag = b[*p];
    *p += 1;
    Ok(match tag {
        0 => Ty::I64,
        1 => Ty::F64,
        2 => Ty::Bool,
        3 => Ty::Str,
        4 => Ty::Unit,
        5 => Ty::Array(Box::new(read_ty(b, p)?)),
        6 => Ty::Struct(read_str(b, p)?),
        7 => Ty::Ref(Box::new(read_ty(b, p)?)),
        8 => Ty::Never,
        9 => Ty::Enum(read_str(b, p)?),
        10 => Ty::RefMut(Box::new(read_ty(b, p)?)),
        other => return Err(format!("函数对象损坏：未知类型标记 {}", other)),
    })
}

pub fn encode_func_obj(obj: &FunctionObj) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(b"LOF1");
    write_str(&mut out, &obj.sym);
    put_u32(&mut out, obj.params.len() as u32);
    for t in &obj.params {
        write_ty(&mut out, t);
    }
    write_ty(&mut out, &obj.ret);
    put_u32(&mut out, obj.local_count);
    put_u32(&mut out, obj.max_stack);
    put_u32(&mut out, obj.code.len() as u32);
    out.extend_from_slice(&obj.code);
    put_u32(&mut out, obj.relocs.len() as u32);
    for r in &obj.relocs {
        put_u32(&mut out, r.offset);
        write_str(&mut out, &r.sym);
    }
    put_u32(&mut out, obj.strings.len() as u32);
    for s in &obj.strings {
        write_str(&mut out, s);
    }
    out.push(if obj.is_test { 1 } else { 0 });
    out
}

pub fn decode_func_obj(b: &[u8]) -> Result<FunctionObj, String> {
    if b.len() < 4 || &b[0..4] != b"LOF1" {
        return Err("函数对象缓存损坏：魔数不匹配".into());
    }
    let mut p = 4usize;
    let sym = read_str(b, &mut p)?;
    let np = read_u32(b, p)? as usize;
    p += 4;
    let mut params = Vec::new();
    for _ in 0..np {
        params.push(read_ty(b, &mut p)?);
    }
    let ret = read_ty(b, &mut p)?;
    let local_count = read_u32(b, p)?;
    p += 4;
    let max_stack = read_u32(b, p)?;
    p += 4;
    let clen = read_u32(b, p)? as usize;
    p += 4;
    if p + clen > b.len() {
        return Err("函数对象缓存损坏：代码段越界".into());
    }
    let code = b[p..p + clen].to_vec();
    p += clen;
    let nr = read_u32(b, p)? as usize;
    p += 4;
    let mut relocs = Vec::new();
    for _ in 0..nr {
        let offset = read_u32(b, p)?;
        p += 4;
        let sym = read_str(b, &mut p)?;
        relocs.push(CallReloc { offset, sym });
    }
    let ns = read_u32(b, p)? as usize;
    p += 4;
    let mut strings = Vec::new();
    for _ in 0..ns {
        strings.push(read_str(b, &mut p)?);
    }
    if p >= b.len() {
        return Err("函数对象缓存损坏：缺少测试标记".into());
    }
    let is_test = b[p] != 0;
    Ok(FunctionObj { sym, params, ret, local_count, max_stack, code, relocs, strings, is_test })
}

// ============================ CRC32 ============================

pub fn crc32(data: &[u8]) -> u32 {
    let mut crc: u32 = 0xFFFF_FFFF;
    for &byte in data {
        crc ^= byte as u32;
        for _ in 0..8 {
            if crc & 1 != 0 {
                crc = (crc >> 1) ^ 0xEDB8_8320;
            } else {
                crc >>= 1;
            }
        }
    }
    !crc
}

// ============================ 字节码链接器 ============================

pub const SECTION_FUNCS: u32 = 1;
pub const SECTION_CODE: u32 = 2;
pub const SECTION_STRS: u32 = 3;
pub const SECTION_META: u32 = 4;
pub const SECTION_AUDIT: u32 = 5;
const LIBC_HEADER_SIZE: usize = 32;
const LIBC_SECT_ENTRY: usize = 16;

#[derive(Clone, Debug)]
pub struct LinkOptions {
    /// 普通程序入口符号（None 表示测试构建）
    pub entry_sym: Option<String>,
    /// 测试函数符号列表（非空时合成 __li_test_main 作为入口）
    pub test_syms: Vec<String>,
    /// 元信息（写入 META 区）
    pub meta: String,
    /// 不安全审计报告（写入 AUDIT 区）
    pub audit: String,
    /// 是否做不可达函数消除
    pub strip_unreachable: bool,
}

#[derive(Clone, Debug)]
pub struct LinkStats {
    pub input_funcs: usize,
    pub kept_funcs: usize,
    pub removed_funcs: usize,
    pub strings: usize,
}

/// 字节码链接器：把若干可重定位函数对象链接成单个 `.libc` 镜像。
pub fn link(mut funcs: Vec<FunctionObj>, opt: &LinkOptions) -> Result<(Vec<u8>, LinkStats), String> {
    // 1. 符号表：检查重复定义
    let mut sym_index: HashMap<String, usize> = HashMap::new();
    for (i, f) in funcs.iter().enumerate() {
        if let Some(prev) = sym_index.insert(f.sym.clone(), i) {
            return Err(format!(
                "链接错误：符号 `{}` 重复定义（函数 #{} 与 #{}）",
                f.sym, prev, i
            ));
        }
    }
    let input_funcs = funcs.len();

    // 2. 测试构建：合成测试入口函数
    let mut entry_sym = opt.entry_sym.clone();
    if !opt.test_syms.is_empty() {
        let main_sym = "__li_test_main".to_string();
        let mut code: Vec<u8> = Vec::new();
        let mut relocs: Vec<CallReloc> = Vec::new();
        let mut strings: Vec<String> = Vec::new();
        for ts in &opt.test_syms {
            // CALL ts ; POP
            code.push(OP_CALL);
            let off = code.len() as u32;
            put_u32(&mut code, 0);
            relocs.push(CallReloc { offset: off, sym: ts.clone() });
            code.push(OP_POP);
        }
        code.push(OP_PUSH_UNIT);
        code.push(OP_RET);
        let _ = &mut strings;
        if sym_index.contains_key(&main_sym) {
            return Err("链接错误：用户代码占用了保留符号 `__li_test_main`".into());
        }
        let main_idx = funcs.len();
        funcs.push(FunctionObj {
            sym: main_sym.clone(),
            params: vec![],
            ret: Ty::Unit,
            local_count: 0,
            max_stack: 4,
            code,
            relocs,
            strings,
            is_test: false,
        });
        sym_index.insert(main_sym.clone(), main_idx);
        entry_sym = Some(main_sym);
    }
    let entry_sym = entry_sym.ok_or_else(|| "链接错误：未指定入口函数（缺少 fn main）".to_string())?;
    let entry_idx = *sym_index
        .get(&entry_sym)
        .ok_or_else(|| format!("链接错误：找不到入口符号 `{}`", entry_sym))?;

    // 3. 不可达函数消除（第一级死代码消除）
    let mut reachable: Vec<bool> = vec![false; funcs.len()];
    if opt.strip_unreachable {
        let mut q = VecDeque::new();
        q.push_back(entry_idx);
        reachable[entry_idx] = true;
        while let Some(i) = q.pop_front() {
            for r in &funcs[i].relocs {
                let target = sym_index
                    .get(&r.sym)
                    .ok_or_else(|| format!("链接错误：函数 `{}` 调用了未定义符号 `{}`", funcs[i].sym, r.sym))?;
                if !reachable[*target] {
                    reachable[*target] = true;
                    q.push_back(*target);
                }
            }
        }
    } else {
        for r in reachable.iter_mut() {
            *r = true;
        }
    }
    let _removed_funcs = reachable.iter().filter(|x| !**x).count();

    // 4. 重排函数并建立旧索引 → 新索引映射
    let mut old_to_new: HashMap<usize, usize> = HashMap::new();
    let mut kept: Vec<FunctionObj> = Vec::new();
    let mut old_indices: Vec<usize> = Vec::new();
    for (i, f) in funcs.into_iter().enumerate() {
        if reachable[i] {
            old_to_new.insert(i, kept.len());
            old_indices.push(i);
            kept.push(f);
        }
    }
    // 重新计算测试主函数之外的符号索引
    let mut final_sym: HashMap<String, usize> = HashMap::new();
    for (i, f) in kept.iter().enumerate() {
        final_sym.insert(f.sym.clone(), i);
    }
    let final_entry = *final_sym
        .get(&entry_sym)
        .ok_or_else(|| format!("链接错误：入口符号 `{}` 不可达", entry_sym))?;

    // 5. 合并字符串池（去重）并重定位
    let mut global_strings: Vec<String> = Vec::new();
    let mut str_map: HashMap<String, u32> = HashMap::new();
    // 每个函数的局部字符串索引 → 全局索引
    let mut per_func_str_remap: Vec<Vec<u32>> = Vec::new();
    for f in &kept {
        let mut remap = Vec::new();
        for s in &f.strings {
            let idx = if let Some(existing) = str_map.get(s) {
                *existing
            } else {
                let idx = global_strings.len() as u32;
                global_strings.push(s.clone());
                str_map.insert(s.clone(), idx);
                idx
            };
            remap.push(idx);
        }
        per_func_str_remap.push(remap);
    }

    // 6. 依次生成最终代码与函数元信息
    let mut code_all: Vec<u8> = Vec::new();
    let mut funcs_meta: Vec<u8> = Vec::new();
    put_u32(&mut funcs_meta, kept.len() as u32); // 函数数量前缀
    for (new_i, f) in kept.iter().enumerate() {
        let mut c = f.code.clone();
        let remap = &per_func_str_remap[new_i];
        // 遍历指令，重写 PUSH_STR 操作数
        let mut p = 0usize;
        while p < c.len() {
            let op = c[p];
            let osz = operand_size(op).ok_or_else(|| {
                format!("链接错误：函数 `{}` 中存在非法操作码 0x{:02X}（偏移 {}）", f.sym, op, p)
            })?;
            if op == OP_PUSH_STR {
                let local_idx = read_u32(&c, p + 1)? as usize;
                let g = *remap
                    .get(local_idx)
                    .ok_or_else(|| format!("链接错误：函数 `{}` 字符串索引越界", f.sym))?;
                c[p + 1..p + 5].copy_from_slice(&g.to_le_bytes());
            }
            p += 1 + osz;
        }
        // 应用 CALL 重定位
        for r in &f.relocs {
            let target = final_sym.get(&r.sym).ok_or_else(|| {
                format!("链接错误：函数 `{}` 调用了未定义符号 `{}`", f.sym, r.sym)
            })?;
            let off = r.offset as usize;
            if off + 4 > c.len() || c[off - 1] != OP_CALL {
                return Err(format!("链接错误：函数 `{}` 的重定位偏移非法", f.sym));
            }
            c[off..off + 4].copy_from_slice(&(*target as u32).to_le_bytes());
        }
        let entry_off = code_all.len() as u32;
        code_all.extend_from_slice(&c);
        // 函数元信息编码
        put_u32(&mut funcs_meta, f.sym.len() as u32);
        funcs_meta.extend_from_slice(f.sym.as_bytes());
        put_u32(&mut funcs_meta, f.params.len() as u32);
        put_u32(&mut funcs_meta, f.local_count);
        put_u32(&mut funcs_meta, f.max_stack);
        put_u32(&mut funcs_meta, entry_off);
        put_u32(&mut funcs_meta, c.len() as u32);
        funcs_meta.push(if f.is_test { 1 } else { 0 });
    }
    let _ = old_indices;

    // 7. 字符串区
    let mut str_sec: Vec<u8> = Vec::new();
    put_u32(&mut str_sec, global_strings.len() as u32);
    for s in &global_strings {
        put_u32(&mut str_sec, s.len() as u32);
        str_sec.extend_from_slice(s.as_bytes());
    }

    // 8. 组装镜像：头部 + 分区表 + 各分区
    let sections: Vec<(u32, Vec<u8>)> = vec![
        (SECTION_FUNCS, funcs_meta),
        (SECTION_CODE, code_all),
        (SECTION_STRS, str_sec),
        (SECTION_META, opt.meta.as_bytes().to_vec()),
        (SECTION_AUDIT, opt.audit.as_bytes().to_vec()),
    ];
    let table_size = sections.len() * LIBC_SECT_ENTRY;
    let mut offsets = Vec::new();
    let mut cur = LIBC_HEADER_SIZE + table_size;
    // 分区按 8 字节对齐
    for (_, data) in &sections {
        cur = (cur + 7) & !7;
        offsets.push(cur);
        cur += data.len();
    }
    let total = cur;
    let mut img: Vec<u8> = Vec::with_capacity(total);
    img.extend_from_slice(b"LIBC");
    img.extend_from_slice(&1u16.to_le_bytes()); // 版本 1
    img.extend_from_slice(&0u16.to_le_bytes()); // 标志
    img.extend_from_slice(&(sections.len() as u32).to_le_bytes());
    img.extend_from_slice(&(final_entry as u32).to_le_bytes());
    img.extend_from_slice(&0u32.to_le_bytes());
    img.extend_from_slice(&(total as u32).to_le_bytes());
    img.extend_from_slice(&0u32.to_le_bytes()); // 保留字段
    img.extend_from_slice(&0u32.to_le_bytes()); // 头部校验占位 [28..32]
    assert_eq!(img.len(), LIBC_HEADER_SIZE);
    for (i, (kind, data)) in sections.iter().enumerate() {
        img.extend_from_slice(&kind.to_le_bytes());
        img.extend_from_slice(&(offsets[i] as u32).to_le_bytes());
        img.extend_from_slice(&(data.len() as u32).to_le_bytes());
        img.extend_from_slice(&crc32(data).to_le_bytes());
    }
    for (i, (_, data)) in sections.iter().enumerate() {
        while img.len() < offsets[i] {
            img.push(0);
        }
        img.extend_from_slice(data);
    }
    while img.len() < total {
        img.push(0);
    }
    // 计算头部校验：对整个镜像（校验字段置零）做 CRC32
    let hcrc = crc32(&img);
    img[28..32].copy_from_slice(&hcrc.to_le_bytes());

    let stats = LinkStats {
        input_funcs,
        kept_funcs: kept.len(),
        removed_funcs: input_funcs.saturating_sub(kept.len()),
        strings: global_strings.len(),
    };
    let image = LinkedImage::from_bytes(&img)?;
    verify_image(&image)?;
    Ok((img, stats))
}

// ============================ 镜像加载与验证 ============================

#[derive(Clone, Debug)]
pub struct FuncMeta {
    pub name: String,
    pub n_params: u32,
    pub n_locals: u32,
    pub max_stack: u32,
    pub entry_offset: u32,
    pub code_len: u32,
    pub is_test: bool,
}

#[derive(Clone, Debug)]
pub struct LinkedImage {
    pub version: u16,
    pub funcs: Vec<FuncMeta>,
    pub code: Vec<u8>,
    pub strings: Vec<String>,
    pub meta: String,
    pub audit: String,
    pub entry: u32,
}

impl LinkedImage {
    /// 解析并校验 `.libc` 镜像（CRC、边界、版本）
    pub fn from_bytes(b: &[u8]) -> Result<LinkedImage, String> {
        if b.len() < LIBC_HEADER_SIZE {
            return Err("镜像错误：文件过短，缺少 LIBC 头部".into());
        }
        if &b[0..4] != b"LIBC" {
            return Err("镜像错误：魔数不是 LIBC".into());
        }
        let version = u16::from_le_bytes([b[4], b[5]]);
        if version != 1 {
            return Err(format!("镜像错误：不支持的字节码版本 {}", version));
        }
        let nsec = u32::from_le_bytes([b[8], b[9], b[10], b[11]]) as usize;
        let entry = u32::from_le_bytes([b[12], b[13], b[14], b[15]]);
        let total = u32::from_le_bytes([b[20], b[21], b[22], b[23]]) as usize;
        let stored_crc = u32::from_le_bytes([b[28], b[29], b[30], b[31]]);
        if total != b.len() {
            return Err(format!("镜像错误：头部声明大小 {} 与实际 {} 不一致", total, b.len()));
        }
        // 校验整体 CRC（校验字段置零）
        let mut tmp = b.to_vec();
        tmp[28..32].copy_from_slice(&[0, 0, 0, 0]);
        let calc = crc32(&tmp);
        if calc != stored_crc {
            return Err(format!("镜像错误：整体 CRC32 校验失败（期望 {:08X}，实际 {:08X}）", stored_crc, calc));
        }
        let table_end = LIBC_HEADER_SIZE + nsec * LIBC_SECT_ENTRY;
        if table_end > b.len() {
            return Err("镜像错误：分区表越界".into());
        }
        let mut funcs_data: Option<&[u8]> = None;
        let mut code_data: Option<&[u8]> = None;
        let mut strs_data: Option<&[u8]> = None;
        let mut meta_data: Vec<u8> = Vec::new();
        let mut audit_data: Vec<u8> = Vec::new();
        for i in 0..nsec {
            let p = LIBC_HEADER_SIZE + i * LIBC_SECT_ENTRY;
            let kind = u32::from_le_bytes([b[p], b[p + 1], b[p + 2], b[p + 3]]);
            let off = u32::from_le_bytes([b[p + 4], b[p + 5], b[p + 6], b[p + 7]]) as usize;
            let size = u32::from_le_bytes([b[p + 8], b[p + 9], b[p + 10], b[p + 11]]) as usize;
            let crc = u32::from_le_bytes([b[p + 12], b[p + 13], b[p + 14], b[p + 15]]);
            if off < table_end || off + size > b.len() {
                return Err(format!("镜像错误：分区 {} 越界", kind));
            }
            let data = &b[off..off + size];
            if crc32(data) != crc {
                return Err(format!("镜像错误：分区 {} CRC32 校验失败", kind));
            }
            match kind {
                SECTION_FUNCS => funcs_data = Some(data),
                SECTION_CODE => code_data = Some(data),
                SECTION_STRS => strs_data = Some(data),
                SECTION_META => meta_data = data.to_vec(),
                SECTION_AUDIT => audit_data = data.to_vec(),
                _ => {}
            }
        }
        let code = code_data.ok_or("镜像错误：缺少 CODE 分区")?.to_vec();
        let fdat = funcs_data.ok_or("镜像错误：缺少 FUNCS 分区")?;
        let mut p = 0usize;
        let nfuncs = read_u32(fdat, p)? as usize;
        p += 4;
        let mut funcs = Vec::new();
        for _ in 0..nfuncs {
            let nlen = read_u32(fdat, p)? as usize;
            p += 4;
            if p + nlen > fdat.len() {
                return Err("镜像错误：函数名越界".into());
            }
            let name = String::from_utf8(fdat[p..p + nlen].to_vec()).map_err(|_| "镜像错误：函数名非 UTF-8")?;
            p += nlen;
            let n_params = read_u32(fdat, p)?;
            let n_locals = read_u32(fdat, p + 4)?;
            let max_stack = read_u32(fdat, p + 8)?;
            let entry_offset = read_u32(fdat, p + 12)?;
            let code_len = read_u32(fdat, p + 16)?;
            if p + 21 > fdat.len() {
                return Err("镜像错误：函数元信息截断".into());
            }
            let is_test = fdat[p + 20] != 0;
            p += 21;
            funcs.push(FuncMeta { name, n_params, n_locals, max_stack, entry_offset, code_len, is_test });
        }
        let sdat = strs_data.ok_or("镜像错误：缺少 STRS 分区")?;
        let mut sp = 0usize;
        let nstr = read_u32(sdat, sp)? as usize;
        sp += 4;
        let mut strings = Vec::new();
        for _ in 0..nstr {
            let len = read_u32(sdat, sp)? as usize;
            sp += 4;
            if sp + len > sdat.len() {
                return Err("镜像错误：字符串池越界".into());
            }
            let s = String::from_utf8(sdat[sp..sp + len].to_vec()).map_err(|_| "镜像错误：字符串非 UTF-8")?;
            sp += len;
            strings.push(s);
        }
        if (entry as usize) >= funcs.len() {
            return Err("镜像错误：入口函数索引越界".into());
        }
        Ok(LinkedImage {
            version,
            funcs,
            code,
            strings,
            meta: String::from_utf8_lossy(&meta_data).to_string(),
            audit: String::from_utf8_lossy(&audit_data).to_string(),
            entry,
        })
    }
}

/// 字节码验证器：结构检查 + 栈深度数据流检查
pub fn verify_image(img: &LinkedImage) -> Result<(), String> {
    for (fi, f) in img.funcs.iter().enumerate() {
        verify_function(img, fi, f).map_err(|e| format!("字节码验证失败 [函数 #{} `{}`]: {}", fi, f.name, e))?;
    }
    if (img.entry as usize) >= img.funcs.len() {
        return Err("字节码验证失败：入口函数索引越界".into());
    }
    if img.funcs[img.entry as usize].n_params != 0 {
        return Err("字节码验证失败：入口函数不能带参数".into());
    }
    Ok(())
}

fn verify_function(img: &LinkedImage, _fi: usize, f: &FuncMeta) -> Result<(), String> {
    let start = f.entry_offset as usize;
    let end = start + f.code_len as usize;
    if end > img.code.len() {
        return Err("函数代码区间越界".into());
    }
    let code = &img.code[start..end];
    let n = code.len();
    if n == 0 {
        return Err("函数代码为空".into());
    }
    // 每个字节是否是合法指令起点
    let mut is_boundary = vec![false; n];
    let mut p = 0usize;
    let mut decoded: Vec<(usize, u8, usize)> = Vec::new(); // (pos, op, size)
    while p < n {
        is_boundary[p] = true;
        let op = code[p];
        let osz = operand_size(op).ok_or_else(|| format!("非法操作码 0x{:02X}（偏移 {}）", op, p))?;
        let total = 1 + osz;
        if p + total > n {
            return Err(format!("指令在偏移 {} 处被截断", p));
        }
        // 立即数范围检查
        match op {
            OP_PUSH_STR => {
                let idx = read_u32(code, p + 1)? as usize;
                if idx >= img.strings.len() {
                    return Err(format!("PUSH_STR 字符串索引 {} 越界（共 {} 条）", idx, img.strings.len()));
                }
            }
            OP_LOAD | OP_STORE => {
                let slot = read_u32(code, p + 1)?;
                if slot >= f.n_locals {
                    return Err(format!("局部槽位 {} 越界（函数共 {} 个槽）", slot, f.n_locals));
                }
            }
            OP_CALL => {
                let idx = read_u32(code, p + 1)? as usize;
                if idx >= img.funcs.len() {
                    return Err(format!("CALL 目标函数索引 {} 越界", idx));
                }
            }
            OP_CALL_BUILTIN => {
                let id = read_u32(code, p + 1)?;
                if Builtin::from_id(id).is_none() {
                    return Err(format!("未知内建原语编号 {}", id));
                }
            }
            _ => {}
        }
        decoded.push((p, op, total));
        p += total;
    }
    // 跳转目标必须是合法指令起点
    for &(pos, op, _) in &decoded {
        if op == OP_JMP || op == OP_JZ || op == OP_JNZ {
            let t = read_u32(code, pos + 1)? as usize;
            if t >= n || !is_boundary[t] {
                return Err(format!("偏移 {} 处的跳转目标 {} 非法（不在指令边界上）", pos, t));
            }
        }
    }
    // 栈深度数据流：depth[指令起点] = Option<u32>
    let mut depth: HashMap<usize, u32> = HashMap::new();
    let mut work: VecDeque<usize> = VecDeque::new();
    depth.insert(0, 0);
    work.push_back(0);
    let mut max_seen = 0u32;
    let index_of = |pos: usize| -> Option<usize> { decoded.iter().position(|(p, _, _)| *p == pos) };
    while let Some(pos) = work.pop_front() {
        let cur = *depth.get(&pos).unwrap();
        let di = index_of(pos).ok_or_else(|| format!("内部错误：偏移 {} 不是指令起点", pos))?;
        let (_, op, size) = decoded[di];
        let next = pos + size;
        // 计算栈效果与后继
        let (pops, pushes): (u32, u32) = match op {
            OP_NOP | OP_JMP => (0, 0),
            OP_PUSH_I64 | OP_PUSH_F64 | OP_PUSH_STR | OP_PUSH_TRUE | OP_PUSH_FALSE | OP_PUSH_UNIT
            | OP_LOAD => (0, 1),
            OP_POP | OP_STORE | OP_JZ | OP_JNZ => (1, 0),
            OP_DUP => (1, 2),
            OP_ADD_I | OP_SUB_I | OP_MUL_I | OP_DIV_I | OP_REM_I | OP_ADD_F | OP_SUB_F | OP_MUL_F
            | OP_DIV_F | OP_ADD_S | OP_EQ_I | OP_NE_I | OP_LT_I | OP_LE_I | OP_GT_I | OP_GE_I
            | OP_EQ_F | OP_NE_F | OP_LT_F | OP_LE_F | OP_GT_F | OP_GE_F | OP_EQ_S | OP_NE_S
            | OP_AND | OP_OR | OP_EQ_B | OP_NE_B | OP_BIT_AND | OP_BIT_OR | OP_BIT_XOR
            | OP_SHL | OP_SHR | OP_ARR_GET | OP_STR_BYTE => (2, 1),
            OP_NEG_I | OP_NEG_F | OP_NOT | OP_CAST_I2F | OP_CAST_F2I | OP_ARR_NEW | OP_ARR_LEN
            | OP_ARR_POP | OP_ARR_CLONE | OP_STR_CLONE | OP_STR_LEN | OP_FIELD_GET => (1, 1),
            OP_ARR_SET => (3, 0),
            OP_ARR_PUSH => (2, 0),
            OP_STR_SLICE => (3, 1),
            OP_FIELD_SET => (2, 0),
            OP_ARR_LIT => (read_u32(code, pos + 1)?, 1),
            OP_STRUCT_NEW => (read_u32(code, pos + 1)?, 1),
            OP_CALL => {
                let idx = read_u32(code, pos + 1)? as usize;
                (img.funcs[idx].n_params, 1)
            }
            OP_CALL_BUILTIN => {
                let id = Builtin::from_id(read_u32(code, pos + 1)?).ok_or("未知内建原语")?;
                (builtin_arity(id) as u32, 1)
            }
            OP_RET => (1, 0),
            _ => return Err(format!("未处理的验证操作码 0x{:02X}", op)),
        };
        if cur < pops {
            return Err(format!("偏移 {} 处栈下溢（需要 {} 个值，实际深度 {}）", pos, pops, cur));
        }
        let after = cur - pops + pushes;
        if std::env::var("LI_DEBUG_VERIFY").is_ok() {
            eprintln!("[verify] {}: pos={} op=0x{:02X} depth {} -> {} (pops={} pushes={})", f.name, pos, op, cur, after, pops, pushes);
        }
        if after > f.max_stack {
            return Err(format!("偏移 {} 处栈深度 {} 超过声明上限 {}", pos, after, f.max_stack));
        }
        max_seen = max_seen.max(after);
        match op {
            OP_JMP => {
                let t = read_u32(code, pos + 1)? as usize;
                if let Some(old) = depth.get(&t) {
                    if *old != after {
                        return Err(format!("跳转合并点 {} 栈深度不一致（{} vs {}）", t, old, after));
                    }
                } else {
                    depth.insert(t, after);
                    work.push_back(t);
                }
            }
            OP_RET => {}
            OP_JZ | OP_JNZ => {
                let t = read_u32(code, pos + 1)? as usize;
                if let Some(old) = depth.get(&t) {
                    if *old != after {
                        return Err(format!("条件跳转目标 {} 栈深度不一致", t));
                    }
                } else {
                    depth.insert(t, after);
                    work.push_back(t);
                }
                if next < n {
                    if let Some(old) = depth.get(&next) {
                        if *old != after {
                            return Err(format!("顺序落入 {} 栈深度不一致", next));
                        }
                    } else {
                        depth.insert(next, after);
                        work.push_back(next);
                    }
                } else {
                    return Err("控制流越过函数末尾（缺少 RET）".into());
                }
            }
            _ => {
                if next < n {
                    if let Some(old) = depth.get(&next) {
                        if *old != after {
                            return Err(format!("偏移 {} 栈深度不一致（{} vs {}）", next, old, after));
                        }
                    } else {
                        depth.insert(next, after);
                        work.push_back(next);
                    }
                } else if op == OP_RET {
                    // RET 是合法终止
                } else {
                    return Err("控制流到达函数末尾但没有 RET".into());
                }
            }
        }
    }
    // 确保所有指令均可达
    for &(p, _, _) in &decoded {
        if !depth.contains_key(&p) {
            return Err(format!("偏移 {} 处的指令不可达", p));
        }
    }
    Ok(())
}

/// 诊断用：反汇编单条指令（用于 `li vm --disasm` 与测试）
pub fn disasm_one(code: &[u8], p: usize) -> Option<(String, usize)> {
    let op = *code.get(p)?;
    let osz = operand_size(op)?;
    let name = match op {
        OP_NOP => "nop".to_string(),
        OP_PUSH_I64 => format!("push.i64 {}", read_i64(code, p + 1).ok()?),
        OP_PUSH_F64 => format!("push.f64 {}", f64::from_bits(read_i64(code, p + 1).ok()? as u64)),
        OP_PUSH_STR => format!("push.str #{}", read_u32(code, p + 1).ok()?),
        OP_PUSH_TRUE => "push.true".into(),
        OP_PUSH_FALSE => "push.false".into(),
        OP_PUSH_UNIT => "push.unit".into(),
        OP_POP => "pop".into(),
        OP_DUP => "dup".into(),
        OP_LOAD => format!("load {}", read_u32(code, p + 1).ok()?),
        OP_STORE => format!("store {}", read_u32(code, p + 1).ok()?),
        OP_ADD_I => "add.i".into(),
        OP_SUB_I => "sub.i".into(),
        OP_MUL_I => "mul.i".into(),
        OP_DIV_I => "div.i".into(),
        OP_REM_I => "rem.i".into(),
        OP_NEG_I => "neg.i".into(),
        OP_ADD_F => "add.f".into(),
        OP_SUB_F => "sub.f".into(),
        OP_MUL_F => "mul.f".into(),
        OP_DIV_F => "div.f".into(),
        OP_NEG_F => "neg.f".into(),
        OP_ADD_S => "add.s".into(),
        OP_EQ_I => "eq.i".into(),
        OP_NE_I => "ne.i".into(),
        OP_LT_I => "lt.i".into(),
        OP_LE_I => "le.i".into(),
        OP_GT_I => "gt.i".into(),
        OP_GE_I => "ge.i".into(),
        OP_EQ_F => "eq.f".into(),
        OP_NE_F => "ne.f".into(),
        OP_LT_F => "lt.f".into(),
        OP_LE_F => "le.f".into(),
        OP_GT_F => "gt.f".into(),
        OP_GE_F => "ge.f".into(),
        OP_EQ_S => "eq.s".into(),
        OP_NE_S => "ne.s".into(),
        OP_NOT => "not".into(),
        OP_AND => "and".into(),
        OP_OR => "or".into(),
        OP_EQ_B => "eq.b".into(),
        OP_NE_B => "ne.b".into(),
        OP_CAST_I2F => "cast.i2f".into(),
        OP_CAST_F2I => "cast.f2i".into(),
        OP_BIT_AND => "bit.and".into(),
        OP_BIT_OR => "bit.or".into(),
        OP_BIT_XOR => "bit.xor".into(),
        OP_SHL => "shl".into(),
        OP_SHR => "shr".into(),
        OP_JMP => format!("jmp {}", read_u32(code, p + 1).ok()?),
        OP_JZ => format!("jz {}", read_u32(code, p + 1).ok()?),
        OP_JNZ => format!("jnz {}", read_u32(code, p + 1).ok()?),
        OP_CALL => format!("call #{}", read_u32(code, p + 1).ok()?),
        OP_CALL_BUILTIN => format!("builtin #{}", read_u32(code, p + 1).ok()?),
        OP_RET => "ret".into(),
        OP_ARR_NEW => "arr.new".into(),
        OP_ARR_LIT => format!("arr.lit {}", read_u32(code, p + 1).ok()?),
        OP_ARR_GET => "arr.get".into(),
        OP_ARR_SET => "arr.set".into(),
        OP_ARR_LEN => "arr.len".into(),
        OP_ARR_PUSH => "arr.push".into(),
        OP_ARR_POP => "arr.pop".into(),
        OP_ARR_CLONE => "arr.clone".into(),
        OP_STR_CLONE => "str.clone".into(),
        OP_STR_LEN => "str.len".into(),
        OP_STR_BYTE => "str.byte".into(),
        OP_STR_SLICE => "str.slice".into(),
        OP_STRUCT_NEW => format!("struct.new {}", read_u32(code, p + 1).ok()?),
        OP_FIELD_GET => format!("field.get {}", read_u32(code, p + 1).ok()?),
        OP_FIELD_SET => format!("field.set {}", read_u32(code, p + 1).ok()?),
        _ => format!("op.0x{:02X}", op),
    };
    Some((name, 1 + osz))
}