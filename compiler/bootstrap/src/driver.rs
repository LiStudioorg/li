//! 编译驱动：模块装载、依赖解析、构建、运行、测试、审计报告、增量缓存。

use crate::ast;
use crate::bytecode::{self, FunctionObj, LinkOptions};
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

// ============================ 哈希与 JSON 辅助 ============================

/// FNV-1a 64 位哈希（用于增量缓存键与构建标识）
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

/// 生成编译期不安全使用报告（JSON）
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

// ============================ 注册表 ============================

/// 读取 audit/unsafe_registry.toml 中状态为 approved 的公开不安全函数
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

// ============================ 模块装载 ============================

#[derive(Clone, Debug)]
pub struct PackageMeta {
    pub name: String,
    pub kind: String, // "lib" | "bin"
    pub module_path: Vec<String>,
    pub root_dir: PathBuf,
    pub deps: Vec<(String, String)>, // (分类, 库名)
}

fn rel_display(path: &Path, root: &Path) -> String {
    path.strip_prefix(root).unwrap_or(path).to_string_lossy().replace('\\', "/")
}

fn parse_file(path: &Path, root: &Path) -> Result<ast::Program, String> {
    let src = std::fs::read_to_string(path).map_err(|e| format!("无法读取源文件 {}: {}", path.display(), e))?;
    let toks = lexer::tokenize(&src).map_err(|e| format!("{}: {}", rel_display(path, root), e))?;
    parser::parse(toks).map_err(|e| format!("{}: {}", rel_display(path, root), e))
}

/// 递归加载一个模块文件及其 `mod xxx;` 子模块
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

/// 从 libs/<cat>/<name> 加载库包及其依赖（依赖先入列）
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

/// 加载包目录（含 li.toml）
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

/// 从源码中扫描 `use 分类::库名;` 自动加载官方库（用于独立文件 / examples）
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

/// 加载独立源文件（examples / tests/e2e）为二进制或测试模块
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

/// 为库包生成测试用例：包源码 + tests/*.li（每个测试文件一个独立模块）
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

/// 收集指定路径下的全部测试用例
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
            // 跳过构建目录与非 #[test] 测试目录：
            //   negative（负例，由脚本断言编译失败）、e2e（独立程序，由脚本用 li run/build 运行）、
            //   differential（差分脚本，非 li 测试）。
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

// ============================ 编译（字节码后端 + 增量缓存） ============================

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
    /// 优化等级：0 = 关闭；1 = LIR 优化器 v1（默认，M2）
    pub opt_level: u8,
}

#[derive(Default, Clone, Copy, Debug)]
pub struct CacheStats {
    pub hits: usize,
    pub misses: usize,
}

pub struct Compiled {
    pub checked: CheckedProgram,
    pub funcs: Vec<FunctionObj>,
    pub cache: CacheStats,
    pub audit_json: String,
}

/// 语义分析 + 逐函数编码（带函数级增量缓存）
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
    // M2：LIR 优化器 v1（可在 build 时用 -O0 关闭）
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

    let layout_sig = format!("{:?}", checked.structs);
    let mut stats = CacheStats::default();
    let mut funcs = Vec::new();
    if !ctx.cache_dir.exists() {
        let _ = std::fs::create_dir_all(&ctx.cache_dir);
    }
    for f in &checked.funcs {
        let key_src = format!("{}|{}|{:?}", COMPILER_VERSION, layout_sig, f);
        let key = format!("{:016x}", fnv1a64(key_src.as_bytes()));
        let sub = ctx.cache_dir.join(&key[0..2]);
        let cpath = sub.join(format!("{}.lof", key));
        let mut obj_opt: Option<FunctionObj> = None;
        if let Ok(bytes) = std::fs::read(&cpath) {
            if let Ok(obj) = bytecode::decode_func_obj(&bytes) {
                if obj.sym == f.sym && obj.params == f.params {
                    obj_opt = Some(obj);
                }
            }
        }
        match obj_opt {
            Some(obj) => {
                stats.hits += 1;
                funcs.push(obj);
            }
            None => {
                stats.misses += 1;
                let obj = bytecode::encode_lir_func(f).map_err(|e| vec![format!("字节码编码错误: {}", e)])?;
                let _ = std::fs::create_dir_all(&sub);
                let tmp = cpath.with_extension("tmp");
                if std::fs::write(&tmp, bytecode::encode_func_obj(&obj)).is_ok() {
                    let _ = std::fs::rename(&tmp, &cpath);
                }
                funcs.push(obj);
            }
        }
    }
    let audit_json = unsafe_report_json(&checked, &ctx.target);
    Ok(Compiled { checked, funcs, cache: stats, audit_json })
}

/// 链接为字节码镜像 `.libc`
pub fn link_bytecode(compiled: &Compiled, ctx: &BuildCtx, source_desc: &str) -> Result<(Vec<u8>, bytecode::LinkStats), String> {
    let meta = format!(
        "target=bytecode\ncompiler={}\nstage=M1\nprofile=m1\npolicy={:?}\nsource={}\n",
        COMPILER_VERSION, ctx.policy, source_desc
    );
    let opt = LinkOptions {
        entry_sym: compiled.checked.entry.clone(),
        test_syms: if ctx.test_build { compiled.checked.tests.clone() } else { vec![] },
        meta,
        audit: compiled.audit_json.clone(),
        strip_unreachable: true,
    };
    bytecode::link(compiled.funcs.clone(), &opt)
}

pub fn default_cache_dir(root: &Path) -> PathBuf {
    root.join(".li-cache").join("fn")
}

/// 编译独立文件为镜像字节（普通程序）
pub fn build_standalone_bytecode(file: &Path, ctx: &BuildCtx) -> Result<(Vec<u8>, Compiled, bytecode::LinkStats), String> {
    let modules = load_standalone(file, &ctx.root, ctx.test_build)?;
    let compiled = compile_front(modules, ctx).map_err(|es| es.join("\n"))?;
    let (img, stats) = link_bytecode(&compiled, ctx, &file.to_string_lossy())?;
    Ok((img, compiled, stats))
}

// ============================ 命令实现 ============================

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
            _ => "bytecode".into(),
        },
        target_arch: match target {
            "aarch64-apple-darwin" => "aarch64".into(),
            "x86_64-unknown-linux-gnu" => "x86_64".into(),
            _ => "bytecode".into(),
        },
        opt_level: 1,
    }
}

/// li build <path> ...
pub fn cmd_build(args: &[String], root: &Path) -> i32 {
    let mut input: Option<String> = None;
    let mut target = "bytecode".to_string();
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
        eprintln!("用法：li build <源文件或包目录> [--target bytecode|aarch64-apple-darwin|x86_64-unknown-linux-gnu] [-O0|-O1] [-o 输出] [--policy forbid|warn|allow] [--unsafe-report 报告.json] [--emit-asm]");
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
            let mut ctx = make_ctx(root, policy, "bytecode", verbose, meta.module_path.last().map(|n| (n.clone(), meta.module_path.clone())));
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

/// 按前端编译结果选择后端并产出文件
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
        "bytecode" => {
            let (img, stats) = match link_bytecode(&compiled, ctx, name) {
                Ok(x) => x,
                Err(e) => {
                    eprintln!("链接错误：{}", e);
                    return 1;
                }
            };
            let out_path = match out {
                Some(o) => {
                    if Path::new(o).is_absolute() {
                        PathBuf::from(o)
                    } else {
                        ctx.root.join(o)
                    }
                }
                None => ctx.root.join("build").join(format!("{}.libc", name)),
            };
            if let Some(parent) = out_path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            if let Err(e) = std::fs::write(&out_path, &img) {
                eprintln!("写入镜像失败：{}", e);
                return 1;
            }
            println!(
                "构建成功 [bytecode]：{}（{} 函数保留 / 输入 {}，消除 {}，字符串池 {}，{} 字节）",
                rel_display(&out_path, &ctx.root),
                stats.kept_funcs,
                stats.input_funcs,
                stats.removed_funcs,
                stats.strings,
                img.len()
            );
            0
        }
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
            // ---- M2：x86-64 原生后端（静态 ELF64，无 libc）----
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
            // 赋予可执行权限（0o755）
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

/// li run <file.li>：编译为字节码后启动独立 VM 子进程执行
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
    let ctx = make_ctx(root, policy, "bytecode", false, None);
    let (img, _compiled, _stats) = match build_standalone_bytecode(&abs, &ctx) {
        Ok(x) => x,
        Err(e) => {
            for line in e.lines() {
                eprintln!("{}", line);
            }
            return 1;
        }
    };
    let tmp_dir = root.join("build").join(".run");
    let _ = std::fs::create_dir_all(&tmp_dir);
    let stem = abs.file_stem().and_then(|s| s.to_str()).unwrap_or("program");
    let img_path = tmp_dir.join(format!("{}.libc", stem));
    if let Err(e) = std::fs::write(&img_path, &img) {
        eprintln!("写入镜像失败：{}", e);
        return 1;
    }
    let exe = match std::env::current_exe() {
        Ok(p) => p,
        Err(e) => {
            eprintln!("无法定位 li 可执行文件：{}", e);
            return 1;
        }
    };
    // 每次运行都启动全新进程执行 VM：不搞常驻宿主、不跳过进程边界
    // 支持通过环境变量放宽 VM 执行步数上限（自举前端在 VM 中编译大源码时需要）。
    let step_limit: u64 = std::env::var("LI_MAX_STEPS")
        .ok()
        .and_then(|v| v.parse().ok())
        .filter(|n| *n > 0)
        .unwrap_or(500_000_000);
    let status = Command::new(&exe)
        .arg("vm")
        .arg("--max-steps")
        .arg(step_limit.to_string())
        .arg(&img_path)
        .status();
    match status {
        Ok(st) => st.code().unwrap_or(1),
        Err(e) => {
            eprintln!("启动 VM 子进程失败：{}", e);
            1
        }
    }
}

/// li test [path]：每个用例完整编译 → 链接 → 启动独立进程 → 运行 → 退出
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
    let exe = match std::env::current_exe() {
        Ok(p) => p,
        Err(e) => {
            eprintln!("无法定位 li 可执行文件：{}", e);
            return 1;
        }
    };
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
        let mut ctx = make_ctx(root, Policy::Allow, "bytecode", verbose, alias);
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
        let (img, _stats) = match link_bytecode(&compiled, &ctx, name) {
            Ok(x) => x,
            Err(e) => {
                println!("[失败] {}（链接错误：{}）", name, e);
                failed_names.push(name.clone());
                continue;
            }
        };
        let img_path = tmp_dir.join(format!("case_{}.libc", idx));
        if let Err(e) = std::fs::write(&img_path, &img) {
            println!("[失败] {}（写入镜像失败：{}）", name, e);
            failed_names.push(name.clone());
            continue;
        }
        let output = Command::new(&exe).arg("vm").arg(&img_path).output();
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
        let _ = std::fs::remove_file(&img_path);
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
    // 独立测试文件（modules 末尾为 root=["main"]）：自动加载的官方库不作为隐式别名，
    // 否则会与测试文件中的 `use core::base;` 冲突（曾报“别名 base 重复导入”）。
    if let Some(last) = modules.last() {
        if last.root == vec!["main".to_string()] {
            return ("bytecode".into(), "bytecode".into(), None);
        }
        let alias = last.root.last().cloned().unwrap_or_default();
        return ("bytecode".into(), "bytecode".into(), Some((alias, last.root.clone())));
    }
    ("bytecode".into(), "bytecode".into(), None)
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
    let mut ctx = make_ctx(root, policy, "bytecode", false, alias);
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

/// li vm <镜像.libc> [--disasm]
pub fn cmd_vm(args: &[String], root: &Path) -> i32 {
    let mut img_path: Option<String> = None;
    let mut disasm = false;
    let mut step_limit: u64 = 500_000_000;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--disasm" => disasm = true,
            "--max-steps" => {
                i += 1;
                if i < args.len() {
                    step_limit = args[i].parse().unwrap_or(step_limit);
                }
            }
            s if !s.starts_with('-') && img_path.is_none() => img_path = Some(s.to_string()),
            _ => {}
        }
        i += 1;
    }
    let Some(ip) = img_path else {
        eprintln!("用法：li vm <镜像.libc> [--disasm]");
        return 2;
    };
    let p = if Path::new(&ip).is_absolute() { PathBuf::from(&ip) } else { root.join(&ip) };
    let bytes = match std::fs::read(&p) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("无法读取镜像 {}: {}", p.display(), e);
            return 1;
        }
    };
    let image = match bytecode::LinkedImage::from_bytes(&bytes) {
        Ok(i) => i,
        Err(e) => {
            eprintln!("{}", e);
            return 1;
        }
    };
    if let Err(e) = bytecode::verify_image(&image) {
        eprintln!("{}", e);
        return 1;
    }
    if disasm {
        for (fi, f) in image.funcs.iter().enumerate() {
            println!("函数 #{} {}（参数 {}，局部槽 {}，最大栈 {}）", fi, f.name, f.n_params, f.n_locals, f.max_stack);
            let start = f.entry_offset as usize;
            let code = &image.code[start..start + f.code_len as usize];
            let mut pc = 0usize;
            while pc < code.len() {
                match bytecode::disasm_one(code, pc) {
                    Some((text, sz)) => {
                        println!("  {:04X}: {}", pc, text);
                        pc += sz;
                    }
                    None => break,
                }
            }
        }
        return 0;
    }
    let mut vm = crate::vm::Vm::new(image);
    vm.set_step_limit(step_limit);
    match vm.run() {
        Ok(code) => code,
        Err(crate::vm::VmError::Exit(c)) => c,
        Err(crate::vm::VmError::Trap(msg)) => {
            eprintln!("运行时陷阱：{}", msg);
            70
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

/// li emu <exe>：用内置 AArch64 模拟器交叉验证自研后端产出的 Mach-O 可执行文件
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
    println!("字节码格式 LIBC v1；原生后端：aarch64-apple-darwin（自研 AArch64 汇编器/对象生成器/链接器）、x86_64-unknown-linux-gnu（自研机器码编码器/ELF 对象写出/ELF 链接器）");
    0
}

/// `li tokens <源文件.li>`：输出规范化 token 流（每行 `行:列\t种类\t载荷`）。
/// 作为 M3 li 前端词法器的参考实现，供 `scripts/diff_front.py` 差分比对。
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

/// `li ast <源文件.li>`：解析并以规范通用树转储 AST（M3.2 前端语法分析器差分口径）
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

/// `li asm <字节码清单.lasm> [-o 输出.libc]`：把 li 语言发射器产出的 LASM1 文本清单
/// 汇编链接为可执行的 `.libc` 字节码镜像（M3.3b 过渡桥：li 侧无需拼接二进制字节，
/// 由种子负责编码/链接；产出的镜像由种子 VM 新进程执行校验）。
pub fn cmd_asm(args: &[String], root: &Path) -> i32 {
    let mut input: Option<String> = None;
    let mut out_path: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-o" | "--out" => {
                i += 1;
                if i < args.len() {
                    out_path = Some(args[i].clone());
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
    let Some(inp) = input else {
        eprintln!("用法：li asm <清单.lasm> [-o 输出.libc]");
        return 2;
    };
    let p = if Path::new(&inp).is_absolute() { PathBuf::from(&inp) } else { root.join(&inp) };
    let text = match std::fs::read_to_string(&p) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("读取失败 {}：{}", p.display(), e);
            return 1;
        }
    };
    match assemble_lasm(&text, &inp) {
        Ok((img, nfun)) => {
            let outp = match out_path {
                Some(o) => {
                    let q = PathBuf::from(&o);
                    if q.is_absolute() { q } else { root.join(o) }
                }
                None => root.join("build").join("out.libc"),
            };
            if let Some(parent) = outp.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            if let Err(e) = std::fs::write(&outp, &img) {
                eprintln!("写入失败 {}：{}", outp.display(), e);
                return 1;
            }
            println!("汇编成功 [bytecode]：{}（{} 函数，{} 字节）", outp.display(), nfun, img.len());
            0
        }
        Err(e) => {
            eprintln!("汇编错误：{}", e);
            1
        }
    }
}

fn lasm_unescape(s: &str) -> Result<String, String> {
    let b: Vec<char> = s.chars().collect();
    let mut out = String::new();
    let mut i = 0usize;
    while i < b.len() {
        if b[i] == '\\' && i + 1 < b.len() {
            let e = b[i + 1];
            match e {
                '\\' => { out.push('\\'); i += 2; }
                '"' => { out.push('"'); i += 2; }
                'n' => { out.push('\n'); i += 2; }
                't' => { out.push('\t'); i += 2; }
                'r' => { out.push('\r'); i += 2; }
                '0' => { out.push('\0'); i += 2; }
                'x' if i + 3 < b.len() => {
                    let h: String = b[i + 2..i + 4].iter().collect();
                    let v = u32::from_str_radix(&h, 16).map_err(|_| format!("非法 \\x 转义：{}", h))?;
                    out.push(char::from_u32(v).ok_or("非法码点")?);
                    i += 4;
                }
                _ => return Err(format!("未知转义：\\{}", e)),
            }
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    Ok(out)
}

fn lasm_opcode_and_kind(name: &str) -> Option<(u8, u8)> {
    // kind: 0 无操作数, 1 u32, 2 i64, 3 f64 位型
    use crate::bytecode::*;
    Some(match name {
        "nop" => (OP_NOP, 0),
        "push.i64" => (OP_PUSH_I64, 2),
        "push.f64" => (OP_PUSH_F64, 3),
        "push.str" => (OP_PUSH_STR, 1),
        "push.true" => (OP_PUSH_TRUE, 0),
        "push.false" => (OP_PUSH_FALSE, 0),
        "push.unit" => (OP_PUSH_UNIT, 0),
        "pop" => (OP_POP, 0),
        "dup" => (OP_DUP, 0),
        "load" => (OP_LOAD, 1),
        "store" => (OP_STORE, 1),
        "add.i" => (OP_ADD_I, 0),
        "sub.i" => (OP_SUB_I, 0),
        "mul.i" => (OP_MUL_I, 0),
        "div.i" => (OP_DIV_I, 0),
        "rem.i" => (OP_REM_I, 0),
        "neg.i" => (OP_NEG_I, 0),
        "add.f" => (OP_ADD_F, 0),
        "sub.f" => (OP_SUB_F, 0),
        "mul.f" => (OP_MUL_F, 0),
        "div.f" => (OP_DIV_F, 0),
        "neg.f" => (OP_NEG_F, 0),
        "add.s" => (OP_ADD_S, 0),
        "eq.i" => (OP_EQ_I, 0),
        "ne.i" => (OP_NE_I, 0),
        "lt.i" => (OP_LT_I, 0),
        "le.i" => (OP_LE_I, 0),
        "gt.i" => (OP_GT_I, 0),
        "ge.i" => (OP_GE_I, 0),
        "eq.f" => (OP_EQ_F, 0),
        "ne.f" => (OP_NE_F, 0),
        "lt.f" => (OP_LT_F, 0),
        "le.f" => (OP_LE_F, 0),
        "gt.f" => (OP_GT_F, 0),
        "ge.f" => (OP_GE_F, 0),
        "eq.s" => (OP_EQ_S, 0),
        "ne.s" => (OP_NE_S, 0),
        "not" => (OP_NOT, 0),
        "and" => (OP_AND, 0),
        "or" => (OP_OR, 0),
        "eq.b" => (OP_EQ_B, 0),
        "ne.b" => (OP_NE_B, 0),
        "cast.i2f" => (OP_CAST_I2F, 0),
        "cast.f2i" => (OP_CAST_F2I, 0),
        "bit.and" => (OP_BIT_AND, 0),
        "bit.or" => (OP_BIT_OR, 0),
        "bit.xor" => (OP_BIT_XOR, 0),
        "shl" => (OP_SHL, 0),
        "shr" => (OP_SHR, 0),
        "jmp" => (OP_JMP, 1),
        "jz" => (OP_JZ, 1),
        "jnz" => (OP_JNZ, 1),
        "call" => (OP_CALL, 1),
        "builtin" => (OP_CALL_BUILTIN, 1),
        "ret" => (OP_RET, 0),
        "arr.new" => (OP_ARR_NEW, 0),
        "arr.lit" => (OP_ARR_LIT, 1),
        "arr.get" => (OP_ARR_GET, 0),
        "arr.set" => (OP_ARR_SET, 0),
        "arr.len" => (OP_ARR_LEN, 0),
        "arr.push" => (OP_ARR_PUSH, 0),
        "arr.pop" => (OP_ARR_POP, 0),
        "arr.clone" => (OP_ARR_CLONE, 0),
        "str.clone" => (OP_STR_CLONE, 0),
        "str.len" => (OP_STR_LEN, 0),
        "str.byte" => (OP_STR_BYTE, 0),
        "str.slice" => (OP_STR_SLICE, 0),
        "struct.new" => (OP_STRUCT_NEW, 1),
        "field.get" => (OP_FIELD_GET, 1),
        "field.set" => (OP_FIELD_SET, 1),
        _ => return None,
    })
}

fn assemble_lasm(text: &str, src_name: &str) -> Result<(Vec<u8>, usize), String> {
    let lines: Vec<&str> = text.lines().collect();
    if lines.is_empty() || lines[0] != "LASM1" {
        return Err("缺少 LASM1 魔数行".into());
    }
    let mut li = 1usize;
    if li >= lines.len() || !lines[li].starts_with("S ") {
        return Err("缺少全局字符串池段（S <数量>）".into());
    }
    let scount: usize = lines[li][2..].trim().parse().map_err(|_| "字符串池数量非法")?;
    li += 1;
    let mut strings: Vec<String> = Vec::new();
    for _ in 0..scount {
        if li >= lines.len() || !lines[li].starts_with("S ") {
            return Err("字符串池行数不足".into());
        }
        strings.push(lasm_unescape(&lines[li][2..])?);
        li += 1;
    }
    let mut funcs: Vec<crate::bytecode::FunctionObj> = Vec::new();
    while li < lines.len() {
        let hl = lines[li];
        if !hl.starts_with("函数 #") {
            return Err(format!("第 {} 行：期望函数表头，实际 `{}`", li + 1, hl));
        }
        let rest = &hl["函数 #".len()..];
        let sp = rest.find(' ').ok_or("函数表头缺少名字")?;
        let num: usize = rest[..sp].parse().map_err(|_| "函数序号非法")?;
        if num != funcs.len() {
            return Err(format!("函数序号不连续：期望 #{}，实际 #{}", funcs.len(), num));
        }
        let after = &rest[sp + 1..];
        let lp = after.find('（').ok_or("函数表头缺少参数段")?;
        let sym = after[..lp].to_string();
        let inner = after[lp..].trim_start_matches('（').trim_end_matches('）');
        let mut nums: Vec<u32> = Vec::new();
        let mut cur = String::new();
        for ch in inner.chars() {
            if ch.is_ascii_digit() {
                cur.push(ch);
            } else if !cur.is_empty() {
                nums.push(cur.parse().map_err(|_| "表头数字非法")?);
                cur.clear();
            }
        }
        if !cur.is_empty() {
            nums.push(cur.parse().map_err(|_| "表头数字非法")?);
        }
        if nums.len() != 3 {
            return Err(format!("函数 `{}` 表头数字个数应为 3（参数/局部槽/最大栈），实际 {}", sym, nums.len()));
        }
        let n_params = nums[0];
        let n_locals = nums[1];
        let max_stack = nums[2];
        li += 1;
        let mut code: Vec<u8> = Vec::new();
        while li < lines.len() && !lines[li].starts_with("函数 #") {
            let il = lines[li];
            if il.trim().is_empty() {
                li += 1;
                continue;
            }
            let colon = il.find(':').ok_or_else(|| format!("第 {} 行：缺少冒号", li + 1))?;
            let off_txt = il[..colon].trim();
            let expect_off: u32 = u32::from_str_radix(off_txt, 16).map_err(|_| format!("第 {} 行：偏移非法", li + 1))?;
            if code.len() as u32 != expect_off {
                return Err(format!("第 {} 行：偏移应为 {:04X}，实际 {}（代码当前 {} 字节）", li + 1, code.len(), off_txt, code.len()));
            }
            let instr = il[colon + 1..].trim();
            let mut parts = instr.splitn(2, ' ');
            let mn = parts.next().unwrap_or("");
            let opnd = parts.next().unwrap_or("").trim();
            let (op, kind) = lasm_opcode_and_kind(mn).ok_or_else(|| format!("第 {} 行：未知指令 `{}`", li + 1, mn))?;
            code.push(op);
            match kind {
                0 => {
                    if !opnd.is_empty() {
                        return Err(format!("第 {} 行：指令 `{}` 不带操作数", li + 1, mn));
                    }
                }
                1 => {
                    let v: u32 = opnd.trim_start_matches('#').parse().map_err(|_| format!("第 {} 行：`{}` 操作数 `{}` 非法", li + 1, mn, opnd))?;
                    code.extend_from_slice(&v.to_le_bytes());
                }
                2 => {
                    let v: i64 = opnd.parse().map_err(|_| format!("第 {} 行：`{}` 立即数 `{}` 非法", li + 1, mn, opnd))?;
                    code.extend_from_slice(&v.to_le_bytes());
                }
                3 => {
                    let f: f64 = opnd.parse().map_err(|_| format!("第 {} 行：`{}` 浮点立即数 `{}` 非法", li + 1, mn, opnd))?;
                    code.extend_from_slice(&(f.to_bits() as i64).to_le_bytes());
                }
                _ => return Err("内部错误".into()),
            }
            li += 1;
        }
        let params = vec![crate::lir::Ty::I64; n_params as usize];
        funcs.push(crate::bytecode::FunctionObj {
            sym,
            params,
            ret: crate::lir::Ty::Unit,
            local_count: n_locals,
            max_stack,
            code,
            relocs: Vec::new(),
            strings: strings.clone(),
            is_test: false,
        });
    }
    if funcs.is_empty() {
        return Err("清单中没有函数".into());
    }
    let entry = funcs.iter().position(|f| f.sym == "main::main").unwrap_or(0);
    let entry_sym = funcs[entry].sym.clone();
    let meta = format!("target=bytecode\ncompiler=0.2.1-M2-seed\nstage=M3-lasm-link\nsource={}\n", src_name);
    let opt = crate::bytecode::LinkOptions {
        entry_sym: Some(entry_sym),
        test_syms: Vec::new(),
        meta,
        audit: "{\"entries\":[]}".to_string(),
        strip_unreachable: false,
    };
    let n = funcs.len();
    let (img, _stats) = crate::bytecode::link(funcs, &opt)?;
    Ok((img, n))
}
