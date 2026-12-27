//! 自研字节码执行引擎（栈式虚拟机）。
//!
//! - 值语义：i64 / f64 / bool / str / 动态数组 / 结构体 / 单元；
//! - 堆对象采用确定性引用计数（Rc），没有追踪式垃圾回收；
//! - 每次运行独立进程，由驱动 `li run` / `li test` 启动。

use crate::bytecode::*;
use std::cell::RefCell;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::rc::{Rc, Weak};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone, Debug)]
pub enum Value {
    I64(i64),
    F64(f64),
    Bool(bool),
    Str(Rc<String>),
    Array(Rc<RefCell<Vec<Value>>>),
    Struct(Rc<RefCell<Vec<Value>>>),
    Unit,
}

impl Value {
    fn as_i64(&self) -> Result<i64, String> {
        match self {
            Value::I64(v) => Ok(*v),
            Value::Bool(b) => Ok(if *b { 1 } else { 0 }),
            other => Err(format!("运行时类型错误：期望 i64，实际 {:?}", other)),
        }
    }
    fn as_f64(&self) -> Result<f64, String> {
        match self {
            Value::F64(v) => Ok(*v),
            other => Err(format!("运行时类型错误：期望 f64，实际 {:?}", other)),
        }
    }
    fn as_bool(&self) -> Result<bool, String> {
        match self {
            Value::Bool(b) => Ok(*b),
            other => Err(format!("运行时类型错误：期望 bool，实际 {:?}", other)),
        }
    }
    fn as_str(&self) -> Result<Rc<String>, String> {
        match self {
            Value::Str(s) => Ok(s.clone()),
            other => Err(format!("运行时类型错误：期望 str，实际 {:?}", other)),
        }
    }
    fn as_arr(&self) -> Result<Rc<RefCell<Vec<Value>>>, String> {
        match self {
            Value::Array(a) => Ok(a.clone()),
            other => Err(format!("运行时类型错误：期望数组，实际 {:?}", other)),
        }
    }
    fn as_struct(&self) -> Result<Rc<RefCell<Vec<Value>>>, String> {
        match self {
            Value::Struct(s) => Ok(s.clone()),
            other => Err(format!("运行时类型错误：期望结构体，实际 {:?}", other)),
        }
    }
    fn truthy(&self) -> Result<bool, String> {
        self.as_bool()
    }
}

#[derive(Debug)]
pub enum VmError {
    /// 程序主动退出（含 panic 的 101）
    Exit(i32),
    /// 运行时陷阱（越界、除零、栈溢出等）
    Trap(String),
}

#[allow(dead_code)] // base 字段保留用于调试观察
struct Frame {
    func: usize,
    pc: usize,
    base: usize,
    locals: Vec<Value>,
}

pub struct Vm {
    image: LinkedImage,
    stack: Vec<Value>,
    frames: Vec<Frame>,
    steps: u64,
    step_limit: u64,
    conns: Vec<Option<TcpStream>>,
    target_name: String,
    pub current_test: String,
    /// 字符串 Unicode 字符边界缓存：键为 Rc<String> 指针地址，弱引用校验防止地址复用误命中。
    /// 值缓存每个字符的起始字节偏移，末尾追加字符串总字节长度，使 len/切片均为 O(1) 取界 + O(切片长度) 复制。
    str_bounds: HashMap<usize, (Weak<String>, Rc<Vec<usize>>)>,
}

impl Vm {
    pub fn new(image: LinkedImage) -> Vm {
        let target_name = image
            .meta
            .lines()
            .find_map(|l| l.strip_prefix("target="))
            .unwrap_or("bytecode")
            .to_string();
        Vm {
            image,
            stack: Vec::new(),
            frames: Vec::new(),
            steps: 0,
            step_limit: 500_000_000,
            conns: Vec::new(),
            target_name,
            current_test: String::new(),
            str_bounds: HashMap::new(),
        }
    }

    pub fn set_step_limit(&mut self, n: u64) {
        self.step_limit = n;
    }

    /// 取得字符串的 Unicode 字符边界表（O(n) 首次构建，之后按 Rc 身份 O(1) 复用）。
    fn char_bounds(&mut self, s: &Rc<String>) -> Rc<Vec<usize>> {
        // 短串直接线性数一遍（代价可忽略），只缓存长串，避免海量短切片把缓存撑爆。
        if s.len() <= 48 {
            let mut v: Vec<usize> = Vec::with_capacity(s.len() + 1);
            for (i, _) in s.char_indices() {
                v.push(i);
            }
            v.push(s.len());
            return Rc::new(v);
        }
        let key = Rc::as_ptr(s) as usize;
        if let Some((weak, bounds)) = self.str_bounds.get(&key) {
            if let Some(strong) = weak.upgrade() {
                if Rc::ptr_eq(&strong, s) {
                    return bounds.clone();
                }
            }
        }
        let mut v: Vec<usize> = Vec::with_capacity(s.len() + 1);
        for (i, _) in s.char_indices() {
            v.push(i);
        }
        v.push(s.len());
        let bounds = Rc::new(v);
        if self.str_bounds.len() >= 4096 {
            // 清掉已失效与中小型条目，尽量保留热点超长字符串（源码/状态串）的边界表
            self.str_bounds.retain(|_, (w, b)| w.strong_count() > 0 && b.len() > 256);
            if self.str_bounds.len() >= 8192 {
                self.str_bounds.clear();
            }
        }
        self.str_bounds.insert(key, (Rc::downgrade(s), bounds.clone()));
        bounds
    }

    pub fn run(&mut self) -> Result<i32, VmError> {
        let entry = self.image.entry as usize;
        self.push_frame(entry, vec![])?;
        loop {
            let Some(frame) = self.frames.last_mut() else {
                return Ok(0);
            };
            let f = &self.image.funcs[frame.func];
            let base = f.entry_offset as usize;
            let off = frame.pc;
            if base + off >= base + f.code_len as usize {
                return Err(VmError::Trap(format!("函数 `{}` 的指令指针越界（缺少 RET）", f.name)));
            }
            self.steps += 1;
            if self.steps > self.step_limit {
                return Err(VmError::Trap("执行步数超过上限（疑似死循环）".into()));
            }
            let code = &self.image.code;
            let p = base + off;
            let op = code[p];
            let osz = operand_size(op).ok_or_else(|| VmError::Trap(format!("非法操作码 0x{:02X}", op)))?;
            frame.pc += 1 + osz;
            let u32op = |o: usize| -> u32 {
                u32::from_le_bytes([code[p + o], code[p + o + 1], code[p + o + 2], code[p + o + 3]])
            };
            let i64op = |o: usize| -> i64 {
                let mut b = [0u8; 8];
                b.copy_from_slice(&code[p + o..p + o + 8]);
                i64::from_le_bytes(b)
            };
            match op {
                OP_NOP => {}
                OP_PUSH_I64 => self.stack.push(Value::I64(i64op(1))),
                OP_PUSH_F64 => self.stack.push(Value::F64(f64::from_bits(i64op(1) as u64))),
                OP_PUSH_STR => {
                    let idx = u32op(1) as usize;
                    let s = self
                        .image
                        .strings
                        .get(idx)
                        .ok_or_else(|| VmError::Trap("字符串池索引越界".into()))?;
                    self.stack.push(Value::Str(Rc::new(s.clone())));
                }
                OP_PUSH_TRUE => self.stack.push(Value::Bool(true)),
                OP_PUSH_FALSE => self.stack.push(Value::Bool(false)),
                OP_PUSH_UNIT => self.stack.push(Value::Unit),
                OP_POP => {
                    self.stack.pop();
                }
                OP_DUP => {
                    let v = self.stack.last().cloned().ok_or_else(|| VmError::Trap("栈下溢".into()))?;
                    self.stack.push(v);
                }
                OP_LOAD => {
                    let slot = u32op(1) as usize;
                    let fr = self.frames.last().unwrap();
                    let v = fr
                        .locals
                        .get(slot)
                        .cloned()
                        .ok_or_else(|| VmError::Trap(format!("局部槽位 {} 越界", slot)))?;
                    self.stack.push(v);
                }
                OP_STORE => {
                    let slot = u32op(1) as usize;
                    let v = self.stack.pop().ok_or_else(|| VmError::Trap("栈下溢".into()))?;
                    let fr = self.frames.last_mut().unwrap();
                    if slot >= fr.locals.len() {
                        return Err(VmError::Trap(format!("局部槽位 {} 越界", slot)));
                    }
                    fr.locals[slot] = v;
                }
                // 整型运算
                OP_ADD_I | OP_SUB_I | OP_MUL_I | OP_DIV_I | OP_REM_I => {
                    let b = self.pop_i64()?;
                    let a = self.pop_i64()?;
                    let r = match op {
                        OP_ADD_I => a.wrapping_add(b),
                        OP_SUB_I => a.wrapping_sub(b),
                        OP_MUL_I => a.wrapping_mul(b),
                        OP_DIV_I => {
                            if b == 0 {
                                return Err(VmError::Trap("整数除法除以零".into()));
                            }
                            a.wrapping_div(b)
                        }
                        _ => {
                            if b == 0 {
                                return Err(VmError::Trap("整数取模除以零".into()));
                            }
                            a.wrapping_rem(b)
                        }
                    };
                    self.stack.push(Value::I64(r));
                }
                OP_NEG_I => {
                    let a = self.pop_i64()?;
                    self.stack.push(Value::I64(a.wrapping_neg()));
                }
                OP_ADD_F | OP_SUB_F | OP_MUL_F | OP_DIV_F => {
                    let b = self.pop_f64()?;
                    let a = self.pop_f64()?;
                    let r = match op {
                        OP_ADD_F => a + b,
                        OP_SUB_F => a - b,
                        OP_MUL_F => a * b,
                        _ => a / b,
                    };
                    self.stack.push(Value::F64(r));
                }
                OP_NEG_F => {
                    let a = self.pop_f64()?;
                    self.stack.push(Value::F64(-a));
                }
                OP_ADD_S => {
                    let b = self.pop()?.as_str().map_err(VmError::Trap)?;
                    let a = self.pop()?.as_str().map_err(VmError::Trap)?;
                    let mut s = String::with_capacity(a.len() + b.len());
                    s.push_str(&a);
                    s.push_str(&b);
                    self.stack.push(Value::Str(Rc::new(s)));
                }
                OP_EQ_I | OP_NE_I | OP_LT_I | OP_LE_I | OP_GT_I | OP_GE_I => {
                    let b = self.pop_i64()?;
                    let a = self.pop_i64()?;
                    let r = match op {
                        OP_EQ_I => a == b,
                        OP_NE_I => a != b,
                        OP_LT_I => a < b,
                        OP_LE_I => a <= b,
                        OP_GT_I => a > b,
                        _ => a >= b,
                    };
                    self.stack.push(Value::Bool(r));
                }
                OP_EQ_F | OP_NE_F | OP_LT_F | OP_LE_F | OP_GT_F | OP_GE_F => {
                    let b = self.pop_f64()?;
                    let a = self.pop_f64()?;
                    let r = match op {
                        OP_EQ_F => a == b,
                        OP_NE_F => a != b,
                        OP_LT_F => a < b,
                        OP_LE_F => a <= b,
                        OP_GT_F => a > b,
                        _ => a >= b,
                    };
                    self.stack.push(Value::Bool(r));
                }
                OP_EQ_S | OP_NE_S => {
                    let b = self.pop()?.as_str().map_err(VmError::Trap)?;
                    let a = self.pop()?.as_str().map_err(VmError::Trap)?;
                    let r = if op == OP_EQ_S { a == b } else { a != b };
                    self.stack.push(Value::Bool(r));
                }
                OP_EQ_B | OP_NE_B => {
                    let b = self.pop()?.as_bool().map_err(VmError::Trap)?;
                    let a = self.pop()?.as_bool().map_err(VmError::Trap)?;
                    let r = if op == OP_EQ_B { a == b } else { a != b };
                    self.stack.push(Value::Bool(r));
                }
                OP_NOT => {
                    let a = self.pop()?.as_bool().map_err(VmError::Trap)?;
                    self.stack.push(Value::Bool(!a));
                }
                OP_AND | OP_OR => {
                    let b = self.pop()?.as_bool().map_err(VmError::Trap)?;
                    let a = self.pop()?.as_bool().map_err(VmError::Trap)?;
                    let r = if op == OP_AND { a && b } else { a || b };
                    self.stack.push(Value::Bool(r));
                }
                OP_BIT_AND | OP_BIT_OR | OP_BIT_XOR | OP_SHL | OP_SHR => {
                    let b = self.pop_i64()?;
                    let a = self.pop_i64()?;
                    let r = match op {
                        OP_BIT_AND => a & b,
                        OP_BIT_OR => a | b,
                        OP_BIT_XOR => a ^ b,
                        OP_SHL => ((a as u64) << ((b as u32) & 63)) as i64,
                        // i64 为有符号整数：右移采用算术右移（与 Rust `>>` 及 AArch64 ASRV 语义一致）
                        _ => a.wrapping_shr((b as u32) & 63),
                    };
                    self.stack.push(Value::I64(r));
                }
                OP_CAST_I2F => {
                    let a = self.pop_i64()?;
                    self.stack.push(Value::F64(a as f64));
                }
                OP_CAST_F2I => {
                    let a = self.pop_f64()?;
                    self.stack.push(Value::I64(a as i64));
                }
                OP_JMP => {
                    let t = u32op(1) as usize;
                    self.frames.last_mut().unwrap().pc = t;
                }
                OP_JZ => {
                    let t = u32op(1) as usize;
                    let c = self.pop()?.truthy().map_err(VmError::Trap)?;
                    if !c {
                        self.frames.last_mut().unwrap().pc = t;
                    }
                }
                OP_JNZ => {
                    let t = u32op(1) as usize;
                    let c = self.pop()?.truthy().map_err(VmError::Trap)?;
                    if c {
                        self.frames.last_mut().unwrap().pc = t;
                    }
                }
                OP_CALL => {
                    let idx = u32op(1) as usize;
                    let n = self.image.funcs[idx].n_params as usize;
                    if self.stack.len() < n {
                        return Err(VmError::Trap("调用参数不足（栈下溢）".into()));
                    }
                    let args: Vec<Value> = self.stack.drain(self.stack.len() - n..).collect();
                    self.push_frame(idx, args)?;
                }
                OP_CALL_BUILTIN => {
                    let id = Builtin::from_id(u32op(1)).ok_or_else(|| VmError::Trap("未知内建原语".into()))?;
                    let n = builtin_arity(id);
                    if self.stack.len() < n {
                        return Err(VmError::Trap("内建原语参数不足".into()));
                    }
                    let args: Vec<Value> = self.stack.drain(self.stack.len() - n..).collect();
                    match self.call_builtin(id, args)? {
                        Some(v) => self.stack.push(v),
                        None => {}
                    }
                }
                OP_RET => {
                    let v = self.stack.pop().ok_or_else(|| VmError::Trap("RET 栈下溢".into()))?;
                    self.frames.pop();
                    if self.frames.is_empty() {
                        return Ok(match v {
                            Value::I64(x) => (x & 0xFF) as i32,
                            _ => 0,
                        });
                    }
                    self.stack.push(v);
                }
                // 数组操作
                OP_ARR_NEW => {
                    let len = self.pop_i64()?;
                    if len < 0 {
                        return Err(VmError::Trap("数组长度不能为负".into()));
                    }
                    self.stack.push(Value::Array(Rc::new(RefCell::new(vec![Value::Unit; len as usize]))));
                }
                OP_ARR_LIT => {
                    let n = u32op(1) as usize;
                    if self.stack.len() < n {
                        return Err(VmError::Trap("ARR_LIT 栈下溢".into()));
                    }
                    let items: Vec<Value> = self.stack.drain(self.stack.len() - n..).collect();
                    self.stack.push(Value::Array(Rc::new(RefCell::new(items))));
                }
                OP_ARR_GET => {
                    let idx = self.pop_i64()?;
                    let arr = self.pop()?.as_arr().map_err(VmError::Trap)?;
                    let a = arr.borrow();
                    if idx < 0 || idx as usize >= a.len() {
                        return Err(VmError::Trap(format!("数组下标 {} 越界（长度 {}）", idx, a.len())));
                    }
                    let v = a[idx as usize].clone();
                    drop(a);
                    self.stack.push(v);
                }
                OP_ARR_SET => {
                    let val = self.pop()?;
                    let idx = self.pop_i64()?;
                    let arr = self.pop()?.as_arr().map_err(VmError::Trap)?;
                    let mut a = arr.borrow_mut();
                    if idx < 0 || idx as usize >= a.len() {
                        return Err(VmError::Trap(format!("数组下标 {} 越界（长度 {}）", idx, a.len())));
                    }
                    a[idx as usize] = val;
                }
                OP_ARR_LEN => {
                    let arr = self.pop()?.as_arr().map_err(VmError::Trap)?;
                    let n = arr.borrow().len() as i64;
                    self.stack.push(Value::I64(n));
                }
                OP_ARR_PUSH => {
                    let val = self.pop()?;
                    let arr = self.pop()?.as_arr().map_err(VmError::Trap)?;
                    arr.borrow_mut().push(val);
                }
                OP_ARR_POP => {
                    let arr = self.pop()?.as_arr().map_err(VmError::Trap)?;
                    let v = arr.borrow_mut().pop().ok_or_else(|| VmError::Trap("空数组不能弹出元素".into()))?;
                    self.stack.push(v);
                }
                OP_ARR_CLONE => {
                    let arr = self.pop()?.as_arr().map_err(VmError::Trap)?;
                    let copy = arr.borrow().clone();
                    self.stack.push(Value::Array(Rc::new(RefCell::new(copy))));
                }
                OP_STR_CLONE => {
                    // 字符串不可变，clone 只需共享底层 Rc（同时让字符边界缓存按身份复用）。
                    let s = self.pop()?.as_str().map_err(VmError::Trap)?;
                    self.stack.push(Value::Str(s));
                }
                OP_STR_LEN => {
                    let s = self.pop()?.as_str().map_err(VmError::Trap)?;
                    // 以 Unicode 标量数量计（与 li 层 `str.len()` 一致）
                    let bounds = self.char_bounds(&s);
                    self.stack.push(Value::I64((bounds.len() - 1) as i64));
                }
                OP_STR_BYTE => {
                    let idx = self.pop_i64()?;
                    let s = self.pop()?.as_str().map_err(VmError::Trap)?;
                    let bytes = s.as_bytes();
                    if idx < 0 || idx as usize >= bytes.len() {
                        return Err(VmError::Trap(format!("字符串字节下标 {} 越界", idx)));
                    }
                    self.stack.push(Value::I64(bytes[idx as usize] as i64));
                }
                OP_STR_SLICE => {
                    let end = self.pop_i64()?;
                    let start = self.pop_i64()?;
                    let s = self.pop()?.as_str().map_err(VmError::Trap)?;
                    let bounds = self.char_bounds(&s);
                    let n = bounds.len() - 1;
                    if start < 0 || end < start || end as usize > n {
                        return Err(VmError::Trap(format!(
                            "字符串切片 [{}, {}) 越界（长度 {}）",
                            start, end, n
                        )));
                    }
                    let bs = bounds[start as usize];
                    let be = bounds[end as usize];
                    self.stack.push(Value::Str(Rc::new(s[bs..be].to_string())));
                }
                OP_STRUCT_NEW => {
                    let n = u32op(1) as usize;
                    if self.stack.len() < n {
                        return Err(VmError::Trap("STRUCT_NEW 栈下溢".into()));
                    }
                    let fields: Vec<Value> = self.stack.drain(self.stack.len() - n..).collect();
                    self.stack.push(Value::Struct(Rc::new(RefCell::new(fields))));
                }
                OP_FIELD_GET => {
                    let idx = u32op(1) as usize;
                    let st = self.pop()?.as_struct().map_err(VmError::Trap)?;
                    let b = st.borrow();
                    let v = b.get(idx).cloned().ok_or_else(|| VmError::Trap("字段索引越界".into()))?;
                    drop(b);
                    self.stack.push(v);
                }
                OP_FIELD_SET => {
                    let idx = u32op(1) as usize;
                    let val = self.pop()?;
                    let st = self.pop()?.as_struct().map_err(VmError::Trap)?;
                    let mut b = st.borrow_mut();
                    if idx >= b.len() {
                        return Err(VmError::Trap("字段索引越界".into()));
                    }
                    b[idx] = val;
                }
                _ => return Err(VmError::Trap(format!("执行引擎遇到未知操作码 0x{:02X}", op))),
            }
        }
    }

    fn push_frame(&mut self, func: usize, args: Vec<Value>) -> Result<(), VmError> {
        if self.frames.len() >= 4096 {
            return Err(VmError::Trap("调用栈溢出（递归过深）".into()));
        }
        let f = &self.image.funcs[func];
        if args.len() != f.n_params as usize {
            return Err(VmError::Trap(format!(
                "调用 `{}` 参数个数不匹配：期望 {}，实际 {}",
                f.name,
                f.n_params,
                args.len()
            )));
        }
        let mut locals = vec![Value::Unit; f.n_locals as usize];
        for (i, a) in args.into_iter().enumerate() {
            locals[i] = a;
        }
        self.frames.push(Frame { func, pc: 0, base: 0, locals });
        Ok(())
    }

    fn pop(&mut self) -> Result<Value, VmError> {
        self.stack.pop().ok_or_else(|| VmError::Trap("栈下溢".into()))
    }
    fn pop_i64(&mut self) -> Result<i64, VmError> {
        let v = self.pop()?;
        v.as_i64().map_err(VmError::Trap)
    }
    fn pop_f64(&mut self) -> Result<f64, VmError> {
        let v = self.pop()?;
        v.as_f64().map_err(VmError::Trap)
    }

    fn call_builtin(&mut self, id: Builtin, args: Vec<Value>) -> Result<Option<Value>, VmError> {
        match id {
            Builtin::Print => {
                let s = args[0].as_str().map_err(VmError::Trap)?;
                print!("{}", s);
                let _ = std::io::stdout().flush();
                Ok(Some(Value::Unit))
            }
            Builtin::Println => {
                let s = args[0].as_str().map_err(VmError::Trap)?;
                println!("{}", s);
                let _ = std::io::stdout().flush();
                Ok(Some(Value::Unit))
            }
            Builtin::PrintI64 => {
                let v = args[0].as_i64().map_err(VmError::Trap)?;
                print!("{}", v);
                let _ = std::io::stdout().flush();
                Ok(Some(Value::Unit))
            }
            Builtin::PrintlnI64 => {
                let v = args[0].as_i64().map_err(VmError::Trap)?;
                println!("{}", v);
                let _ = std::io::stdout().flush();
                Ok(Some(Value::Unit))
            }
            Builtin::PrintlnF64 => {
                let v = args[0].as_f64().map_err(VmError::Trap)?;
                println!("{}", format_f64(v));
                let _ = std::io::stdout().flush();
                Ok(Some(Value::Unit))
            }
            Builtin::Panic => {
                let s = args[0].as_str().map_err(VmError::Trap)?;
                let ctx = if self.current_test.is_empty() {
                    String::new()
                } else {
                    format!(" [测试 {}]", self.current_test)
                };
                eprintln!("panic{}: {}", ctx, s);
                let _ = std::io::stderr().flush();
                Err(VmError::Exit(101))
            }
            Builtin::Target => Ok(Some(Value::Str(Rc::new(self.target_name.clone())))),
            Builtin::Stage => Ok(Some(Value::I64(1))),
            Builtin::Env => {
                let name = args[0].as_str().map_err(VmError::Trap)?;
                let v = std::env::var(name.as_str()).unwrap_or_default();
                Ok(Some(Value::Str(Rc::new(v))))
            }
            Builtin::StrFromI64 => {
                let v = args[0].as_i64().map_err(VmError::Trap)?;
                Ok(Some(Value::Str(Rc::new(v.to_string()))))
            }
            Builtin::StrFromF64 => {
                let v = args[0].as_f64().map_err(VmError::Trap)?;
                Ok(Some(Value::Str(Rc::new(format_f64(v)))))
            }
            Builtin::SysExit => {
                let code = args[0].as_i64().map_err(VmError::Trap)?;
                Err(VmError::Exit((code & 0xFF) as i32))
            }
            Builtin::ReadFile => {
                let path = args[0].as_str().map_err(VmError::Trap)?;
                let s = std::fs::read_to_string(path.as_str()).unwrap_or_default();
                Ok(Some(Value::Str(Rc::new(s))))
            }
            Builtin::WriteFile => {
                let path = args[0].as_str().map_err(VmError::Trap)?;
                let data = args[1].as_str().map_err(VmError::Trap)?;
                let r = match std::fs::write(path.as_str(), data.as_bytes()) {
                    Ok(_) => 0,
                    Err(_) => -1,
                };
                Ok(Some(Value::I64(r)))
            }
            Builtin::TimeMs => {
                let ms = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map(|d| d.as_millis() as i64)
                    .unwrap_or(0);
                Ok(Some(Value::I64(ms)))
            }
            Builtin::TcpConnect => {
                let host = args[0].as_str().map_err(VmError::Trap)?;
                let port = args[1].as_i64().map_err(VmError::Trap)? as u16;
                match TcpStream::connect((host.as_str(), port)) {
                    Ok(s) => {
                        self.conns.push(Some(s));
                        Ok(Some(Value::I64((self.conns.len() - 1) as i64)))
                    }
                    Err(_) => Ok(Some(Value::I64(-1))),
                }
            }
            Builtin::TcpSend => {
                let idx = args[0].as_i64().map_err(VmError::Trap)? as usize;
                let data = args[1].as_str().map_err(VmError::Trap)?;
                let Some(Some(stream)) = self.conns.get_mut(idx) else {
                    return Ok(Some(Value::I64(-1)));
                };
                match stream.write(data.as_bytes()) {
                    Ok(n) => Ok(Some(Value::I64(n as i64))),
                    Err(_) => Ok(Some(Value::I64(-1))),
                }
            }
            Builtin::TcpRecv => {
                let idx = args[0].as_i64().map_err(VmError::Trap)? as usize;
                let max = args[1].as_i64().map_err(VmError::Trap)? as usize;
                let Some(Some(stream)) = self.conns.get_mut(idx) else {
                    return Ok(Some(Value::Str(Rc::new(String::new()))));
                };
                let mut buf = vec![0u8; max];
                match stream.read(&mut buf) {
                    Ok(0) => Ok(Some(Value::Str(Rc::new(String::new())))),
                    Ok(n) => {
                        buf.truncate(n);
                        Ok(Some(Value::Str(Rc::new(String::from_utf8_lossy(&buf).to_string()))))
                    }
                    Err(_) => Ok(Some(Value::Str(Rc::new(String::new())))),
                }
            }
            Builtin::TcpClose => {
                let idx = args[0].as_i64().map_err(VmError::Trap)? as usize;
                if let Some(slot) = self.conns.get_mut(idx) {
                    *slot = None;
                    Ok(Some(Value::I64(0)))
                } else {
                    Ok(Some(Value::I64(-1)))
                }
            }
            Builtin::StrByte => {
                let idx = args[1].as_i64().map_err(VmError::Trap)?;
                let s = args[0].as_str().map_err(VmError::Trap)?;
                let bytes = s.as_bytes();
                if idx < 0 || idx as usize >= bytes.len() {
                    return Err(VmError::Trap(format!("字符串字节下标 {} 越界", idx)));
                }
                Ok(Some(Value::I64(bytes[idx as usize] as i64)))
            }
            Builtin::StrSlice => {
                let end = args[2].as_i64().map_err(VmError::Trap)?;
                let start = args[1].as_i64().map_err(VmError::Trap)?;
                let s = args[0].as_str().map_err(VmError::Trap)?;
                let bounds = self.char_bounds(&s);
                let n = bounds.len() - 1;
                if start < 0 || end < start || end as usize > n {
                    return Err(VmError::Trap(format!(
                        "字符串切片 [{}, {}) 越界（长度 {}）",
                        start, end, n
                    )));
                }
                let bs = bounds[start as usize];
                let be = bounds[end as usize];
                Ok(Some(Value::Str(Rc::new(s[bs..be].to_string()))))
            }
            Builtin::StrOrd => {
                // 返回第 idx 个 Unicode 标量字符的码点（O(1) 字符边界索引）
                let idx = args[1].as_i64().map_err(VmError::Trap)?;
                let s = args[0].as_str().map_err(VmError::Trap)?;
                let bounds = self.char_bounds(&s);
                let n = bounds.len() - 1;
                if idx < 0 || idx as usize >= n {
                    return Err(VmError::Trap(format!("字符串字符下标 {} 越界（长度 {}）", idx, n)));
                }
                let bs = bounds[idx as usize];
                let ch = s[bs..].chars().next().unwrap();
                Ok(Some(Value::I64(ch as i64)))
            }
            Builtin::TestBegin => {
                let name = args[0].as_str().map_err(VmError::Trap)?;
                self.current_test = (*name).clone();
                print!("[测试] {} ... ", name);
                let _ = std::io::stdout().flush();
                Ok(Some(Value::Unit))
            }
            Builtin::TestEnd => {
                println!("通过");
                let _ = std::io::stdout().flush();
                Ok(Some(Value::Unit))
            }
        }
    }
}

fn format_f64(v: f64) -> String {
    if v.is_nan() {
        return "NaN".into();
    }
    if v.is_infinite() {
        return if v > 0.0 { "inf".into() } else { "-inf".into() };
    }
    if v == v.trunc() && v.abs() < 1e15 {
        format!("{:.1}", v)
    } else {
        format!("{}", v)
    }
}

/// 辅助：统计每个操作码出现次数（用于测试与自检）
pub fn opcode_histogram(img: &LinkedImage) -> HashMap<u8, usize> {
    let mut hist = HashMap::new();
    for f in &img.funcs {
        let start = f.entry_offset as usize;
        let end = start + f.code_len as usize;
        let code = &img.code[start..end];
        let mut p = 0;
        while p < code.len() {
            let op = code[p];
            *hist.entry(op).or_insert(0) += 1;
            match operand_size(op) {
                Some(n) => p += 1 + n,
                None => break,
            }
        }
    }
    hist
}