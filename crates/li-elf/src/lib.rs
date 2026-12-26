//! # li-elf
//!
//! “李 / li”语言 M1 的 ELF64 可执行文件写出器。
//!
//! 直接手写 ELF64 头与程序头（PT_LOAD），不依赖任何外部工具或库。
//! 生成的映像是固定虚拟基址 `0x400000` 的单段 `ET_EXEC` 可执行文件，
//! 头、代码、只读数据与可写全局数据位于同一个 `PF_R | PF_W | PF_X` 可加载段中。

use std::fmt;

/// 映像虚拟基址。
pub const BASE_VADDR: u64 = 0x0040_0000;

/// ELF64 文件头大小。
pub const ELF_HEADER_SIZE: usize = 64;
/// 单个 ELF64 程序头大小。
pub const PROGRAM_HEADER_SIZE: usize = 56;
/// 程序头表在文件中的偏移。
pub const PROGRAM_HEADER_OFFSET: usize = ELF_HEADER_SIZE;
/// 代码/只读数据负载起始的文件偏移（128 = 64 + 56 + 8 字节对齐填充）。
pub const PAYLOAD_OFFSET: usize = 128;
/// 负载起始的虚拟地址。
pub const PAYLOAD_VADDR: u64 = BASE_VADDR + PAYLOAD_OFFSET as u64;

/// ELF 写出错误。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ElfError {
    /// 中文错误消息。
    pub message_zh: String,
    /// 英文错误消息。
    pub message_en: String,
}

impl ElfError {
    /// 创建 ELF 错误。
    pub fn new(message_zh: impl Into<String>, message_en: impl Into<String>) -> Self {
        Self {
            message_zh: message_zh.into(),
            message_en: message_en.into(),
        }
    }
}

impl fmt::Display for ElfError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} ({})", self.message_zh, self.message_en)
    }
}

impl std::error::Error for ElfError {}

/// 使用给定的入口虚拟地址和负载字节构造完整的 ELF64 可执行映像。
///
/// `payload` 从文件偏移 [`PAYLOAD_OFFSET`]（虚拟地址 [`PAYLOAD_VADDR`]）开始，
/// 应包含代码、对齐填充与只读数据。返回完整 ELF 文件字节。
pub fn build_executable(entry_vaddr: u64, payload: &[u8]) -> Result<Vec<u8>, ElfError> {
    let total_len = PAYLOAD_OFFSET.checked_add(payload.len()).ok_or_else(|| {
        ElfError::new(
            "ELF 映像总大小溢出",
            "ELF image total size overflows address space",
        )
    })?;
    if total_len > u32::MAX as usize {
        return Err(ElfError::new(
            "ELF 映像过大，超过 4 GiB 限制",
            "ELF image is too large (exceeds the 4 GiB limit)",
        ));
    }
    let end_vaddr = BASE_VADDR + total_len as u64;
    if entry_vaddr < PAYLOAD_VADDR || entry_vaddr >= end_vaddr {
        return Err(ElfError::new(
            format!(
                "ELF 入口地址 {entry_vaddr:#x} 不在映像范围 [{PAYLOAD_VADDR:#x}, {end_vaddr:#x}) 内"
            ),
            format!(
                "ELF entry address {entry_vaddr:#x} is outside the image range [{PAYLOAD_VADDR:#x}, {end_vaddr:#x})"
            ),
        ));
    }

    let mut bytes = vec![0u8; PAYLOAD_OFFSET];

    // ---- ELF64 头（64 字节） ----
    let mut cursor = 0usize;
    macro_rules! put {
        ($data:expr) => {{
            let data: &[u8] = $data;
            bytes[cursor..cursor + data.len()].copy_from_slice(data);
            cursor += data.len();
        }};
    }
    put!(b"\x7fELF"); // e_ident magic
    put!(&[2]); // EI_CLASS = ELFCLASS64
    put!(&[1]); // EI_DATA = ELFDATA2LSB
    put!(&[1]); // EI_VERSION = EV_CURRENT
    put!(&[0]); // EI_OSABI = ELFOSABI_NONE
    put!(&[0]); // EI_ABIVERSION
    put!(&[0u8; 7]); // padding
    put!(&2u16.to_le_bytes()); // e_type = ET_EXEC
    put!(&62u16.to_le_bytes()); // e_machine = EM_X86_64
    put!(&1u32.to_le_bytes()); // e_version
    put!(&entry_vaddr.to_le_bytes()); // e_entry
    put!(&(PROGRAM_HEADER_OFFSET as u64).to_le_bytes()); // e_phoff
    put!(&0u64.to_le_bytes()); // e_shoff
    put!(&0u32.to_le_bytes()); // e_flags
    put!(&(ELF_HEADER_SIZE as u16).to_le_bytes()); // e_ehsize
    put!(&(PROGRAM_HEADER_SIZE as u16).to_le_bytes()); // e_phentsize
    put!(&1u16.to_le_bytes()); // e_phnum
    put!(&0u16.to_le_bytes()); // e_shentsize
    put!(&0u16.to_le_bytes()); // e_shnum
    put!(&0u16.to_le_bytes()); // e_shstrndx
    debug_assert_eq!(cursor, ELF_HEADER_SIZE);

    // ---- 程序头：单个 PT_LOAD（R+X），文件偏移 0 映射到 BASE_VADDR ----
    let total_u64 = total_len as u64;
    put!(&1u32.to_le_bytes()); // p_type = PT_LOAD
    put!(&7u32.to_le_bytes()); // p_flags = PF_R | PF_W | PF_X（含可写全局数据区）
    put!(&0u64.to_le_bytes()); // p_offset
    put!(&BASE_VADDR.to_le_bytes()); // p_vaddr
    put!(&BASE_VADDR.to_le_bytes()); // p_paddr
    put!(&total_u64.to_le_bytes()); // p_filesz
    put!(&total_u64.to_le_bytes()); // p_memsz
    put!(&0x1000u64.to_le_bytes()); // p_align
    debug_assert_eq!(cursor, ELF_HEADER_SIZE + PROGRAM_HEADER_SIZE);

    // 64 + 56 = 120；剩余 8 字节保持为零填充。
    bytes.extend_from_slice(payload);
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_valid_elf64_header_and_program_header() {
        let payload = vec![0x90u8; 32];
        let entry = PAYLOAD_VADDR;
        let elf = build_executable(entry, &payload).unwrap();

        assert_eq!(&elf[0..4], b"\x7fELF");
        assert_eq!(elf[4], 2); // ELFCLASS64
        assert_eq!(elf[5], 1); // little endian
        assert_eq!(u16::from_le_bytes([elf[16], elf[17]]), 2); // ET_EXEC
        assert_eq!(u16::from_le_bytes([elf[18], elf[19]]), 62); // x86-64
        assert_eq!(u32::from_le_bytes(elf[20..24].try_into().unwrap()), 1);
        assert_eq!(u64::from_le_bytes(elf[24..32].try_into().unwrap()), entry);
        assert_eq!(u64::from_le_bytes(elf[32..40].try_into().unwrap()), 64);
        assert_eq!(u16::from_le_bytes([elf[52], elf[53]]), 64);
        assert_eq!(u16::from_le_bytes([elf[54], elf[55]]), 56);
        assert_eq!(u16::from_le_bytes([elf[56], elf[57]]), 1);

        let ph = 64;
        assert_eq!(u32::from_le_bytes(elf[ph..ph + 4].try_into().unwrap()), 1);
        assert_eq!(
            u32::from_le_bytes(elf[ph + 4..ph + 8].try_into().unwrap()),
            7
        );
        assert_eq!(
            u64::from_le_bytes(elf[ph + 8..ph + 16].try_into().unwrap()),
            0
        );
        assert_eq!(
            u64::from_le_bytes(elf[ph + 16..ph + 24].try_into().unwrap()),
            BASE_VADDR
        );
        let total = (PAYLOAD_OFFSET + payload.len()) as u64;
        assert_eq!(
            u64::from_le_bytes(elf[ph + 32..ph + 40].try_into().unwrap()),
            total
        );
        assert_eq!(
            u64::from_le_bytes(elf[ph + 40..ph + 48].try_into().unwrap()),
            total
        );
        assert_eq!(
            u64::from_le_bytes(elf[ph + 48..ph + 56].try_into().unwrap()),
            0x1000
        );
        assert_eq!(elf.len(), PAYLOAD_OFFSET + payload.len());
        assert_eq!(&elf[PAYLOAD_OFFSET..], payload.as_slice());
    }

    #[test]
    fn rejects_entry_outside_image() {
        let error = build_executable(0x1000, &[0u8; 8]).unwrap_err();
        assert!(error.message_zh.contains("入口地址"));
        assert!(error.message_en.contains("entry address"));
    }
}
