//! 编译驱动：模块装载、依赖解析、构建、运行、测试、审计报告、增量缓存。 | EN: Compilation driver: module loading, dependency resolution, build, run, test, audit report, incremental cache.

use crate::ast;
use crate::lexer;
use crate::lir::CheckedProgram;
use crate::parser;
use crate::sema::{self, Diag, ModuleAst, Policy, SemaOptions};
use crate::tomlmini;
use crate::COMPILER_VERSION;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

// ============================ 哈希与 JSON 辅助 ============================ | EN: hash and JSON helpers

/// FNV-1a 64 位哈希（用于增量缓存键与构建标识） | EN: FNV-1a 64-bit hash (for incremental cache keys and build IDs)
pub fn fnv1a64(data: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for &b in data {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

pub fn json_escape(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

/// 生成编译期不安全使用报告（JSON） | EN: Generate compile-time unsafe usage report (JSON)
pub fn unsafe_report_json(p: &CheckedProgram, target: &str) -> String {
    let mut s = String::new();
    s.push_str("{\n");
    s.push_str(&format!("  \"compiler\": \"{}\",\n", COMPILER_VERSION));
    s.push_str(&format!("  \"target\": \"{}\",\n", json_escape(target)));
    s.push_str("  \"stage\": \"M1\",\n");
    s.push_str(&format!("  \"count\": {},\n", p.audits.len()));
    s.push_str("  \"blocks\": [\n");
    for (i, a) in p.audits.iter().enumerate() {
        s.push_str("    {");
        s.push_str(&format!("\"file\": \"{}\", ", json_escape(&a.file)));
        s.push_str(&format!("\"module\": \"{}\", ", json_escape(&a.module)));
        s.push_str(&format!("\"function\": \"{}\", ", json_escape(&a.func)));
        s.push_str(&format!("\"line\": {}, ", a.line));
        s.push_str(&format!("\"id\": \"{}\", ", json_escape(&a.id)));
        s.push_str(&format!("\"reason\": \"{}\", ", json_escape(&a.reason)));
        s.push_str(&format!("\"invariant\": \"{}\", ", json_escape(&a.invariant)));
        s.push_str("\"operations\": [");
        for (j, op) in a.operations.iter().enumerate() {
            if j > 0 {
                s.push_str(", ");
            }
            s.push_str(&format!("\"{}\"", json_escape(op)));
        }
        s.push_str("]}");
        if i + 1 < p.audits.len() {
            s.push(',');
        }
        s.push('\n');
    }
    s.push_str("  ]\n}\n");
    s
}

// ============================ 注册表 ============================ | EN: registry

/// 读取 audit/unsafe_registry.toml 中状态为 approved 的公开不安全函数 | EN: Read public unsafe functions marked approved in audit/unsafe_registry.toml
pub fn load_registry(root: &Path) -> HashSet<String> {
    let mut set = HashSet::new();
    let p = root.join("audit").join("unsafe_registry.toml");
    if let Ok(src) = std::fs::read_to_string(&p) {
        if let Ok(doc) = tomlmini::parse(&src) {
            if let Some(t) = doc.get_table("entries") {
                for (k, v) in t {
                    if v.as_str() == Some("approved") {
                        set.insert(k.clone());
                    }
                }
            }
        }
    }
    set
}

// ============================ 模块装载 ============================ | EN: module loading

#[derive(Clone, Debug)]
pub struct PackageMeta {
    pub name: String,
    pub kind: String, // "lib" | "bin"
    pub module_path: Vec<String>,
    pub root_dir: PathBuf,
    pub deps: Vec<(String, String)>, // (分类, 库名) | EN: (category, library name)
}

fn rel_display(path: &Path, root: &Path) -> String {
    path.strip_prefix(root).unwrap_or(path).to_string_lossy().replace('\\', "/")
}

fn parse_file(path: &Path, root: &Path) -> Result<ast::Program, String> {
    let src = std::fs::read_to_string(path).map_err(|e| format!("无法读取源文件 {}: {}", path.display(), e))?;
    let toks = lexer::tokenize(&src).map_err(|e| format!("{}: {}", rel_display(path, root), e))?;
    parser::parse(toks).map_err(|e| format!("{}: {}", rel_display(path, root), e))
}

/// 递归加载一个模块文件及其 `mod xxx;` 子模块 | EN: Recursively load a module file and its `mod xxx;` submodules
fn load_module_file(
    file: &Path,
    mod_path: Vec<String>,
    root_mod: Vec<String>,
    root: &Path,
    modules: &mut Vec<ModuleAst>,
) -> Result<String, String> {
    let prog = parse_file(file, root)?;
    let mut children: Vec<String> = Vec::new();
    for item in &prog.items {
        if let ast::Item::Mod(m) = item {
            children.push(m.name.clone());
        }
    }
    let mut has_use = false;
    for item in &prog.items {
        if let ast::Item::Use(u) = item {
            has_use = true;
            if u.path.len() != 2 {
                return Err(format!(
                    "{}:{}: use 路径 `{}` 非法（需要 `use 分类::库名;`）",
                    rel_display(file, root),
                    u.line,
                    u.path.join("::")
                ));
            }
        }
    }
    let _ = has_use;
    modules.push(ModuleAst {
        path: mod_path.clone(),
        root: root_mod.clone(),
        file: rel_display(file, root),
        ast: prog,
    });
    for cname in children {
        let dir = file.parent().unwrap_or(Path::new("."));
        let child_file = dir.join(format!("{}.li", cname));
        if !child_file.exists() {
            return Err(format!(
                "{}: 找不到子模块文件 `{}`（由 `mod {};` 声明）",
                rel_display(file, root),
                child_file.display(),
                cname
            ));
        }
        let mut cp = mod_path.clone();
        cp.push(cname);
        load_module_file(&child_file, cp, root_mod.clone(), root, modules)?;
    }
    Ok(String::new())
}

/// 从 libs/<cat>/<name> 加载库包及其依赖（依赖先入列） | EN: Load library package from libs/<cat>/<name> and its dependencies (dependencies first)
pub fn load_lib(
    root: &Path,
    cat: &str,
    name: &str,
    loaded: &mut HashSet<String>,
    modules: &mut Vec<ModuleAst>,
) -> Result<(), String> {
    let key = format!("{}/{}", cat, name);
    if loaded.contains(&key) {
        return Ok(());
    }
    loaded.insert(key.clone());
    let dir = root.join("libs").join(cat).join(name);
    let toml_path = dir.join("li.toml");
    if !toml_path.exists() {
        return Err(format!("找不到官方库 {}（缺少 {}）", key, toml_path.display()));
    }
    let src = std::fs::read_to_string(&toml_path).map_err(|e| e.to_string())?;
    let doc = tomlmini::parse(&src).map_err(|e| format!("{}: {}", toml_path.display(), e))?;
    if let Some(deps) = doc.get_table("deps") {
        let mut dep_keys: Vec<&String> = deps.keys().collect();
        dep_keys.sort();
        for dk in dep_keys {
            let parts: Vec<&str> = dk.split('/').collect();
            if parts.len() != 2 {
                return Err(format!("{}: dep `{}` 必须为 `分类/库名` 形式", toml_path.display(), dk));
            }
            load_lib(root, parts[0], parts[1], loaded, modules)?;
        }
    }
    let mod_li = dir.join("src").join("mod.li");
    if !mod_li.exists() {
        return Err(format!("官方库 {} 缺少 src/mod.li", key));
    }
    let mod_path = vec![cat.to_string(), name.to_string()];
    load_module_file(&mod_li, mod_path.clone(), mod_path, root, modules)?;
    Ok(())
}

/// 加载包目录（含 li.toml） | EN: Load a package directory (containing li.toml)
pub fn load_package(pkg_dir: &Path, root: &Path) -> Result<(PackageMeta, Vec<ModuleAst>), String> {
    let toml_path = pkg_dir.join("li.toml");
    let src = std::fs::read_to_string(&toml_path).map_err(|e| format!("无法读取 {}: {}", toml_path.display(), e))?;
    let doc = tomlmini::parse(&src).map_err(|e| format!("{}: {}", toml_path.display(), e))?;
    let name = doc.get_str("package.name").ok_or_else(|| format!("{}: 缺少 [package].name", toml_path.display()))?;
    let kind = doc.get_str("package.kind").unwrap_or_else(|| "lib".into());
    let mut deps = Vec::new();
    if let Some(t) = doc.get_table("deps") {
        let mut ks: Vec<&String> = t.keys().collect();
        ks.sort();
        for k in ks {
            let parts: Vec<&str> = k.split('/').collect();
            if parts.len() == 2 {
                deps.push((parts[0].to_string(), parts[1].to_string()));
            }
        }
    }
    let abs_pkg = pkg_dir.canonicalize().unwrap_or_else(|_| pkg_dir.to_path_buf());
    let abs_libs = root.join("libs").canonicalize().unwrap_or_else(|_| root.join("libs"));
    let module_path = if let Ok(rel) = abs_pkg.strip_prefix(&abs_libs) {
        let comps: Vec<String> = rel
            .components()
            .filter_map(|c| c.as_os_str().to_str().map(|s| s.to_string()))
            .collect();
        comps
    } else if kind == "bin" {
        vec!["main".to_string()]
    } else {
        vec![name.clone()]
    };
    let mut loaded = HashSet::new();
    let mut modules = Vec::new();
    for (c, n) in &deps {
        if kind == "lib" && module_path.len() >= 2 && c == &module_path[0] && n == &module_path[1] {
            continue;
        }
        load_lib(root, c, n, &mut loaded, &mut modules)?;
    }
    if kind == "lib" {
        let mod_li = pkg_dir.join("src").join("mod.li");
        if !mod_li.exists() {
            return Err(format!("库 {} 缺少 src/mod.li", name));
        }
        load_module_file(&mod_li, module_path.clone(), module_path.clone(), root, &mut modules)?;
    } else {
        let main_li = pkg_dir.join("src").join("main.li");
        if !main_li.exists() {
            return Err(format!("可执行包 {} 缺少 src/main.li", name));
        }
        load_module_file(&main_li, vec!["main".to_string()], vec!["main".to_string()], root, &mut modules)?;
    }
    Ok((
        PackageMeta { name, kind, module_path, root_dir: pkg_dir.to_path_buf(), deps },
        modules,
    ))
}

/// 从源码中扫描 `use 分类::库名;` 自动加载官方库（用于独立文件 / examples） | EN: Scan source for `use category::library;` to auto-load official libraries (for standalone files / examples)
fn auto_load_uses(file: &Path, root: &Path, loaded: &mut HashSet<String>, modules: &mut Vec<ModuleAst>) -> Result<(), String> {
    let prog = parse_file(file, root)?;
    for item in &prog.items {
        if let ast::Item::Use(u) = item {
            if u.path.len() == 2 {
                let key = format!("{}/{}", u.path[0], u.path[1]);
                if !loaded.contains(&key) {
                    load_lib(root, &u.path[0], &u.path[1], loaded, modules)?;
                }
            }
        }
    }
    Ok(())
}

/// 加载独立源文件（examples / tests/e2e）为二进制或测试模块 | EN: Load a standalone source file (examples / tests/e2e) as a binary or test module
pub fn load_standalone(file: &Path, root: &Path, test_build: bool) -> Result<Vec<ModuleAst>, String> {
    let abs = file.canonicalize().unwrap_or_else(|_| file.to_path_buf());
    let mut loaded = HashSet::new();
    let mut modules = Vec::new();
    auto_load_uses(&abs, root, &mut loaded, &mut modules)?;
    let path = vec!["main".to_string()];
    load_module_file(&abs, path.clone(), path, root, &mut modules)?;
    let _ = test_build;
    Ok(modules)
}

/// 为库包生成测试用例：包源码 + tests/*.li（每个测试文件一个独立模块） | EN: Generate test cases for library packages: package source + tests/*.li (each test file is an independent module)
pub fn package_test_cases(pkg_dir: &Path, root: &Path) -> Result<Vec<(String, Vec<ModuleAst>)>, String> {
    let (meta, lib_modules) = load_package(pkg_dir, root)?;
    let tests_dir = pkg_dir.join("tests");
    let mut out = Vec::new();
    if !tests_dir.exists() {
        return Ok(out);
    }
    let mut files: Vec<PathBuf> = std::fs::read_dir(&tests_dir)
        .map_err(|e| e.to_string())?
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.extension().map(|x| x == "li").unwrap_or(false))
        .collect();
    files.sort();
    for (i, tf) in files.iter().enumerate() {
        let mut modules = lib_modules.clone();
        let mut tpath = meta.module_path.clone();
        tpath.push("__tests__".into());
        tpath.push(format!("t{}", i));
        let prog = parse_file(tf, root)?;
        modules.push(ModuleAst {
            path: tpath,
            root: meta.module_path.clone(),
            file: rel_display(tf, root),
            ast: prog,
        });
        out.push((rel_display(tf, root), modules));
    }
    Ok(out)
}

/// 收集指定路径下的全部测试用例 | EN: Collect all test cases under the given path
pub fn collect_tests(path: Option<&Path>, root: &Path) -> Result<Vec<(String, Vec<ModuleAst>)>, String> {
    let mut out = Vec::new();
    match path {
        None => {
            let libs = root.join("libs");
            let mut pkgs: Vec<PathBuf> = Vec::new();
            if libs.exists() {
                for cat in sorted_entries(&libs) {
                    if cat.is_dir() {
                        for lib in sorted_entries(&cat) {
                            if lib.is_dir() && lib.join("li.toml").exists() {
                                pkgs.push(lib);
                            }
                        }
                    }
                }
            }
            for pkg in pkgs {
                out.extend(package_test_cases(&pkg, root)?);
            }
            let tdir = root.join("tests");
            if tdir.exists() {
                let mut files = Vec::new();
                walk_li_files(&tdir, &mut files);
                for f in files {
                    let mods = load_standalone(&f, root, true)?;
                    out.push((rel_display(&f, root), mods));
                }
            }
        }
        Some(p) => {
            let p = if p.is_absolute() { p.to_path_buf() } else { root.join(p) };
            if p.is_dir() {
                if p.join("li.toml").exists() {
                    out.extend(package_test_cases(&p, root)?);
                } else {
                    let mut files = Vec::new();
                    walk_li_files(&p, &mut files);
                    for f in files {
                        let mods = load_standalone(&f, root, true)?;
                        out.push((rel_display(&f, root), mods));
                    }
                }
            } else if p.is_file() {
                let mods = load_standalone(&p, root, true)?;
                out.push((rel_display(&p, root), mods));
            } else {
                return Err(format!("测试路径不存在：{}", p.display()));
            }
        }
    }
    Ok(out)
}

fn sorted_entries(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|rd| rd.filter_map(|e| e.ok()).map(|e| e.path()).collect())
        .unwrap_or_default();
    v.sort();
    v
}

fn walk_li_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for p in sorted_entries(dir) {
        if p.is_dir() {
            let name = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
            // 跳过构建目录与非 #[test] 测试目录： | EN: Skip build directories and non-#[test] test directories:
            //   negative（负例，由脚本断言编译失败）、e2e（独立程序，由脚本用 li run/build 运行）、 | EN: negative (negative cases where scripts assert compilation fails), e2e (standalone programs run by scripts via li run/build),
            //   differential（差分脚本，非 li 测试）。 | EN: differential (differential scripts, not li tests).
            if name.starts_with('.')
                || name == "target"
                || name == "build"
                || name == "negative"
                || name == "e2e"
                || name == "differential"
            {
                continue;
            }
            if p.join("li.toml").exists() {
                continue;
            }
            walk_li_files(&p, out);
        } else if p.extension().map(|x| x == "li").unwrap_or(false) {
            out.push(p);
        }
    }
}

// ============================ 编译（原生后端 + 增量缓存） ============================ | EN: compilation (native path + incremental cache)

pub struct BuildCtx {
    pub root: PathBuf,
    pub policy: Policy,
    pub test_build: bool,
    pub lib_mode: bool,
    pub target: String,
    pub verbose: bool,
    pub cache_dir: PathBuf,
    pub implicit_alias: Option<(String, Vec<String>)>,
    pub feature_list: Vec<String>,
    pub target_os: String,
    pub target_arch: String,
    /// 优化等级：0 = 关闭；1 = LIR 优化器 v1（默认，M2） | EN: Optimization level: 0 = off; 1 = LIR optimizer v1 (default, M2)
    pub opt_level: u8,
}

#[derive(Default, Clone, Copy, Debug)]
pub struct CacheStats {
    pub hits: usize,
    pub misses: usize,
}

pub struct Compiled {
    pub checked: CheckedProgram,
    pub cache: CacheStats,
    pub audit_json: String,
}

/// 语义分析 + LIR 优化（原生后端直接消费 CheckedProgram）。 | EN: Semantic analysis + LIR optimization (native backends consume CheckedProgram directly).
pub fn compile_front(modules: Vec<ModuleAst>, ctx: &BuildCtx) -> Result<Compiled, Vec<String>> {
    let registry = load_registry(&ctx.root);
    let opts = SemaOptions {
        policy: ctx.policy,
        target_os: ctx.target_os.clone(),
        target_arch: ctx.target_arch.clone(),
        features: ctx.feature_list.clone(),
        test_build: ctx.test_build,
        lib_mode: ctx.lib_mode,
        unsafe_registry: registry,
        implicit_alias: ctx.implicit_alias.clone(),
    };
    let mut checked = sema::check(modules, &opts).map_err(|ds: Vec<Diag>| ds.iter().map(|d| format!("编译错误 {}", d)).collect::<Vec<_>>())?;
    // M2：LIR 优化器 v1（可在 build 时用 -O0 关闭） | EN: M2: LIR optimizer v1 (can be disabled at build time with -O0)
    if ctx.opt_level > 0 {
        let ostats = crate::optimizer::optimize_program(&mut checked);
        if ctx.verbose && ostats.total() > 0 {
            eprintln!(
                "[优化] -O{}：常量折叠 {}，代数化简 {}，跳转简化 {}，不可达删除 {}，死代码消除 {}（共 {} 处）",
                ctx.opt_level,
                ostats.folded,
                ostats.simplified,
                ostats.jumps_removed,
                ostats.unreachable_removed,
                ostats.dead_removed,
                ostats.total()
            );
        }
    }

    let audit_json = unsafe_report_json(&checked, &ctx.target);
    Ok(Compiled { checked, cache: CacheStats::default(), audit_json })
}

pub fn default_cache_dir(root: &Path) -> PathBuf {
    root.join(".li-cache").join("fn")
}

// ============================ 命令实现 ============================ | EN: command implementations

fn parse_policy(s: &str) -> Result<Policy, String> {
    Policy::parse(s).ok_or_else(|| format!("无效策略 `{}`（可选 forbid / warn / allow）", s))
}

fn make_ctx(root: &Path, policy: Policy, target: &str, verbose: bool, alias: Option<(String, Vec<String>)>) -> BuildCtx {
    BuildCtx {
        root: root.to_path_buf(),
        policy,
        test_build: false,
        lib_mode: false,
        target: target.to_string(),
        verbose,
        cache_dir: default_cache_dir(root),
        implicit_alias: alias,
        feature_list: vec![],
        target_os: match target {
            "aarch64-apple-darwin" => "darwin".into(),
            "x86_64-unknown-linux-gnu" => "linux".into(),
            _ => "unknown".into(),
        },
        target_arch: match target {
            "aarch64-apple-darwin" => "aarch64".into(),
            "x86_64-unknown-linux-gnu" => "x86_64".into(),
            _ => "unknown".into(),
        },
        opt_level: 1,
    }
}

/// li build <path> ...
pub fn cmd_build(args: &[String], root: &Path) -> i32 {
    let mut input: Option<String> = None;
    let mut target = "x86_64-unknown-linux-gnu".to_string();
    let mut out: Option<String> = None;
    let mut policy = Policy::Allow;
    let mut report: Option<String> = None;
    let mut emit_asm = false;
    let mut verbose = false;
    let mut opt_level: u8 = 1;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-O0" => opt_level = 0,
            "-O1" => opt_level = 1,
            "--target" => {
                i += 1;
                if i < args.len() {
                    target = args[i].clone();
                }
            }
            "-o" | "--out" => {
                i += 1;
                if i < args.len() {
                    out = Some(args[i].clone());
                }
            }
            "--policy" => {
                i += 1;
                if i < args.len() {
                    policy = match parse_policy(&args[i]) {
                        Ok(p) => p,
                        Err(e) => {
                            eprintln!("{}", e);
                            return 2;
                        }
                    };
                }
            }
            "--unsafe-report" => {
                i += 1;
                if i < args.len() {
                    report = Some(args[i].clone());
                }
            }
            "--emit-asm" => emit_asm = true,
            "-v" | "--verbose" => verbose = true,
            s if !s.starts_with('-') && input.is_none() => input = Some(s.to_string()),
            other => {
                eprintln!("未知参数：{}", other);
                return 2;
            }
        }
        i += 1;
    }
    let Some(input_s) = input else {
        eprintln!("用法：li build <源文件或包目录> [--target x86_64-unknown-linux-gnu|aarch64-apple-darwin] [-O0|-O1] [-o 输出] [--policy forbid|warn|allow] [--unsafe-report 报告.json] [--emit-asm]");
        return 2;
    };
    let path = if Path::new(&input_s).is_absolute() { PathBuf::from(&input_s) } else { root.join(&input_s) };
    if !path.exists() {
        eprintln!("找不到输入路径：{}", path.display());
        return 2;
    }
    let abs = path.canonicalize().unwrap_or(path.clone());
    let is_pkg = abs.is_dir() && abs.join("li.toml").exists();

    if is_pkg {
        let toml_src = std::fs::read_to_string(abs.join("li.toml")).unwrap_or_default();
        let kind = tomlmini::parse(&toml_src).ok().and_then(|d| d.get_str("package.kind")).unwrap_or_else(|| "lib".into());
        if kind == "lib" {
            let (meta, modules) = match load_package(&abs, root) {
                Ok(x) => x,
                Err(e) => {
                    eprintln!("{}", e);
                    return 1;
                }
            };
            let mut ctx = make_ctx(root, policy, "x86_64-unknown-linux-gnu", verbose, meta.module_path.last().map(|n| (n.clone(), meta.module_path.clone())));
            ctx.lib_mode = true;
            ctx.opt_level = opt_level;
            match compile_front(modules, &ctx) {
                Ok(c) => {
                    if let Some(rp) = report {
                        let _ = std::fs::write(&rp, &c.audit_json);
                    }
                    println!(
                        "库包 `{}` 编译检查通过：{} 个函数，{} 处不安全块（缓存命中 {}，未命中 {}）",
                        meta.name,
                        c.checked.funcs.len(),
                        c.checked.audits.len(),
                        c.cache.hits,
                        c.cache.misses
                    );
                    for w in &c.checked.warnings {
                        eprintln!("{}", w);
                    }
                    return 0;
                }
                Err(es) => {
                    for e in es {
                        eprintln!("{}", e);
                    }
                    return 1;
                }
            }
        }
        let (meta, modules) = match load_package(&abs, root) {
            Ok(x) => x,
            Err(e) => {
                eprintln!("{}", e);
                return 1;
            }
        };
        let mut ctx = make_ctx(root, policy, &target, verbose, None);
        ctx.opt_level = opt_level;
        return build_from_modules(modules, &ctx, &meta.name, out.as_deref(), report.as_deref(), emit_asm);
    }

    let out_name = abs.file_stem().and_then(|s| s.to_str()).unwrap_or("out").to_string();
    let mut ctx = make_ctx(root, policy, &target, verbose, None);
    ctx.opt_level = opt_level;
    let modules = match load_standalone(&abs, root, false) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("{}", e);
            return 1;
        }
    };
    build_from_modules(modules, &ctx, &out_name, out.as_deref(), report.as_deref(), emit_asm)
}

/// 按前端编译结果选择后端并产出文件 | EN: Select backend from front-end compile result and produce files
pub fn build_from_modules(
    modules: Vec<ModuleAst>,
    ctx: &BuildCtx,
    name: &str,
    out: Option<&str>,
    report: Option<&str>,
    emit_asm: bool,
) -> i32 {
    let compiled = match compile_front(modules, ctx) {
        Ok(c) => c,
        Err(es) => {
            for e in es {
                eprintln!("{}", e);
            }
            return 1;
        }
    };
    for w in &compiled.checked.warnings {
        eprintln!("{}", w);
    }
    if let Some(rp) = report {
        let p = if Path::new(rp).is_absolute() { PathBuf::from(rp) } else { ctx.root.join(rp) };
        if let Some(parent) = p.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Err(e) = std::fs::write(&p, &compiled.audit_json) {
            eprintln!("写入不安全报告失败：{}", e);
            return 1;
        }
    }
    if ctx.verbose {
        eprintln!(
            "[li] 前端完成：{} 个函数，{} 个结构体，缓存命中 {}，未命中 {}",
            compiled.checked.funcs.len(),
            compiled.checked.structs.len(),
            compiled.cache.hits,
            compiled.cache.misses
        );
    }
    match ctx.target.as_str() {
        "aarch64-apple-darwin" => {
            let (asm_text, obj_bytes) = match crate::aarch64::compile_program(&compiled.checked) {
                Ok(x) => x,
                Err(e) => {
                    eprintln!("原生后端错误：{}", e);
                    return 1;
                }
            };
            let entry_sym = match &compiled.checked.entry {
                Some(s) => s.clone(),
                None => {
                    eprintln!("原生后端错误：缺少入口函数");
                    return 1;
                }
            };
            let _ = &entry_sym;
            let exe = match crate::macho_link::link_executable(&[obj_bytes.clone()], "__li_entry") {
                Ok(x) => x,
                Err(e) => {
                    eprintln!("Mach-O 链接错误：{}", e);
                    return 1;
                }
            };
            if let Err(e) = crate::macho_link::validate_macho_executable(&exe) {
                eprintln!("Mach-O 结构校验失败：{}", e);
                return 1;
            }
            let out_path = match out {
                Some(o) => {
                    if Path::new(o).is_absolute() {
                        PathBuf::from(o)
                    } else {
                        ctx.root.join(o)
                    }
                }
                None => ctx.root.join("build").join(name),
            };
            let obj_path = out_path.with_extension("o");
            let asm_path = out_path.with_extension("s");
            if let Some(parent) = out_path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            if let Err(e) = std::fs::write(&obj_path, &obj_bytes) {
                eprintln!("写入对象文件失败：{}", e);
                return 1;
            }
            if emit_asm {
                let _ = std::fs::write(&asm_path, &asm_text);
            }
            if let Err(e) = std::fs::write(&out_path, &exe) {
                eprintln!("写入可执行文件失败：{}", e);
                return 1;
            }
            println!(
                "构建成功 [aarch64-apple-darwin]：{}（Mach-O 可执行 {} 字节，对象 {} 字节）",
                rel_display(&out_path, &ctx.root),
                exe.len(),
                obj_bytes.len()
            );
            0
        }
        "x86_64-unknown-linux-gnu" => {
            // ---- M2：x86-64 原生后端（静态 ELF64，无 libc）---- | EN: M2: x86-64 native backend (static ELF64, no libc)
            let (asm_text, obj_bytes) = match crate::x86_64::compile_program(&compiled.checked) {
                Ok(x) => x,
                Err(e) => {
                    eprintln!("原生后端错误：{}", e);
                    return 1;
                }
            };
            let exe = match crate::elf_link::link_executable(&[obj_bytes.clone()], "__li_entry") {
                Ok(x) => x,
                Err(e) => {
                    eprintln!("{}", e);
                    return 1;
                }
            };
            if let Err(e) = crate::elf_link::validate_elf_executable(&exe) {
                eprintln!("{}", e);
                return 1;
            }
            let out_path = match out {
                Some(o) => {
                    if Path::new(o).is_absolute() {
                        PathBuf::from(o)
                    } else {
                        ctx.root.join(o)
                    }
                }
                None => ctx.root.join("build").join(name),
            };
            let obj_path = out_path.with_extension("o");
            let asm_path = out_path.with_extension("s");
            if let Some(parent) = out_path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            if let Err(e) = std::fs::write(&obj_path, &obj_bytes) {
                eprintln!("写入对象文件失败：{}", e);
                return 1;
            }
            if emit_asm {
                let _ = std::fs::write(&asm_path, &asm_text);
            }
            if let Err(e) = std::fs::write(&out_path, &exe) {
                eprintln!("写入可执行文件失败：{}", e);
                return 1;
            }
            // 赋予可执行权限（0o755） | EN: Set executable permission (0o755)
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(&out_path, std::fs::Permissions::from_mode(0o755));
            }
            if ctx.verbose {
                eprintln!("[x86-64] 注入符号 __li_entry → {}；重定位已由自研 ELF 链接器全部解析", compiled.checked.entry.as_deref().unwrap_or("?"));
            }
            println!(
                "构建成功 [x86_64-unknown-linux-gnu]：{}（ELF64 可执行 {} 字节，对象 {} 字节）",
                rel_display(&out_path, &ctx.root),
                exe.len(),
                obj_bytes.len()
            );
            0
        }
        other => {
            eprintln!("目标 `{}` 已登记但 M2 尚未实现后端（见 targets/{}.toml）", other, other);
            1
        }
    }
}

/// li run <file.li>：直接编译为 x86-64 原生 ELF64 临时可执行文件并在独立子进程中运行。 | EN: li run <file.li>: compile directly to a native x86-64 ELF64 temporary executable and run it in a separate process.
pub fn cmd_run(args: &[String], root: &Path) -> i32 {
    let mut input: Option<String> = None;
    let mut policy = Policy::Allow;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--policy" => {
                i += 1;
                if i < args.len() {
                    policy = match parse_policy(&args[i]) {
                        Ok(p) => p,
                        Err(e) => {
                            eprintln!("{}", e);
                            return 2;
                        }
                    };
                }
            }
            s if !s.starts_with('-') && input.is_none() => input = Some(s.to_string()),
            other => {
                eprintln!("未知参数：{}", other);
                return 2;
            }
        }
        i += 1;
    }
    let Some(input_s) = input else {
        eprintln!("用法：li run <源文件.li> [--policy X]");
        return 2;
    };
    let path = if Path::new(&input_s).is_absolute() { PathBuf::from(&input_s) } else { root.join(&input_s) };
    let abs = match path.canonicalize() {
        Ok(p) => p,
        Err(_) => {
            eprintln!("找不到源文件：{}", path.display());
            return 2;
        }
    };
    let modules = match load_standalone(&abs, root, false) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("{}", e);
            return 1;
        }
    };
    let ctx = make_ctx(root, policy, "x86_64-unknown-linux-gnu", false, None);
    let compiled = match compile_front(modules, &ctx) {
        Ok(c) => c,
        Err(es) => {
            for e in es {
                eprintln!("{}", e);
            }
            return 1;
        }
    };
    for w in &compiled.checked.warnings {
        eprintln!("{}", w);
    }
    let (_asm, obj) = match crate::x86_64::compile_program(&compiled.checked) {
        Ok(x) => x,
        Err(e) => {
            eprintln!("原生后端错误：{}", e);
            return 1;
        }
    };
    let exe = match crate::elf_link::link_executable(&[obj], "__li_entry") {
        Ok(x) => x,
        Err(e) => {
            eprintln!("ELF 链接错误：{}", e);
            return 1;
        }
    };
    if let Err(e) = crate::elf_link::validate_elf_executable(&exe) {
        eprintln!("ELF 结构校验失败：{}", e);
        return 1;
    }
    let tmp_dir = root.join("build").join(".run");
    let _ = std::fs::create_dir_all(&tmp_dir);
    let stem = abs.file_stem().and_then(|s| s.to_str()).unwrap_or("program");
    let exe_path = tmp_dir.join(format!("{}_x86_64", stem));
    if let Err(e) = std::fs::write(&exe_path, &exe) {
        eprintln!("写入原生可执行文件失败：{}", e);
        return 1;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Err(e) = std::fs::set_permissions(&exe_path, std::fs::Permissions::from_mode(0o755)) {
            eprintln!("设置可执行权限失败：{}", e);
            return 1;
        }
    }
    match Command::new(&exe_path).status() {
        Ok(st) => st.code().unwrap_or(1),
        Err(e) => {
            eprintln!("启动原生可执行文件失败：{}", e);
            1
        }
    }
}

/// li test [path]：每个用例完整编译 → 链接 → 启动独立进程 → 运行 → 退出 | EN: li test [path]: compile -> link -> launch a separate process -> run -> exit for each case
pub fn cmd_test(path: Option<&str>, root: &Path, verbose: bool, json_out: Option<&str>) -> i32 {
    let t0 = Instant::now();
    let p_opt = path.map(PathBuf::from);
    let cases = match collect_tests(p_opt.as_deref(), root) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("收集测试失败：{}", e);
            return 2;
        }
    };
    if cases.is_empty() {
        eprintln!("没有找到任何测试");
        return 2;
    }
    let tmp_dir = root.join("build").join(".test");
    let _ = std::fs::create_dir_all(&tmp_dir);
    let mut total_files = 0usize;
    let mut passed_files = 0usize;
    let mut total_tests = 0usize;
    let mut passed_tests = 0usize;
    let mut total_cache_hits = 0usize;
    let mut total_cache_misses = 0usize;
    let mut json_rows: Vec<String> = Vec::new();
    let mut failed_names: Vec<String> = Vec::new();

    for (idx, (name, modules)) in cases.iter().enumerate() {
        total_files += 1;
        let (target_os, target_arch, alias) = infer_alias(modules);
        let mut ctx = make_ctx(root, Policy::Allow, "x86_64-unknown-linux-gnu", verbose, alias);
        ctx.test_build = true;
        ctx.target_os = target_os;
        ctx.target_arch = target_arch;
        let compiled = match compile_front(modules.clone(), &ctx) {
            Ok(c) => c,
            Err(es) => {
                println!("[失败] {}（编译错误）", name);
                for e in es {
                    println!("    {}", e);
                }
                failed_names.push(name.clone());
                json_rows.push(format!(
                    "    {{\"name\": \"{}\", \"status\": \"compile_error\", \"tests\": 0, \"passed\": 0}}",
                    json_escape(name)
                ));
                continue;
            }
        };
        total_cache_hits += compiled.cache.hits;
        total_cache_misses += compiled.cache.misses;
        let n_tests = compiled.checked.tests.len();
        let (_asm, obj) = match crate::x86_64::compile_program(&compiled.checked) {
            Ok(x) => x,
            Err(e) => {
                println!("[失败] {}（原生后端错误：{}）", name, e);
                failed_names.push(name.clone());
                json_rows.push(format!(
                    "    {{\"name\": \"{}\", \"status\": \"codegen_error\", \"tests\": {}, \"passed\": 0}}",
                    json_escape(name), n_tests
                ));
                continue;
            }
        };
        let exe_bytes = match crate::elf_link::link_executable(&[obj], "__li_entry") {
            Ok(x) => x,
            Err(e) => {
                println!("[失败] {}（ELF 链接错误：{}）", name, e);
                failed_names.push(name.clone());
                continue;
            }
        };
        if let Err(e) = crate::elf_link::validate_elf_executable(&exe_bytes) {
            println!("[失败] {}（ELF 校验失败：{}）", name, e);
            failed_names.push(name.clone());
            continue;
        }
        let bin_path = tmp_dir.join(format!("case_{}_x86_64", idx));
        if let Err(e) = std::fs::write(&bin_path, &exe_bytes) {
            println!("[失败] {}（写入原生可执行文件失败：{}）", name, e);
            failed_names.push(name.clone());
            continue;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&bin_path, std::fs::Permissions::from_mode(0o755));
        }
        let output = Command::new(&bin_path).output();
        let (code, stdout, stderr) = match output {
            Ok(o) => (
                o.status.code().unwrap_or(1),
                String::from_utf8_lossy(&o.stdout).to_string(),
                String::from_utf8_lossy(&o.stderr).to_string(),
            ),
            Err(e) => {
                println!("[失败] {}（启动子进程失败：{}）", name, e);
                failed_names.push(name.clone());
                continue;
            }
        };
        let passed_in_file = stdout.matches("... 通过").count();
        total_tests += n_tests.max(passed_in_file);
        passed_tests += passed_in_file;
        let ok = code == 0 && passed_in_file == n_tests && n_tests > 0;
        if ok {
            passed_files += 1;
            println!("[通过] {}（{} 个测试）", name, passed_in_file);
            if verbose {
                for line in stdout.lines() {
                    println!("    {}", line);
                }
            }
        } else {
            failed_names.push(name.clone());
            println!("[失败] {}（退出码 {}，通过 {}/{}）", name, code, passed_in_file, n_tests);
            for line in stdout.lines() {
                println!("    {}", line);
            }
            if !stderr.trim().is_empty() {
                for line in stderr.lines() {
                    println!("    stderr: {}", line);
                }
            }
        }
        json_rows.push(format!(
            "    {{\"name\": \"{}\", \"status\": \"{}\", \"tests\": {}, \"passed\": {}, \"exit_code\": {}}}",
            json_escape(name),
            if ok { "passed" } else { "failed" },
            n_tests,
            passed_in_file,
            code
        ));
        let _ = std::fs::remove_file(&bin_path);
    }
    let elapsed = t0.elapsed().as_secs_f64();
    println!(
        "\n测试汇总：文件 {}/{} 通过，测试函数 {}/{} 通过，失败 {} 个；函数级缓存命中 {}，未命中 {}；耗时 {:.2}s",
        passed_files,
        total_files,
        passed_tests,
        total_tests,
        failed_names.len(),
        total_cache_hits,
        total_cache_misses,
        elapsed
    );
    if let Some(jp) = json_out {
        let p = if Path::new(jp).is_absolute() { PathBuf::from(jp) } else { root.join(jp) };
        if let Some(parent) = p.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let report = format!(
            "{{\n  \"files_total\": {},\n  \"files_passed\": {},\n  \"tests_total\": {},\n  \"tests_passed\": {},\n  \"cache_hits\": {},\n  \"cache_misses\": {},\n  \"elapsed_sec\": {:.3},\n  \"cases\": [\n{}\n  ]\n}}\n",
            total_files,
            passed_files,
            total_tests,
            passed_tests,
            total_cache_hits,
            total_cache_misses,
            elapsed,
            json_rows.join(",\n")
        );
        let _ = std::fs::write(&p, report);
    }
    if failed_names.is_empty() {
        0
    } else {
        1
    }
}

fn infer_alias(modules: &[ModuleAst]) -> (String, String, Option<(String, Vec<String>)>) {
    // 独立测试文件（modules 末尾为 root=["main"]）：自动加载的官方库不作为隐式别名， | EN: Standalone test file (modules ends with root=["main"]): auto-loaded official libraries are not implicit aliases,
    // 否则会与测试文件中的 `use core::base;` 冲突（曾报“别名 base 重复导入”）。 | EN: Otherwise it conflicts with `use core::base;` in test files (previously reported duplicate import alias base).
    // 测试统一在 x86-64 原生目标上编译执行（cfg 目标为 linux/x86_64）。 | EN: Tests compile and run on the unified x86-64 native target (cfg target linux/x86_64).
    if let Some(last) = modules.last() {
        if last.root == vec!["main".to_string()] {
            return ("linux".into(), "x86_64".into(), None);
        }
        let alias = last.root.last().cloned().unwrap_or_default();
        return ("linux".into(), "x86_64".into(), Some((alias, last.root.clone())));
    }
    ("linux".into(), "x86_64".into(), None)
}

/// li audit <file> [--policy forbid|warn|allow] [--out report.json] [--fail-on-unsafe]
pub fn cmd_audit(args: &[String], root: &Path) -> i32 {
    let mut input: Option<String> = None;
    let mut policy = Policy::Allow;
    let mut out: Option<String> = None;
    let mut fail_on_unsafe = false;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--policy" => {
                i += 1;
                if i < args.len() {
                    policy = match parse_policy(&args[i]) {
                        Ok(p) => p,
                        Err(e) => {
                            eprintln!("{}", e);
                            return 2;
                        }
                    };
                }
            }
            "--out" => {
                i += 1;
                if i < args.len() {
                    out = Some(args[i].clone());
                }
            }
            "--fail-on-unsafe" => fail_on_unsafe = true,
            s if !s.starts_with('-') && input.is_none() => input = Some(s.to_string()),
            other => {
                eprintln!("未知参数：{}", other);
                return 2;
            }
        }
        i += 1;
    }
    let input_s = match input {
        Some(s) => s,
        None => {
            eprintln!("用法：li audit <源文件或包目录> [--policy forbid|warn|allow] [--out 报告.json] [--fail-on-unsafe]");
            return 2;
        }
    };
    let path = if Path::new(&input_s).is_absolute() { PathBuf::from(&input_s) } else { root.join(&input_s) };
    let abs = match path.canonicalize() {
        Ok(p) => p,
        Err(_) => {
            eprintln!("找不到路径：{}", path.display());
            return 2;
        }
    };
    let is_pkg = abs.is_dir() && abs.join("li.toml").exists();
    let (modules, lib_mode, alias) = if is_pkg {
        let (meta, mods) = match load_package(&abs, root) {
            Ok(x) => x,
            Err(e) => {
                eprintln!("{}", e);
                return 1;
            }
        };
        (mods, meta.kind == "lib", meta.module_path.last().map(|n| (n.clone(), meta.module_path.clone())))
    } else {
        match load_standalone(&abs, root, false) {
            Ok(m) => (m, false, None),
            Err(e) => {
                eprintln!("{}", e);
                return 1;
            }
        }
    };
    let mut ctx = make_ctx(root, policy, "x86_64-unknown-linux-gnu", false, alias);
    ctx.lib_mode = lib_mode;
    match compile_front(modules, &ctx) {
        Ok(c) => {
            if let Some(op) = out {
                let p = if Path::new(&op).is_absolute() { PathBuf::from(op) } else { root.join(op) };
                if let Some(parent) = p.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                let _ = std::fs::write(&p, &c.audit_json);
            }
            println!("不安全使用报告：共 {} 处 unsafe 块，策略 {:?}", c.checked.audits.len(), policy);
            for a in &c.checked.audits {
                println!(
                    "  - [{}] {}:{} {}（原因：{}；不变式：{}；操作：{}）",
                    a.id,
                    a.file,
                    a.line,
                    a.func,
                    a.reason,
                    a.invariant,
                    a.operations.join(",")
                );
            }
            for w in &c.checked.warnings {
                eprintln!("{}", w);
            }
            if fail_on_unsafe && !c.checked.audits.is_empty() {
                eprintln!("CI 门槛触发：存在 {} 处 unsafe 块（--fail-on-unsafe）", c.checked.audits.len());
                return 3;
            }
            0
        }
        Err(es) => {
            for e in es {
                eprintln!("{}", e);
            }
            1
        }
    }
}

/// li targets [--json]
pub fn cmd_targets(args: &[String], root: &Path) -> i32 {
    let dir = root.join("targets");
    let list = match crate::target::load_targets(&dir) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("目标注册表校验失败：{}", e);
            return 1;
        }
    };
    let json = args.iter().any(|a| a == "--json");
    if json {
        println!("[");
        for (i, t) in list.iter().enumerate() {
            println!(
                "  {{\"id\": \"{}\", \"tier\": \"{}\", \"family\": \"{}\", \"object_format\": \"{}\", \"implemented\": {}}}{}",
                json_escape(&t.id),
                t.tier,
                json_escape(&t.family),
                json_escape(&t.object_format),
                t.implemented,
                if i + 1 < list.len() { "," } else { "" }
            );
        }
        println!("]");
        return 0;
    }
    println!("目标注册表（共 {} 个目标）：", list.len());
    for t in &list {
        println!("{}", crate::target::describe(t));
    }
    let mut per_tier: HashMap<String, usize> = HashMap::new();
    for t in &list {
        *per_tier.entry(t.tier.clone()).or_insert(0) += 1;
    }
    let implemented: Vec<&crate::target::TargetInfo> = list.iter().filter(|t| t.implemented).collect();
    println!(
        "\n按施工段统计：M1={} M2={} M3={} M4={}",
        per_tier.get("M1").copied().unwrap_or(0),
        per_tier.get("M2").copied().unwrap_or(0),
        per_tier.get("M3").copied().unwrap_or(0),
        per_tier.get("M4").copied().unwrap_or(0)
    );
    println!("已实现后端：");
    for t in implemented {
        println!("  - {}（{}）", t.id, t.object_format);
    }
    0
}

/// li emu <exe>：用内置 AArch64 模拟器交叉验证自研后端产出的 Mach-O 可执行文件 | EN: li emu <exe>: cross-check Mach-O executables from the in-house backend with the built-in AArch64 emulator
pub fn cmd_emu(args: &[String], root: &Path) -> i32 {
    let mut input: Option<String> = None;
    let mut max_steps: u64 = 10_000_000;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--max-steps" => {
                i += 1;
                if i < args.len() {
                    max_steps = args[i].parse().unwrap_or(max_steps);
                }
            }
            s if !s.starts_with('-') && input.is_none() => input = Some(s.to_string()),
            other => {
                eprintln!("未知参数：{}", other);
                return 2;
            }
        }
        i += 1;
    }
    let Some(input_s) = input else {
        eprintln!("用法：li emu <Mach-O 可执行文件> [--max-steps N]");
        return 2;
    };
    let p = if Path::new(&input_s).is_absolute() { PathBuf::from(&input_s) } else { root.join(&input_s) };
    let bytes = match std::fs::read(&p) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("无法读取可执行文件 {}: {}", p.display(), e);
            return 1;
        }
    };
    match crate::arm64_emu::run_executable(&bytes, max_steps) {
        Ok(r) => {
            print!("{}", r.stdout);
            eprint!("{}", r.stderr);
            r.exit_code
        }
        Err(e) => {
            eprintln!("模拟执行失败：{}", e);
            1
        }
    }
}

/// li version
pub fn cmd_version() -> i32 {
    println!("li 种子编译器 {}（M2 施工段；Rust 种子，零第三方依赖）", COMPILER_VERSION);
    println!("原生后端：aarch64-apple-darwin（自研 AArch64 汇编器/对象生成器/链接器）、x86_64-unknown-linux-gnu（自研机器码编码器/ELF 对象写出/ELF 链接器）");
    0
}

/// `li tokens <源文件.li>`：输出规范化 token 流（每行 `行:列\t种类\t载荷`）。 | EN: `li tokens <source.li>`: emit canonical token stream (one `line:col\tkind\tpayload` per line).
/// 作为 M3 li 前端词法器的参考实现，供 `scripts/diff_front.py` 差分比对。 | EN: Reference implementation for the M3 li front-end lexer, used by `scripts/diff_front.py` differential comparison.
pub fn cmd_tokens(args: &[String], root: &Path) -> i32 {
    if args.is_empty() {
        eprintln!("用法：li tokens <源文件.li>");
        return 2;
    }
    let path = {
        let p = PathBuf::from(&args[0]);
        if p.is_absolute() || p.exists() { p } else { root.join(&args[0]) }
    };
    let src = match std::fs::read_to_string(&path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("读取失败 {}：{}", path.display(), e);
            return 1;
        }
    };
    match crate::lexer::tokenize(&src) {
        Ok(toks) => {
            for t in &toks {
                let (kind, payload) = crate::lexer::describe_token(&t.tok);
                println!("{}:{}\t{}\t{}", t.line, t.col, kind, payload);
            }
            0
        }
        Err(e) => {
            eprintln!("词法错误 {}:{}: {}", e.line, e.col, e.msg);
            1
        }
    }
}

/// `li ast <源文件.li>`：解析并以规范通用树转储 AST（M3.2 前端语法分析器差分口径） | EN: `li ast <source.li>`: parse and dump AST in canonical generic tree format (M3.2 front-end parser differential baseline)
pub fn cmd_ast(args: &[String], root: &Path) -> i32 {
    if args.is_empty() {
        eprintln!("用法：li ast <源文件.li>");
        return 2;
    }
    let path = {
        let p = PathBuf::from(&args[0]);
        if p.is_absolute() || p.exists() { p } else { root.join(&args[0]) }
    };
    let src = match std::fs::read_to_string(&path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("读取失败 {}：{}", path.display(), e);
            return 1;
        }
    };
    let toks = match crate::lexer::tokenize(&src) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("{}", e);
            return 1;
        }
    };
    match crate::parser::parse(toks) {
        Ok(prog) => {
            print!("{}", crate::astdump::dump_program(&prog));
            0
        }
        Err(e) => {
            eprintln!("{}", e);
            1
        }
    }
}
