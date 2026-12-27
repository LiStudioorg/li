//! 语言内建原语元数据（名称、参数数量与 unsafe 类别）。 | EN: Language built-in primitive metadata (name, arity, unsafe category).
//! 这里只保存元数据，不包含任何解释执行逻辑；原生后端直接按名称降级到系统调用或运行时辅助。 | EN: Only metadata lives here; no interpretation logic; the native backend lowers names directly to syscalls or runtime helpers.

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

/// 内建原语的参数个数。 | EN: Arity of built-in primitives.
pub fn builtin_arity(id: Builtin) -> usize {
    match id {
        Builtin::Print | Builtin::Println | Builtin::PrintI64 | Builtin::PrintlnI64
        | Builtin::PrintlnF64 | Builtin::Panic | Builtin::Env | Builtin::StrFromI64
        | Builtin::StrFromF64 | Builtin::SysExit | Builtin::ReadFile | Builtin::TcpClose
        | Builtin::TestBegin => 1,
        Builtin::Target | Builtin::Stage | Builtin::TimeMs | Builtin::TestEnd => 0,
        Builtin::WriteFile | Builtin::TcpConnect | Builtin::TcpSend | Builtin::TcpRecv
        | Builtin::StrByte | Builtin::StrOrd => 2,
        Builtin::StrSlice => 3,
    }
}

/// 返回内建原语对应的“不安全操作类别”，None 表示安全原语。 | EN: Return the unsafe-operation category for a built-in primitive; None means safe primitive.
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