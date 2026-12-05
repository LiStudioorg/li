//! 李语言 ELF 可执行文件生成

/// 根据机器码、入口地址与目标平台生成 ELF 可执行文件字节
pub fn build(code: &[u8], entry: u64, target: &li_target::TargetSpec) -> Vec<u8> {
    todo!()
}
