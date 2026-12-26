//! # li-linker
//!
//! “李 / li”语言 M1 自包含链接器。
//!
//! 把 [`li_runtime`] 生成的入口/运行时机器码与 [`li_codegen_x86_64`] 生成的
//! 用户代码按固定布局拼接为一个可加载映像，解析函数调用与字符串地址重定位，
//! 再交给 [`li_elf`] 写出 ELF64 可执行文件。全程在 Rust 内完成，不启动外部链接器。
//!
//! 布局（虚拟基址 `0x400000`，负载文件偏移 128）：
//! ```text
//! [ELF 头 + 程序头 128 字节][运行时代码][16 字节对齐填充][用户代码][16 字节对齐][只读字符串]
//! ```
//! 所有内容位于同一个 `PF_R | PF_X` 的 `PT_LOAD` 段。

use std::collections::HashMap;
use std::fmt;

use li_codegen_x86_64::{string_symbol, CodegenObject, RelocKind};
use li_elf::{build_executable, ElfError, BASE_VADDR, PAYLOAD_OFFSET, PAYLOAD_VADDR};
use li_runtime::runtime_object;

/// 入口函数符号名。
pub const ENTRY_SYMBOL: &str = "主";

/// 链接错误（双语）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkError {
    /// 中文消息。
    pub message_zh: String,
    /// 英文消息。
    pub message_en: String,
}

impl LinkError {
    /// 创建链接错误。
    pub fn new(message_zh: impl Into<String>, message_en: impl Into<String>) -> Self {
        Self {
            message_zh: message_zh.into(),
            message_en: message_en.into(),
        }
    }
}

impl fmt::Display for LinkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} ({})", self.message_zh, self.message_en)
    }
}

impl std::error::Error for LinkError {}

/// 链接产物。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkedImage {
    /// 完整 ELF64 文件字节。
    pub bytes: Vec<u8>,
    /// 程序入口虚拟地址（`_start`）。
    pub entry: u64,
    /// 最终符号表（符号名, 虚拟地址），按加入顺序去重后保留。
    pub symbols: Vec<(String, u64)>,
}

fn align16(value: usize) -> usize {
    (value + 15) & !15
}

/// 把代码生成对象与运行时链接为 ELF64 可执行文件。
pub fn link(object: &CodegenObject) -> Result<LinkedImage, LinkError> {
    let runtime = runtime_object(ENTRY_SYMBOL);

    let runtime_base = PAYLOAD_VADDR;
    let user_offset_in_payload = align16(runtime.code.len());
    let user_base = PAYLOAD_VADDR + user_offset_in_payload as u64;
    let rodata_offset_in_payload = user_offset_in_payload + align16(object.code.len());
    let rodata_base = PAYLOAD_VADDR + rodata_offset_in_payload as u64;

    // 组装负载。
    let mut payload = Vec::with_capacity(
        rodata_offset_in_payload + object.strings.iter().map(|s| s.len()).sum::<usize>(),
    );
    payload.extend_from_slice(&runtime.code);
    payload.resize(user_offset_in_payload, 0x90);
    payload.extend_from_slice(&object.code);
    payload.resize(rodata_offset_in_payload, 0x90);

    // 符号表：运行时 -> 用户函数 -> 字符串。重名视为链接错误。
    let mut symbol_addrs: HashMap<String, u64> = HashMap::new();
    let mut symbols: Vec<(String, u64)> = Vec::new();
    let mut define = |name: String, addr: u64| -> Result<(), LinkError> {
        if let Some(previous) = symbol_addrs.get(&name) {
            return Err(LinkError::new(
                format!(
                    "链接错误：符号 '{name}' 重复定义（已定义于 {previous:#x}，新定义于 {addr:#x}）"
                ),
                format!(
                    "link error: duplicate symbol '{name}' (already defined at {previous:#x}, redefined at {addr:#x})"
                ),
            ));
        }
        symbol_addrs.insert(name.clone(), addr);
        symbols.push((name, addr));
        Ok(())
    };

    for symbol in &runtime.symbols {
        if symbol.offset >= runtime.code.len() {
            return Err(LinkError::new(
                format!("运行时符号 '{}' 偏移越界", symbol.name),
                format!("runtime symbol '{}' offset is out of range", symbol.name),
            ));
        }
        define(symbol.name.clone(), runtime_base + symbol.offset as u64)?;
    }
    for symbol in &object.symbols {
        if symbol.offset >= object.code.len() {
            return Err(LinkError::new(
                format!("函数符号 '{}' 偏移越界", symbol.name),
                format!("function symbol '{}' offset is out of range", symbol.name),
            ));
        }
        define(symbol.name.clone(), user_base + symbol.offset as u64)?;
    }
    for (id, text) in object.strings.iter().enumerate() {
        let name = string_symbol(id as u32);
        let addr = rodata_base + payload.len().saturating_sub(rodata_offset_in_payload) as u64;
        define(name, addr)?;
        payload.extend_from_slice(text);
        // 字符串之间插入 1 字节 0 终止符，便于调试与未来 C 互操作；不计入切片长度。
        payload.push(0);
    }

    // 全局数据区（可写）：位于字符串之后、按 16 字节对齐。
    let data_offset_in_payload = if object.data.is_empty() {
        None
    } else {
        let offset = align16(payload.len());
        payload.resize(offset, 0);
        Some(offset)
    };
    if let Some(offset) = data_offset_in_payload {
        let data_base = PAYLOAD_VADDR + offset as u64;
        for symbol in &object.data_symbols {
            if symbol.offset >= object.data.len() {
                return Err(LinkError::new(
                    format!("全局数据符号 '{}' 偏移越界", symbol.name),
                    format!(
                        "global data symbol '{}' offset is out of range",
                        symbol.name
                    ),
                ));
            }
            define(symbol.name.clone(), data_base + symbol.offset as u64)?;
        }
        payload.extend_from_slice(&object.data);
    }

    // 解析重定位。
    let apply = |payload: &mut [u8],
                 field_file_offset: usize,
                 field_vaddr: u64,
                 symbol: &str,
                 addend: i64,
                 kind: RelocKind|
     -> Result<(), LinkError> {
        let Some(&target) = symbol_addrs.get(symbol) else {
            let hint_zh = if symbol == ENTRY_SYMBOL {
                "（缺少入口函数 '主'）"
            } else {
                ""
            };
            let hint_en = if symbol == ENTRY_SYMBOL {
                " (entry function '主' is missing)"
            } else {
                ""
            };
            return Err(LinkError::new(
                format!("链接错误：未定义符号 '{symbol}'{hint_zh}"),
                format!("link error: undefined symbol '{symbol}'{hint_en}"),
            ));
        };
        let payload_index = field_file_offset
            .checked_sub(PAYLOAD_OFFSET)
            .ok_or_else(|| {
                LinkError::new(
                    "链接错误：重定位位置早于负载起始",
                    "link error: relocation site precedes payload start",
                )
            })?;
        match kind {
            RelocKind::Abs64 => {
                if payload_index + 8 > payload.len() {
                    return Err(LinkError::new(
                        "链接错误：64 位重定位越界",
                        "link error: 64-bit relocation is out of bounds",
                    ));
                }
                let value = target.wrapping_add(addend as u64);
                payload[payload_index..payload_index + 8].copy_from_slice(&value.to_le_bytes());
            }
            RelocKind::Rel32 => {
                if payload_index + 4 > payload.len() {
                    return Err(LinkError::new(
                        "链接错误：32 位相对重定位越界",
                        "link error: 32-bit relative relocation is out of bounds",
                    ));
                }
                let displacement = target as i64 + addend - (field_vaddr as i64 + 4);
                let displacement_i32 = i32::try_from(displacement).map_err(|_| {
                    LinkError::new(
                        format!("链接错误：对 '{symbol}' 的相对跳转超出 32 位范围"),
                        format!("link error: relative branch to '{symbol}' is out of 32-bit range"),
                    )
                })?;
                payload[payload_index..payload_index + 4]
                    .copy_from_slice(&displacement_i32.to_le_bytes());
            }
        }
        Ok(())
    };

    // 运行时重定位：目前只有 `call 主`（Rel32，位置相对运行时起点）。
    for reloc in &runtime.relocations {
        if reloc.offset + 4 > runtime.code.len() {
            return Err(LinkError::new(
                format!("运行时重定位偏移 {} 越界", reloc.offset),
                format!(
                    "runtime relocation offset {} is out of bounds",
                    reloc.offset
                ),
            ));
        }
        let field_file_offset = PAYLOAD_OFFSET + reloc.offset;
        let field_vaddr = runtime_base + reloc.offset as u64;
        apply(
            &mut payload,
            field_file_offset,
            field_vaddr,
            &reloc.symbol,
            reloc.addend,
            RelocKind::Rel32,
        )?;
    }

    // 用户代码重定位：偏移相对用户代码起点。
    for reloc in &object.relocations {
        let width = match reloc.kind {
            RelocKind::Abs64 => 8,
            RelocKind::Rel32 => 4,
        };
        if reloc.offset + width > object.code.len() {
            return Err(LinkError::new(
                format!("用户重定位偏移 {} 越界", reloc.offset),
                format!("user relocation offset {} is out of bounds", reloc.offset),
            ));
        }
        let field_file_offset = PAYLOAD_OFFSET + user_offset_in_payload + reloc.offset;
        let field_vaddr = user_base + reloc.offset as u64;
        apply(
            &mut payload,
            field_file_offset,
            field_vaddr,
            &reloc.symbol,
            reloc.addend,
            reloc.kind,
        )?;
    }

    // 数据段重定位：偏移相对数据段起点。
    if let Some(data_offset) = data_offset_in_payload {
        let data_base = PAYLOAD_VADDR + data_offset as u64;
        for reloc in &object.data_relocations {
            let width = 8; // 数据段仅使用 64 位绝对重定位
            if reloc.offset + width > object.data.len() {
                return Err(LinkError::new(
                    format!("数据重定位偏移 {} 越界", reloc.offset),
                    format!("data relocation offset {} is out of bounds", reloc.offset),
                ));
            }
            let field_file_offset = PAYLOAD_OFFSET + data_offset + reloc.offset;
            let field_vaddr = data_base + reloc.offset as u64;
            apply(
                &mut payload,
                field_file_offset,
                field_vaddr,
                &reloc.symbol,
                reloc.addend,
                RelocKind::Abs64,
            )?;
        }
    }

    let entry = *symbol_addrs.get("_start").ok_or_else(|| {
        LinkError::new(
            "链接错误：运行时缺少 '_start' 入口符号",
            "link error: runtime is missing the '_start' entry symbol",
        )
    })?;

    let bytes =
        build_executable(entry_offset(entry, runtime_base)?, &payload).map_err(|error| {
            let ElfError {
                message_zh,
                message_en,
            } = error;
            LinkError::new(message_zh, message_en)
        })?;

    Ok(LinkedImage {
        bytes,
        entry,
        symbols,
    })
}

/// 入口必须位于运行时起点（当前 `_start` 偏移为 0）。
fn entry_offset(entry: u64, runtime_base: u64) -> Result<u64, LinkError> {
    if entry != runtime_base {
        // _start 目前固定在运行时首字节；若未来布局变化，这里给出明确错误。
        return Err(LinkError::new(
            format!("链接错误：_start 地址 {entry:#x} 与预期 {runtime_base:#x} 不符"),
            format!(
                "link error: _start address {entry:#x} does not match expected {runtime_base:#x}"
            ),
        ));
    }
    Ok(entry)
}

/// 返回当前链接布局的虚拟基址（供测试/CLI 报告使用）。
pub fn base_vaddr() -> u64 {
    BASE_VADDR
}

#[cfg(test)]
mod tests {
    use super::*;
    use li_codegen_x86_64::CodegenSymbol;

    fn empty_object() -> CodegenObject {
        CodegenObject {
            code: vec![0xC3],
            symbols: vec![CodegenSymbol {
                name: "主".to_string(),
                offset: 0,
            }],
            relocations: vec![],
            strings: vec![],
            data: vec![],
            data_symbols: vec![],
            data_relocations: vec![],
        }
    }

    #[test]
    fn links_minimal_main_and_resolves_runtime_call() {
        let image = link(&empty_object()).unwrap();
        assert_eq!(image.entry, PAYLOAD_VADDR);
        // call 主 的相对偏移应指向用户代码起点。
        let runtime_len = runtime_object("主").code.len();
        let call_disp_offset = li_elf::PAYLOAD_OFFSET + 7;
        let disp = i32::from_le_bytes(
            image.bytes[call_disp_offset..call_disp_offset + 4]
                .try_into()
                .unwrap(),
        );
        let next_ip = image.entry + 7 + 4;
        let target = (next_ip as i64 + disp as i64) as u64;
        assert_eq!(target, PAYLOAD_VADDR + align16(runtime_len) as u64);
    }

    #[test]
    fn rejects_missing_main() {
        let mut object = empty_object();
        object.symbols.clear();
        let error = link(&object).unwrap_err();
        assert!(error.message_zh.contains("主"));
        assert!(error.message_en.contains("entry function"));
    }

    #[test]
    fn rejects_duplicate_symbol_definitions() {
        let mut object = empty_object();
        object.symbols.push(CodegenSymbol {
            name: "_start".to_string(),
            offset: 0,
        });
        let error = link(&object).unwrap_err();
        assert!(error.message_zh.contains("重复定义"));
        assert!(error.message_en.contains("duplicate symbol"));
    }

    #[test]
    fn rejects_undefined_relocation_symbol() {
        let mut object = empty_object();
        object.code = vec![0xE8, 0, 0, 0, 0, 0xC3];
        object
            .relocations
            .push(li_codegen_x86_64::CodegenRelocation {
                offset: 1,
                symbol: "不存在".to_string(),
                addend: 0,
                kind: RelocKind::Rel32,
            });
        let error = link(&object).unwrap_err();
        assert!(error.message_zh.contains("未定义符号"));
        assert!(error.message_en.contains("undefined symbol"));
    }

    #[test]
    fn resolves_absolute_string_symbol() {
        let mut object = empty_object();
        // movabs rax, __li_str_0（10 字节）+ ret
        object.code = vec![0x48, 0xB8, 0, 0, 0, 0, 0, 0, 0, 0, 0xC3];
        object
            .relocations
            .push(li_codegen_x86_64::CodegenRelocation {
                offset: 2,
                symbol: "__li_str_0".to_string(),
                addend: 0,
                kind: RelocKind::Abs64,
            });
        object.strings = vec![b"hello".to_vec()];
        let image = link(&object).unwrap();
        let runtime_len = runtime_object("主").code.len();
        let user_base = PAYLOAD_VADDR + align16(runtime_len) as u64;
        let expected_str = user_base + 16; // 用户代码 1 字节补齐到 16
        let imm_offset = li_elf::PAYLOAD_OFFSET + align16(runtime_len) + 2;
        let value = u64::from_le_bytes(image.bytes[imm_offset..imm_offset + 8].try_into().unwrap());
        assert_eq!(value, expected_str);
    }
}
