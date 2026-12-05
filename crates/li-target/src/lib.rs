//! 李语言目标平台描述

/// 目标平台描述
pub struct TargetSpec {
    pub arch: Arch,
    pub os: Os,
    pub abi: Abi,
    pub entry: &'static str,
    pub object_format: ObjectFormat,
}

/// 目标架构
pub enum Arch {
    X86_64,
}

/// 目标操作系统
pub enum Os {
    Linux,
}

/// 目标 ABI
pub enum Abi {
    SysV,
}

/// 目标文件格式
pub enum ObjectFormat {
    Elf,
}

/// 返回 M1 使用的宿主目标平台
pub fn host_m1() -> TargetSpec {
    todo!()
}
