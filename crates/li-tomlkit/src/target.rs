//! 目标注册表：加载并校验 `targets/*.toml`，统计各施工段登记与实现状态。

use crate::tomlmini;
use std::path::Path;

#[derive(Clone, Debug)]
pub struct TargetInfo {
    pub id: String,
    pub arch: String,
    pub family: String,
    pub pointer_width: i64,
    pub endian: String,
    pub object_format: String,
    pub abi: String,
    pub tier: String,
    pub implemented: bool,
    pub features: Vec<String>,
    pub link_static: bool,
    pub std_profile: String,
    pub packaging: String,
    pub signing: String,
    pub description: String,
    /// 目标操作系统（用于 #[cfg(target_os = "...")]）
    pub os: String,
}

pub const REQUIRED_KEYS: &[&str] = &[
    "id",
    "arch",
    "family",
    "pointer_width",
    "endian",
    "object_format",
    "abi",
    "tier",
    "implemented",
    "features",
    "link.static",
    "std_profile",
    "packaging",
    "signing",
    "description",
];

pub fn load_target(path: &Path) -> Result<TargetInfo, String> {
    let src = std::fs::read_to_string(path).map_err(|e| format!("读取目标文件失败 {}: {}", path.display(), e))?;
    let doc = tomlmini::parse(&src).map_err(|e| format!("{}: {}", path.display(), e))?;
    for k in REQUIRED_KEYS {
        if doc.get(k).is_none() {
            return Err(format!("{}: 缺少必填字段 `{}`", path.display(), k));
        }
    }
    let endian = doc.get_str("endian").unwrap_or_default();
    if endian != "little" && endian != "big" {
        return Err(format!("{}: endian 必须为 little 或 big", path.display()));
    }
    let tier = doc.get_str("tier").unwrap_or_default();
    if !matches!(tier.as_str(), "M1" | "M2" | "M3" | "M4") {
        return Err(format!("{}: tier 必须为 M1/M2/M3/M4", path.display()));
    }
    let pw = doc.get_int("pointer_width").unwrap_or(0);
    if pw != 8 && pw != 16 && pw != 32 && pw != 64 {
        return Err(format!("{}: pointer_width={} 非法", path.display(), pw));
    }
    Ok(TargetInfo {
        id: doc.get_str("id").unwrap_or_default(),
        arch: doc.get_str("arch").unwrap_or_default(),
        family: doc.get_str("family").unwrap_or_default(),
        pointer_width: pw,
        endian,
        object_format: doc.get_str("object_format").unwrap_or_default(),
        abi: doc.get_str("abi").unwrap_or_default(),
        tier,
        implemented: doc.get_bool("implemented").unwrap_or(false),
        features: doc.get_str_array("features"),
        link_static: doc.get_bool("link.static").unwrap_or(false),
        std_profile: doc.get_str("std_profile").unwrap_or_default(),
        packaging: doc.get_str("packaging").unwrap_or_default(),
        signing: doc.get_str("signing").unwrap_or_default(),
        description: doc.get_str("description").unwrap_or_default(),
        os: doc.get_str("os").unwrap_or_default(),
    })
}

/// 加载目录下全部目标描述文件（要求文件名 = <id>.toml，且 id 唯一）
pub fn load_targets(dir: &Path) -> Result<Vec<TargetInfo>, String> {
    let rd = std::fs::read_dir(dir).map_err(|e| format!("无法读取目标目录 {}: {}", dir.display(), e))?;
    let mut files: Vec<_> = rd
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.extension().map(|x| x == "toml").unwrap_or(false))
        .collect();
    files.sort();
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for f in files {
        let t = load_target(&f)?;
        if !seen.insert(t.id.clone()) {
            return Err(format!("目标 id 重复：{}", t.id));
        }
        let stem = f.file_stem().and_then(|s| s.to_str()).unwrap_or("");
        if stem != t.id {
            return Err(format!("{}: 文件名必须与 id `{}` 一致", f.display(), t.id));
        }
        out.push(t);
    }
    Ok(out)
}

pub fn describe(t: &TargetInfo) -> String {
    format!(
        "{:<36} {:<8} {:<14} {:<10} ptr={:<2} {} {}",
        t.id,
        t.tier,
        t.family,
        t.object_format,
        t.pointer_width,
        if t.implemented { "已实现" } else { "已登记" },
        t.arch
    )
}