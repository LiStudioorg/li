//! 极简 TOML 子集解析器：支撑 li.toml、targets/*.toml、audit/unsafe_registry.toml。
//! 支持：[section.sub] 表头、字符串（基础/字面量）、整数、浮点、布尔、字符串数组、内联表 `{ k = v }`、注释。

use std::collections::HashMap;

#[derive(Clone, Debug)]
pub enum TomlValue {
    Str(String),
    Int(i64),
    Float(f64),
    Bool(bool),
    Array(Vec<TomlValue>),
    Table(HashMap<String, TomlValue>),
}

impl TomlValue {
    pub fn as_str(&self) -> Option<&str> {
        match self {
            TomlValue::Str(s) => Some(s),
            _ => None,
        }
    }
    pub fn as_int(&self) -> Option<i64> {
        match self {
            TomlValue::Int(v) => Some(*v),
            _ => None,
        }
    }
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            TomlValue::Bool(b) => Some(*b),
            _ => None,
        }
    }
    pub fn as_array(&self) -> Option<&Vec<TomlValue>> {
        match self {
            TomlValue::Array(a) => Some(a),
            _ => None,
        }
    }
    pub fn as_table(&self) -> Option<&HashMap<String, TomlValue>> {
        match self {
            TomlValue::Table(t) => Some(t),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct TomlDoc {
    pub root: HashMap<String, TomlValue>,
}

impl TomlDoc {
    pub fn get(&self, path: &str) -> Option<&TomlValue> {
        let mut cur: &HashMap<String, TomlValue> = &self.root;
        let parts: Vec<&str> = path.split('.').filter(|s| !s.is_empty()).collect();
        for (i, p) in parts.iter().enumerate() {
            let v = cur.get(*p)?;
            if i + 1 == parts.len() {
                return Some(v);
            }
            cur = v.as_table()?;
        }
        None
    }
    pub fn get_str(&self, path: &str) -> Option<String> {
        self.get(path).and_then(|v| v.as_str()).map(|s| s.to_string())
    }
    pub fn get_int(&self, path: &str) -> Option<i64> {
        self.get(path).and_then(|v| v.as_int())
    }
    pub fn get_bool(&self, path: &str) -> Option<bool> {
        self.get(path).and_then(|v| v.as_bool())
    }
    pub fn get_table(&self, path: &str) -> Option<&HashMap<String, TomlValue>> {
        self.get(path).and_then(|v| v.as_table())
    }
    pub fn get_str_array(&self, path: &str) -> Vec<String> {
        self.get(path)
            .and_then(|v| v.as_array())
            .map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect())
            .unwrap_or_default()
    }
}

fn parse_key(s: &str) -> Result<String, String> {
    let s = s.trim();
    if s.starts_with('"') && s.ends_with('"') && s.len() >= 2 {
        Ok(s[1..s.len() - 1].to_string())
    } else if s.starts_with('\'') && s.ends_with('\'') && s.len() >= 2 {
        Ok(s[1..s.len() - 1].to_string())
    } else if s.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '-' || c == '/') && !s.is_empty() {
        Ok(s.to_string())
    } else {
        Err(format!("非法 TOML 键 `{}`", s))
    }
}

fn parse_value(s: &str) -> Result<TomlValue, String> {
    let s = s.trim();
    if s.is_empty() {
        return Err("TOML 值为空".into());
    }
    if s.starts_with('"') {
        if !s.ends_with('"') || s.len() < 2 {
            return Err(format!("字符串未闭合：{}", s));
        }
        let inner = &s[1..s.len() - 1];
        let mut out = String::new();
        let mut chars = inner.chars();
        while let Some(c) = chars.next() {
            if c == '\\' {
                match chars.next() {
                    Some('n') => out.push('\n'),
                    Some('t') => out.push('\t'),
                    Some('r') => out.push('\r'),
                    Some('"') => out.push('"'),
                    Some('\\') => out.push('\\'),
                    Some(o) => {
                        out.push('\\');
                        out.push(o);
                    }
                    None => return Err("字符串转义不完整".into()),
                }
            } else {
                out.push(c);
            }
        }
        return Ok(TomlValue::Str(out));
    }
    if s.starts_with('\'') {
        if !s.ends_with('\'') || s.len() < 2 {
            return Err(format!("字面量字符串未闭合：{}", s));
        }
        return Ok(TomlValue::Str(s[1..s.len() - 1].to_string()));
    }
    if s.starts_with('[') {
        if !s.ends_with(']') {
            return Err(format!("数组未闭合：{}", s));
        }
        let inner = s[1..s.len() - 1].trim();
        if inner.is_empty() {
            return Ok(TomlValue::Array(vec![]));
        }
        let items = split_top(inner, ',')?;
        let mut arr = Vec::new();
        for it in items {
            if it.trim().is_empty() {
                continue;
            }
            arr.push(parse_value(&it)?);
        }
        return Ok(TomlValue::Array(arr));
    }
    if s.starts_with('{') {
        if !s.ends_with('}') {
            return Err(format!("内联表未闭合：{}", s));
        }
        let inner = s[1..s.len() - 1].trim();
        let mut t = HashMap::new();
        if !inner.is_empty() {
            for pair in split_top(inner, ',')? {
                let pair = pair.trim();
                if pair.is_empty() {
                    continue;
                }
                let eq = pair.find('=').ok_or_else(|| format!("内联表项缺少 `=`：{}", pair))?;
                let k = parse_key(&pair[..eq])?;
                let v = parse_value(&pair[eq + 1..])?;
                t.insert(k, v);
            }
        }
        return Ok(TomlValue::Table(t));
    }
    match s {
        "true" => return Ok(TomlValue::Bool(true)),
        "false" => return Ok(TomlValue::Bool(false)),
        _ => {}
    }
    if let Ok(v) = s.replace('_', "").parse::<i64>() {
        return Ok(TomlValue::Int(v));
    }
    if let Ok(v) = s.replace('_', "").parse::<f64>() {
        return Ok(TomlValue::Float(v));
    }
    Err(format!("无法解析 TOML 值 `{}`", s))
}

/// 按顶层分隔符切分（忽略字符串与括号内部的分隔符）
fn split_top(s: &str, sep: char) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut depth = 0i32;
    let mut in_str: Option<char> = None;
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if let Some(q) = in_str {
            cur.push(c);
            if c == '\\' && q == '"' {
                if let Some(n) = chars.next() {
                    cur.push(n);
                }
            } else if c == q {
                in_str = None;
            }
            continue;
        }
        match c {
            '"' | '\'' => {
                in_str = Some(c);
                cur.push(c);
            }
            '[' | '{' => {
                depth += 1;
                cur.push(c);
            }
            ']' | '}' => {
                depth -= 1;
                cur.push(c);
            }
            c if c == sep && depth == 0 => {
                out.push(cur.trim().to_string());
                cur.clear();
            }
            _ => cur.push(c),
        }
    }
    out.push(cur.trim().to_string());
    Ok(out)
}

/// 去掉值后面的行内注释（字符串外的 `#`）
fn strip_comment(line: &str) -> &str {
    let mut in_str: Option<char> = None;
    let bytes_len = line.len();
    let mut byte_idx = 0usize;
    while byte_idx < bytes_len {
        let c = line[byte_idx..].chars().next().unwrap();
        let clen = c.len_utf8();
        if let Some(q) = in_str {
            if c == '\\' && q == '"' {
                byte_idx += clen;
                if byte_idx < bytes_len {
                    let n = line[byte_idx..].chars().next().unwrap();
                    byte_idx += n.len_utf8();
                }
                continue;
            }
            if c == q {
                in_str = None;
            }
            byte_idx += clen;
            continue;
        }
        match c {
            '"' | '\'' => {
                in_str = Some(c);
                byte_idx += clen;
            }
            '#' => return &line[..byte_idx],
            _ => byte_idx += clen,
        }
    }
    line
}

fn ensure_table<'a>(
    t: &'a mut HashMap<String, TomlValue>,
    path: &[String],
    line: usize,
) -> Result<&'a mut HashMap<String, TomlValue>, String> {
    if path.is_empty() {
        return Ok(t);
    }
    let head = &path[0];
    let entry = t.entry(head.clone()).or_insert_with(|| TomlValue::Table(HashMap::new()));
    match entry {
        TomlValue::Table(sub) => ensure_table(sub, &path[1..], line),
        _ => Err(format!("第 {} 行：`{}` 不是表", line, head)),
    }
}

pub fn parse(src: &str) -> Result<TomlDoc, String> {
    let mut root: HashMap<String, TomlValue> = HashMap::new();
    let mut cur_path: Vec<String> = Vec::new();
    for (ln, raw) in src.lines().enumerate() {
        let line = strip_comment(raw).trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            let inner = &line[1..line.len() - 1];
            if inner.starts_with('[') {
                return Err(format!("第 {} 行：暂不支持 [[数组表]]", ln + 1));
            }
            let mut path = Vec::new();
            for part in inner.split('.') {
                path.push(parse_key(part).map_err(|e| format!("第 {} 行：{}", ln + 1, e))?);
            }
            cur_path = path;
            ensure_table(&mut root, &cur_path, ln + 1)?;
            continue;
        }
        let eq = line.find('=').ok_or_else(|| format!("第 {} 行：缺少 `=`：{}", ln + 1, line))?;
        let key = parse_key(&line[..eq]).map_err(|e| format!("第 {} 行：{}", ln + 1, e))?;
        let val = parse_value(&line[eq + 1..]).map_err(|e| format!("第 {} 行：{}", ln + 1, e))?;
        let cur = ensure_table(&mut root, &cur_path, ln + 1)?;
        cur.insert(key, val);
    }
    Ok(TomlDoc { root })
}