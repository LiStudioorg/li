//! # li-types
//!
//! “李 / li”语言 M2 类型检查器：完整基础类型（整数/浮点/布尔/字符/字符串切片）、
//! 元组、结构体、枚举、方法、引用与借用表达式、全局常量/静态项、属性与条件编译、
//! 模式匹配与穷尽性检查、Copy/Clone/Drop 语义校验以及内建宏。

pub mod error;

pub use error::TypeError;

use std::collections::{BTreeSet, HashMap, HashSet};

use li_hir::{
    parse_format, HirBinaryOp, HirBlock, HirEnum, HirExpr, HirExprKind, HirField, HirFunc,
    HirGlobal, HirLocal, HirParam, HirPattern, HirProgram, HirStmt, HirStruct, HirTraitImpl,
    HirUnaryOp, HirVariant, LocalId, Ty,
};
use li_lexer::Span;
use li_parser::{
    AssignOp, AttrValue, Attribute, BinaryOp, Block, CondExpr, EnumDecl, Expr, FuncDecl,
    GenericParam, ImplDecl, Item, LiteralPattern, MatchArm, Pattern, PatternFields, Program, Stmt,
    StructDecl, TypeExpr, TypeForm, UnaryOp,
};

#[derive(Debug, Clone)]
struct FnSig {
    params: Vec<Ty>,
    ret: Ty,
}

/// 对 AST 程序执行类型检查（空特性集合）。
pub fn type_check(program: &Program) -> (HirProgram, Vec<TypeError>) {
    type_check_with_features(program, &BTreeSet::new())
}

/// `check_program` 是 `type_check` 的别名。
pub fn check_program(program: &Program) -> (HirProgram, Vec<TypeError>) {
    type_check(program)
}

/// 带条件编译特性集合的类型检查。
pub fn type_check_with_features(
    program: &Program,
    features: &BTreeSet<String>,
) -> (HirProgram, Vec<TypeError>) {
    type_check_with_config(program, features, true)
}

/// 带条件编译特性集合与分配库加载开关的类型检查（供 CLI 使用）。
pub fn type_check_with_config(
    program: &Program,
    features: &BTreeSet<String>,
    alloc_loaded: bool,
) -> (HirProgram, Vec<TypeError>) {
    let mut tc = TypeChecker {
        features: features.clone(),
        funcs: HashMap::new(),
        known_structs: HashSet::new(),
        known_enums: HashSet::new(),
        struct_fields: HashMap::new(),
        enum_variants: HashMap::new(),
        globals: HashMap::new(),
        trait_impls: Vec::new(),
        errors: Vec::new(),
        locals: Vec::new(),
        scopes: Vec::new(),
        func_name: String::new(),
        ret_ty: Ty::Void,
        loop_depth: 0,
        current_self: None,
        in_drop: false,
        panic_handler: None,
        global_allocator: None,
        type_subst: HashMap::new(),
        generic_structs: HashMap::new(),
        generic_enums: HashMap::new(),
        generic_funcs: HashMap::new(),
        generic_impls: Vec::new(),
        instantiating_types: HashSet::new(),
        instantiating_impls: HashSet::new(),
        instantiated_types: HashMap::new(),
        pending_funcs: Vec::new(),
        hir_structs: Vec::new(),
        hir_enums: Vec::new(),
        trusted_unsafe: false,
        alloc_enabled: alloc_loaded,
        allow_temp_borrow: false,
    };
    let hir = tc.check_program(program);
    (hir, tc.errors)
}

/// 待检查的具体函数（已完成泛型单态化替换）。
#[derive(Debug, Clone)]
struct PendingFunc {
    func: FuncDecl,
    sig: FnSig,
    symbol: String,
    self_ty: Option<Ty>,
    is_drop: bool,
    subst: HashMap<String, Ty>,
    trusted_unsafe: bool,
}

/// 枚举变体表：枚举名 -> [(变体名, [(字段名, 类型)], 是否元组变体)]。
type EnumVariantTable = HashMap<String, Vec<(String, Vec<(String, Ty)>, bool)>>;

struct TypeChecker {
    features: BTreeSet<String>,
    funcs: HashMap<String, FnSig>,
    known_structs: HashSet<String>,
    known_enums: HashSet<String>,
    struct_fields: HashMap<String, Vec<(String, Ty)>>,
    enum_variants: EnumVariantTable,
    globals: HashMap<String, Ty>,
    trait_impls: Vec<HirTraitImpl>,
    errors: Vec<TypeError>,
    locals: Vec<HirLocal>,
    scopes: Vec<HashMap<String, LocalId>>,
    func_name: String,
    ret_ty: Ty,
    loop_depth: u32,
    current_self: Option<Ty>,
    in_drop: bool,
    panic_handler: Option<String>,
    /// 可选的 `#[全局分配器]` 函数名。
    global_allocator: Option<String>,
    /// 当前正在单态化的泛型参数替换表。
    type_subst: HashMap<String, Ty>,
    /// 泛型结构体/枚举/函数/实现模板。
    generic_structs: HashMap<String, StructDecl>,
    generic_enums: HashMap<String, EnumDecl>,
    generic_funcs: HashMap<String, FuncDecl>,
    generic_impls: Vec<ImplDecl>,
    /// 正在实例化的类型名，防止递归泛型导致无限展开。
    instantiating_types: HashSet<String>,
    instantiating_impls: HashSet<String>,
    /// 已实例化的具体泛型类型名 -> (基名, 泛型实参)。
    instantiated_types: HashMap<String, (String, Vec<Ty>)>,
    /// 待检查的具体函数队列（按需单态化）。
    pending_funcs: Vec<PendingFunc>,
    hir_structs: Vec<HirStruct>,
    hir_enums: Vec<HirEnum>,
    /// 是否处于受信任的 `不安全单元` 使用上下文。
    trusted_unsafe: bool,
    /// 是否已加载分配库（由 CLI 通过环境标记/特性开启；默认 false）。
    alloc_enabled: bool,
    /// 调用实参位置允许借用临时值（如 `集合.包含(&2)`）。
    allow_temp_borrow: bool,
}

impl TypeChecker {
    fn error(&mut self, span: Span, zh: impl Into<String>, en: impl Into<String>) {
        self.errors.push(TypeError::new(zh, en, span));
    }

    fn check_program(&mut self, program: &Program) -> HirProgram {
        let mut active: Vec<&Item> = Vec::new();
        for item in &program.items {
            let attrs = match item {
                Item::Func(f) => &f.attrs,
                Item::Struct(s) => &s.attrs,
                Item::Enum(e) => &e.attrs,
                Item::Impl(i) => &i.attrs,
                Item::Const(c) => &c.attrs,
                Item::Static(s) => &s.attrs,
                Item::Mod(_) | Item::Use(_) | Item::Trait(_) => {
                    active.push(item);
                    continue;
                }
            };
            if self.attrs_enabled(attrs) {
                active.push(item);
            }
        }

        // 分配库通过真实加载的 `libs/alloc/装箱.li` 中的公开常量识别。
        let has_alloc_marker = active
            .iter()
            .any(|item| matches!(item, Item::Const(c) if c.name == "分配库版本"));
        self.alloc_enabled = self.alloc_enabled || has_alloc_marker;

        // 第一遍：区分泛型模板与具体类型名。
        for item in &active {
            match item {
                Item::Struct(decl) if !decl.generics.is_empty() => {
                    if self.generic_structs.contains_key(&decl.name)
                        || self.generic_enums.contains_key(&decl.name)
                        || self.known_structs.contains(&decl.name)
                        || self.known_enums.contains(&decl.name)
                    {
                        self.error(
                            decl.span,
                            format!("重复定义类型 '{}'", decl.name),
                            format!("duplicate definition of type '{}'", decl.name),
                        );
                    } else {
                        self.generic_structs.insert(decl.name.clone(), decl.clone());
                    }
                }
                Item::Enum(decl) if !decl.generics.is_empty() => {
                    if self.generic_structs.contains_key(&decl.name)
                        || self.generic_enums.contains_key(&decl.name)
                        || self.known_structs.contains(&decl.name)
                        || self.known_enums.contains(&decl.name)
                    {
                        self.error(
                            decl.span,
                            format!("重复定义类型 '{}'", decl.name),
                            format!("duplicate definition of type '{}'", decl.name),
                        );
                    } else {
                        self.generic_enums.insert(decl.name.clone(), decl.clone());
                    }
                }
                Item::Struct(decl) => {
                    let duplicate = !self.known_structs.insert(decl.name.clone())
                        || self.known_enums.contains(&decl.name)
                        || self.generic_enums.contains_key(&decl.name)
                        || self.generic_structs.contains_key(&decl.name);
                    if duplicate {
                        self.error(
                            decl.span,
                            format!("重复定义类型 '{}'", decl.name),
                            format!("duplicate definition of type '{}'", decl.name),
                        );
                    }
                }
                Item::Enum(decl) => {
                    let duplicate = !self.known_enums.insert(decl.name.clone())
                        || self.known_structs.contains(&decl.name)
                        || self.generic_structs.contains_key(&decl.name)
                        || self.generic_enums.contains_key(&decl.name);
                    if duplicate {
                        self.error(
                            decl.span,
                            format!("重复定义类型 '{}'", decl.name),
                            format!("duplicate definition of type '{}'", decl.name),
                        );
                    }
                }
                _ => {}
            }
        }

        // 第二遍：解析具体结构体/枚举字段。泛型模板在类型被使用时按需实例化。
        for item in &active {
            match item {
                Item::Struct(decl) if decl.generics.is_empty() => {
                    if let Some(hir) = self.check_struct_decl(decl) {
                        self.hir_structs.push(hir);
                    }
                }
                Item::Enum(decl) if decl.generics.is_empty() => {
                    if let Some(hir) = self.check_enum_decl(decl) {
                        self.hir_enums.push(hir);
                    }
                }
                _ => {}
            }
        }

        // 第三遍：全局常量/静态项签名。
        let mut global_tasks: Vec<(&Expr, Span, String, Ty)> = Vec::new();
        for item in &active {
            match item {
                Item::Const(decl) => {
                    if let Some((init_span, ty)) = self.collect_global_sig(
                        &decl.name,
                        &decl.ty,
                        &decl.init,
                        decl.span,
                        false,
                        decl.is_pub,
                    ) {
                        global_tasks.push((&decl.init, init_span, decl.name.clone(), ty));
                    }
                }
                Item::Static(decl) => {
                    if decl.mutable {
                        self.error(
                            decl.span,
                            format!(
                                "可变静态项 '{}' 需 M7 支持（并发与可变全局需 M6/M7）",
                                decl.name
                            ),
                            format!(
                                "mutable static '{}' requires M7 support (mutable globals and concurrency require M6/M7)",
                                decl.name
                            ),
                        );
                    }
                    if let Some((init_span, ty)) = self.collect_global_sig(
                        &decl.name,
                        &decl.ty,
                        &decl.init,
                        decl.span,
                        false,
                        decl.is_pub,
                    ) {
                        global_tasks.push((&decl.init, init_span, decl.name.clone(), ty));
                    }
                }
                _ => {}
            }
        }

        // 第四遍：检查全局初始化表达式（仅允许常量表达式）。
        let mut hir_globals = Vec::new();
        for (init, span, name, ty) in global_tasks {
            self.func_name = format!("<全局 {name}>");
            self.ret_ty = ty.clone();
            self.current_self = None;
            self.in_drop = false;
            self.locals.clear();
            self.scopes.clear();
            self.scopes.push(HashMap::new());
            let init_hir = self.check_expr(init, span);
            if init_hir.ty != ty {
                self.error(
                    span,
                    format!(
                        "全局项 '{name}' 的类型标注为 '{}'，但初始化表达式类型为 '{}'",
                        ty.name_zh(),
                        init_hir.ty.name_zh()
                    ),
                    format!(
                        "global '{name}' is annotated as '{}' but its initializer has type '{}'",
                        ty.name_en(),
                        init_hir.ty.name_en()
                    ),
                );
            }
            if !is_const_expr(&init_hir) {
                self.error(
                    span,
                    format!("顶层常量/静态 '{name}' 的初始化必须是常量表达式"),
                    format!(
                        "the initializer of top-level constant/static '{name}' must be a constant expression"
                    ),
                );
            }
            hir_globals.push(HirGlobal {
                name,
                ty,
                init: init_hir,
                mutable: false,
                span,
            });
        }

        // 第五遍：登记函数与实现块；泛型函数/实现仅登记模板，调用/使用时单态化。
        for item in &active {
            match item {
                Item::Func(func) => {
                    let is_handler = func
                        .attrs
                        .iter()
                        .any(|a| a.name == "恐慌处理器" || a.name == "panic_handler");
                    let is_global_allocator = func
                        .attrs
                        .iter()
                        .any(|a| a.name == "全局分配器" || a.name == "global_allocator");
                    if !func.generics.is_empty() {
                        if self.generic_funcs.contains_key(&func.name)
                            || self.funcs.contains_key(&func.name)
                        {
                            self.error(
                                func.span,
                                format!("重复定义函数 '{}'", func.name),
                                format!("duplicate definition of function '{}'", func.name),
                            );
                        } else {
                            self.generic_funcs.insert(func.name.clone(), func.clone());
                        }
                        continue;
                    }
                    if let Some(sig) =
                        self.collect_func_sig(func, &func.name, None, &HashMap::new())
                    {
                        if is_handler && func.name != "主" {
                            self.panic_handler = Some(func.name.clone());
                        }
                        if is_global_allocator {
                            if self.global_allocator.is_some() {
                                self.error(
                                    func.span,
                                    "只能声明一个 #[全局分配器] 函数",
                                    "only one #[全局分配器]/global_allocator function may be declared",
                                );
                            } else {
                                self.global_allocator = Some(func.name.clone());
                            }
                        }
                        self.pending_funcs.push(PendingFunc {
                            func: func.clone(),
                            sig,
                            symbol: func.name.clone(),
                            self_ty: None,
                            is_drop: false,
                            subst: HashMap::new(),
                            trusted_unsafe: has_internal_attr(&func.attrs),
                        });
                    }
                }
                Item::Impl(decl) => {
                    let is_generic = !decl.generics.is_empty()
                        || decl.target.generic_args.iter().any(|arg| {
                            matches!(arg, TypeExpr { form: TypeForm::Named, path, generic_args, .. }
                                if path.len() == 1 && generic_args.is_empty())
                        });
                    if is_generic {
                        self.generic_impls.push(decl.clone());
                    } else {
                        self.collect_impl(decl);
                    }
                }
                Item::Mod(decl) => {
                    self.error(
                        decl.span,
                        "M3 暂不支持模块系统（模块/命名空间路径需 M4/M7 支持）",
                        "M3 does not yet support modules (module/namespace paths require M4/M7 support)",
                    );
                }
                Item::Use(decl) => {
                    self.error(
                        decl.span,
                        "M3 暂不支持 使用/use 导入（路径解析需 M4/M7 支持）",
                        "M3 does not yet support 使用/use imports (path resolution requires M4/M7 support)",
                    );
                }
                Item::Trait(decl) => {
                    self.error(
                        decl.span,
                        format!(
                            "Mx 支持：M3 暂不支持用户自定义 接口 '{}' 的静态分发（完整用户 trait 静态分发留待后续里程碑；M3 仅支持内建接口约束 显示/比较/哈希/默认/复制/克隆/析构）",
                            decl.name
                        ),
                        format!(
                            "Mx support: M3 does not support static dispatch for user-defined 接口 '{}' (full user trait dispatch is deferred to later milestones; M3 supports only built-in bounds 显示/比较/哈希/默认/复制/克隆/析构)",
                            decl.name
                        ),
                    );
                }
                _ => {}
            }
        }

        // 第六遍：按需检查函数体；检查过程中可能继续实例化泛型并追加任务。
        let mut hir_funcs = Vec::new();
        let mut index = 0usize;
        while index < self.pending_funcs.len() {
            let task = self.pending_funcs[index].clone();
            index += 1;
            if let Some(func) = self.check_function(task) {
                hir_funcs.push(func);
            }
        }

        self.validate_trait_impls();
        self.validate_panic_handler();
        self.validate_global_allocator();

        HirProgram {
            funcs: hir_funcs,
            structs: std::mem::take(&mut self.hir_structs),
            enums: std::mem::take(&mut self.hir_enums),
            trait_impls: self.trait_impls.clone(),
            globals: hir_globals,
            panic_handler: self.panic_handler.clone(),
            global_allocator: self.global_allocator.clone(),
            span: program.span,
        }
    }

    fn attrs_enabled(&mut self, attrs: &[Attribute]) -> bool {
        let mut enabled = true;
        for attr in attrs {
            if attr.name == "条件" || attr.name == "cfg" {
                match &attr.value {
                    AttrValue::Cond(cond) => {
                        if !self.eval_cond(cond) {
                            enabled = false;
                        }
                    }
                    _ => self.error(
                        attr.span,
                        "条件编译属性必须写为 #[条件(...)] 或 #[cfg(...)]",
                        "conditional compilation attribute must be written as #[条件(...)] or #[cfg(...)]",
                    ),
                }
            }
        }
        enabled
    }

    fn eval_cond(&mut self, cond: &CondExpr) -> bool {
        match cond {
            CondExpr::And(a, b) => self.eval_cond(a) && self.eval_cond(b),
            CondExpr::Or(a, b) => self.eval_cond(a) || self.eval_cond(b),
            CondExpr::Not(a) => !self.eval_cond(a),
            CondExpr::Predicate { name, value, span } => match name.as_str() {
                "目标系统" | "os" | "target_os" => value == "linux",
                "目标架构" | "arch" | "target_arch" => value == "x86_64",
                "目标格式" | "format" | "target_format" => value == "elf",
                "特性" | "feature" => self.features.contains(value),
                other => {
                    self.error(
                        *span,
                        format!("未知的条件编译谓词 '{other}'（支持 目标系统/目标架构/目标格式/特性）"),
                        format!(
                            "unknown conditional-compilation predicate '{other}' (supported: 目标系统/目标架构/目标格式/特性)"
                        ),
                    );
                    false
                }
            },
        }
    }

    fn check_struct_decl(&mut self, decl: &StructDecl) -> Option<HirStruct> {
        if !self.known_structs.contains(&decl.name) {
            return None;
        }
        let mut fields = Vec::new();
        let mut seen = HashSet::new();
        let mut resolved = Vec::new();
        for field in &decl.fields {
            if !self.attrs_enabled(&field.attrs) {
                continue;
            }
            if !seen.insert(field.name.clone()) {
                self.error(
                    field.span,
                    format!("结构体 '{}' 中重复定义字段 '{}'", decl.name, field.name),
                    format!("duplicate field '{}' in struct '{}'", field.name, decl.name),
                );
            }
            let ty = self.resolve_type(&field.ty, None).unwrap_or(Ty::I64);
            resolved.push((field.name.clone(), ty.clone()));
            fields.push(HirField {
                name: field.name.clone(),
                ty,
                public: field.is_pub,
                span: field.span,
            });
        }
        self.struct_fields.insert(decl.name.clone(), resolved);
        let ordered = decl.attrs.iter().any(|a| {
            a.name == "有序"
                || (a.name == "repr"
                    && matches!(&a.value, AttrValue::Raw(items) if items.iter().any(|i| i == "C")))
        });
        Some(HirStruct {
            name: decl.name.clone(),
            fields,
            ordered,
            span: decl.span,
        })
    }

    fn check_enum_decl(&mut self, decl: &EnumDecl) -> Option<HirEnum> {
        if !self.known_enums.contains(&decl.name) {
            return None;
        }
        let mut variants = Vec::new();
        let mut resolved_variants = Vec::new();
        let mut seen_variants = HashSet::new();
        for variant in &decl.variants {
            if !seen_variants.insert(variant.name.clone()) {
                self.error(
                    variant.span,
                    format!("枚举 '{}' 中重复定义变体 '{}'", decl.name, variant.name),
                    format!(
                        "duplicate variant '{}' in enum '{}'",
                        variant.name, decl.name
                    ),
                );
            }
            let mut fields = Vec::new();
            let mut resolved = Vec::new();
            let mut seen_fields = HashSet::new();
            for field in &variant.fields {
                if !self.attrs_enabled(&field.attrs) {
                    continue;
                }
                if !seen_fields.insert(field.name.clone()) {
                    self.error(
                        field.span,
                        format!(
                            "枚举变体 '{}::{}' 中重复定义字段 '{}'",
                            decl.name, variant.name, field.name
                        ),
                        format!(
                            "duplicate field '{1}' in enum variant '{0}::{1}'",
                            decl.name, variant.name
                        ),
                    );
                }
                let ty = self.resolve_type(&field.ty, None).unwrap_or(Ty::I64);
                resolved.push((field.name.clone(), ty.clone()));
                fields.push(HirField {
                    name: field.name.clone(),
                    ty,
                    public: field.is_pub,
                    span: field.span,
                });
            }
            resolved_variants.push((variant.name.clone(), resolved, variant.is_tuple));
            variants.push(HirVariant {
                name: variant.name.clone(),
                fields,
                is_tuple: variant.is_tuple,
                span: variant.span,
            });
        }
        self.enum_variants
            .insert(decl.name.clone(), resolved_variants);
        Some(HirEnum {
            name: decl.name.clone(),
            variants,
            span: decl.span,
        })
    }

    fn collect_global_sig(
        &mut self,
        name: &str,
        ty: &TypeExpr,
        _init: &Expr,
        span: Span,
        _mutable: bool,
        _is_pub: bool,
    ) -> Option<(Span, Ty)> {
        let resolved = self.resolve_type(ty, None)?;
        if self.globals.contains_key(name) || self.funcs.contains_key(name) {
            self.error(
                span,
                format!("重复定义全局项 '{name}'"),
                format!("duplicate definition of global item '{name}'"),
            );
        }
        self.globals.insert(name.to_string(), resolved.clone());
        Some((span, resolved))
    }

    fn collect_func_sig(
        &mut self,
        func: &FuncDecl,
        symbol: &str,
        self_ty: Option<Ty>,
        subst: &HashMap<String, Ty>,
    ) -> Option<FnSig> {
        if self.funcs.contains_key(symbol) {
            self.error(
                func.span,
                format!("重复定义函数 '{symbol}'"),
                format!("duplicate definition of function '{symbol}'"),
            );
        }
        let saved_subst = std::mem::replace(&mut self.type_subst, subst.clone());
        let mut params = Vec::new();
        let mut seen = HashSet::new();
        for param in &func.params {
            if !seen.insert(param.name.clone()) {
                self.error(
                    param.span,
                    format!("重复定义参数 '{}'", param.name),
                    format!("duplicate parameter '{}'", param.name),
                );
            }
            let ty = self
                .resolve_type(&param.ty, self_ty.as_ref())
                .unwrap_or(Ty::I64);
            params.push(ty);
        }
        if func.params.len() > 6 {
            self.error(
                func.span,
                format!(
                    "函数 '{}' 有 {} 个参数，最多支持 6 个参数",
                    symbol,
                    func.params.len()
                ),
                format!(
                    "function '{}' has {} parameters; at most 6 parameters are supported",
                    symbol,
                    func.params.len()
                ),
            );
        }
        let ret = match &func.ret_type {
            Some(ty) => self.resolve_type(ty, self_ty.as_ref()).unwrap_or(Ty::Void),
            None => Ty::Void,
        };
        self.type_subst = saved_subst;
        if symbol == "主" && self_ty.is_none() {
            if !func.params.is_empty() {
                self.error(
                    func.span,
                    "主函数不能带参数（入口由运行时无参调用）",
                    "the main function cannot take parameters (the entry point is called without arguments)",
                );
            }
            if !matches!(ret, Ty::I64 | Ty::Void) {
                let span = func.ret_type.as_ref().map_or(func.span, |t| t.span);
                self.error(
                    span,
                    format!(
                        "主函数只能返回 '整数' 或省略返回类型，实际为 '{}'",
                        ret.name_zh()
                    ),
                    format!(
                        "the main function must return '整数'/integer or omit its return type, found '{}'",
                        ret.name_en()
                    ),
                );
            }
        }
        let sig = FnSig { params, ret };
        self.funcs.insert(symbol.to_string(), sig.clone());
        Some(sig)
    }

    /// 实例化泛型结构体/枚举，并按需实例化对应泛型实现块的方法。
    fn instantiate_type(&mut self, base: &str, args: &[Ty], span: Span) -> Option<Ty> {
        let name = concrete_type_name(base, args);
        if self.instantiating_types.contains(&name) {
            return if self.generic_structs.contains_key(base) {
                Some(Ty::Struct(name))
            } else {
                Some(Ty::Enum(name))
            };
        }
        if self.instantiated_types.contains_key(&name) {
            return if self.generic_structs.contains_key(base) {
                Some(Ty::Struct(name))
            } else {
                Some(Ty::Enum(name))
            };
        }
        if let Some(template) = self.generic_structs.get(base).cloned() {
            let Some(subst) = bind_generic_params(&template.generics, args) else {
                self.error(
                    span,
                    format!(
                        "泛型结构体 '{}' 需要 {} 个类型实参，实际提供 {} 个",
                        base,
                        template.generics.len(),
                        args.len()
                    ),
                    format!(
                        "generic struct '{}' expects {} type argument(s) but {} were provided",
                        base,
                        template.generics.len(),
                        args.len()
                    ),
                );
                return None;
            };
            self.instantiating_types.insert(name.clone());
            self.instantiated_types
                .insert(name.clone(), (base.to_string(), args.to_vec()));
            self.known_structs.insert(name.clone());
            let saved_subst = std::mem::replace(&mut self.type_subst, subst.clone());
            let saved_trusted = self.trusted_unsafe;
            if matches!(base, "单元" | "引用单元" | "不安全单元") {
                self.trusted_unsafe = true;
            }
            let mut fields = Vec::new();
            let mut resolved = Vec::new();
            for field in &template.fields {
                if !self.attrs_enabled(&field.attrs) {
                    continue;
                }
                let ty = self.resolve_type(&field.ty, None).unwrap_or(Ty::I64);
                resolved.push((field.name.clone(), ty.clone()));
                fields.push(HirField {
                    name: field.name.clone(),
                    ty,
                    public: field.is_pub,
                    span: field.span,
                });
            }
            self.type_subst = saved_subst;
            self.trusted_unsafe = saved_trusted;
            self.struct_fields.insert(name.clone(), resolved);
            self.hir_structs.push(HirStruct {
                name: name.clone(),
                fields,
                ordered: false,
                span: template.span,
            });
            self.instantiate_generic_impls(base, args, &name);
            self.instantiating_types.remove(&name);
            return Some(Ty::Struct(name));
        }
        if let Some(template) = self.generic_enums.get(base).cloned() {
            let Some(subst) = bind_generic_params(&template.generics, args) else {
                self.error(
                    span,
                    format!(
                        "泛型枚举 '{}' 需要 {} 个类型实参，实际提供 {} 个",
                        base,
                        template.generics.len(),
                        args.len()
                    ),
                    format!(
                        "generic enum '{}' expects {} type argument(s) but {} were provided",
                        base,
                        template.generics.len(),
                        args.len()
                    ),
                );
                return None;
            };
            self.instantiating_types.insert(name.clone());
            self.instantiated_types
                .insert(name.clone(), (base.to_string(), args.to_vec()));
            self.known_enums.insert(name.clone());
            let saved_subst = std::mem::replace(&mut self.type_subst, subst.clone());
            let mut variants = Vec::new();
            let mut resolved_variants = Vec::new();
            for variant in &template.variants {
                let mut fields = Vec::new();
                let mut resolved = Vec::new();
                for field in &variant.fields {
                    if !self.attrs_enabled(&field.attrs) {
                        continue;
                    }
                    let ty = self.resolve_type(&field.ty, None).unwrap_or(Ty::I64);
                    resolved.push((field.name.clone(), ty.clone()));
                    fields.push(HirField {
                        name: field.name.clone(),
                        ty,
                        public: field.is_pub,
                        span: field.span,
                    });
                }
                resolved_variants.push((variant.name.clone(), resolved, variant.is_tuple));
                variants.push(HirVariant {
                    name: variant.name.clone(),
                    fields,
                    is_tuple: variant.is_tuple,
                    span: variant.span,
                });
            }
            self.type_subst = saved_subst;
            self.enum_variants.insert(name.clone(), resolved_variants);
            self.hir_enums.push(HirEnum {
                name: name.clone(),
                variants,
                span: template.span,
            });
            self.instantiate_generic_impls(base, args, &name);
            self.instantiating_types.remove(&name);
            return Some(Ty::Enum(name));
        }
        None
    }

    /// 为具体泛型类型实例化所有匹配的泛型实现块。
    fn instantiate_generic_impls(&mut self, base: &str, args: &[Ty], concrete_name: &str) {
        let impls = self.generic_impls.clone();
        for (index, decl) in impls.iter().enumerate() {
            let target_base = decl.target.path.last().cloned().unwrap_or_default();
            if target_base != base {
                continue;
            }
            let key = format!("{concrete_name}#{index}");
            if self.instantiating_impls.contains(&key)
                || self
                    .instantiated_types
                    .contains_key(&format!("impl::{key}"))
            {
                continue;
            }
            let mut subst: HashMap<String, Ty> = HashMap::new();
            // 显式声明的泛型参数按位置绑定。
            for (i, param) in decl.generics.iter().enumerate() {
                if let Some(arg) = args.get(i) {
                    subst.insert(param.name.clone(), arg.clone());
                }
            }
            // 目标类型实参中出现的泛型参数（即使未显式写在 `实现<T>` 中）也绑定。
            for (i, arg) in decl.target.generic_args.iter().enumerate() {
                if let Some(concrete) = args.get(i) {
                    if let TypeExpr {
                        form: TypeForm::Named,
                        path,
                        generic_args,
                        ..
                    } = arg
                    {
                        if path.len() == 1 && generic_args.is_empty() {
                            subst
                                .entry(path[0].clone())
                                .or_insert_with(|| concrete.clone());
                        }
                    }
                }
            }
            // 校验实现块自身声明的约束。
            let mut ok = true;
            for param in &decl.generics {
                if let Some(concrete) = subst.get(&param.name).cloned() {
                    if !self.check_bounds(&param.bounds, &concrete, param.span) {
                        ok = false;
                    }
                }
            }
            if !ok {
                continue;
            }
            self.instantiating_impls.insert(key.clone());
            self.instantiated_types
                .insert(format!("impl::{key}"), (base.to_string(), args.to_vec()));
            self.collect_impl_with_subst(decl, subst, decl.span);
            self.instantiating_impls.remove(&key);
        }
    }

    /// 按需单态化泛型函数。
    fn instantiate_generic_func(
        &mut self,
        fname: &str,
        subst: &HashMap<String, Ty>,
        span: Span,
    ) -> Option<FnSig> {
        let template = self.generic_funcs.get(fname).cloned()?;
        let mut ordered_args = Vec::new();
        for param in &template.generics {
            let Some(ty) = subst.get(&param.name).cloned() else {
                self.error(
                    span,
                    format!("无法推断泛型函数 '{fname}' 的类型参数 '{}'", param.name),
                    format!(
                        "cannot infer type parameter '{}' for generic function '{fname}'",
                        param.name
                    ),
                );
                return None;
            };
            if !self.check_bounds(&param.bounds, &ty, span) {
                return None;
            }
            ordered_args.push(ty);
        }
        let symbol = format!("{}<{}>", fname, type_args_name(&ordered_args));
        if let Some(sig) = self.funcs.get(&symbol).cloned() {
            return Some(sig);
        }
        let sig = self.collect_func_sig(&template, &symbol, None, subst)?;
        self.pending_funcs.push(PendingFunc {
            func: template.clone(),
            sig: sig.clone(),
            symbol,
            self_ty: None,
            is_drop: false,
            subst: subst.clone(),
            trusted_unsafe: has_internal_attr(&template.attrs),
        });
        Some(sig)
    }

    /// 校验内建接口约束。
    fn check_bounds(&mut self, bounds: &[String], ty: &Ty, span: Span) -> bool {
        let mut ok = true;
        for bound in bounds {
            if !self.satisfies_bound(ty, bound) {
                self.error(
                    span,
                    format!("类型 '{}' 不满足内建接口约束 '{}'", ty.name_zh(), bound),
                    format!(
                        "type '{}' does not satisfy built-in interface bound '{}'",
                        ty.name_en(),
                        bound
                    ),
                );
                ok = false;
            }
        }
        ok
    }

    fn satisfies_bound(&self, ty: &Ty, bound: &str) -> bool {
        let normalized = match bound {
            "Display" => "显示",
            "Compare" | "PartialEq" | "Eq" | "Ord" => "比较",
            "Hash" => "哈希",
            "Default" => "默认",
            "Copy" => "复制",
            "Clone" => "克隆",
            "Drop" => "析构",
            other => other,
        };
        if self
            .trait_impls
            .iter()
            .any(|item| item.trait_name == normalized && item.target == *ty)
        {
            return true;
        }
        match normalized {
            "显示" | "比较" | "哈希" => match ty {
                Ty::I64
                | Ty::F64
                | Ty::Bool
                | Ty::Char
                | Ty::String
                | Ty::OwnedString
                | Ty::Void => true,
                Ty::Ref(inner, _) | Ty::Slice(inner, _) => self.satisfies_bound(inner, normalized),
                Ty::Tuple(elems) => elems.iter().all(|e| self.satisfies_bound(e, normalized)),
                _ => self
                    .trait_impls
                    .iter()
                    .any(|item| item.trait_name == normalized && item.target == *ty),
            },
            "默认" => matches!(
                ty,
                Ty::I64 | Ty::F64 | Ty::Bool | Ty::Char | Ty::String | Ty::OwnedString | Ty::Void
            ),
            "复制" => self.ty_copy_check(ty, 0),
            "克隆" => self.ty_clone_check(ty, 0),
            "析构" => self.ty_drop_check(ty, 0),
            _ => false,
        }
    }

    fn ty_copy_check(&self, ty: &Ty, depth: usize) -> bool {
        if depth > 24 {
            return false;
        }
        if self
            .trait_impls
            .iter()
            .any(|item| item.trait_name == "复制" && item.target == *ty)
        {
            return true;
        }
        match ty {
            Ty::Struct(name) => self.struct_fields.get(name).is_some_and(|fields| {
                !fields.is_empty() && fields.iter().all(|(_, t)| self.ty_copy_check(t, depth + 1))
            }),
            Ty::Enum(name) => self.enum_variants.get(name).is_some_and(|variants| {
                variants.iter().all(|(_, fields, _)| {
                    fields.iter().all(|(_, t)| self.ty_copy_check(t, depth + 1))
                })
            }),
            Ty::Tuple(elems) => elems.iter().all(|e| self.ty_copy_check(e, depth + 1)),
            other => other.is_copy_builtin(),
        }
    }

    fn ty_clone_check(&self, ty: &Ty, depth: usize) -> bool {
        if depth > 24 {
            return false;
        }
        if self
            .trait_impls
            .iter()
            .any(|item| item.trait_name == "克隆" && item.target == *ty)
            || self.ty_copy_check(ty, depth)
        {
            return true;
        }
        match ty {
            Ty::Struct(name) => self.struct_fields.get(name).is_some_and(|fields| {
                fields
                    .iter()
                    .all(|(_, t)| self.ty_clone_check(t, depth + 1))
            }),
            Ty::Enum(name) => self.enum_variants.get(name).is_some_and(|variants| {
                variants.iter().all(|(_, fields, _)| {
                    fields
                        .iter()
                        .all(|(_, t)| self.ty_clone_check(t, depth + 1))
                })
            }),
            Ty::Tuple(elems) => elems.iter().all(|e| self.ty_clone_check(e, depth + 1)),
            Ty::OwnedString => true,
            _ => false,
        }
    }

    fn ty_drop_check(&self, ty: &Ty, depth: usize) -> bool {
        if depth > 24 {
            return false;
        }
        if self
            .trait_impls
            .iter()
            .any(|item| item.trait_name == "析构" && item.target == *ty)
        {
            return true;
        }
        match ty {
            Ty::Struct(name) => self
                .struct_fields
                .get(name)
                .is_some_and(|fields| fields.iter().any(|(_, t)| self.ty_drop_check(t, depth + 1))),
            Ty::Enum(name) => self.enum_variants.get(name).is_some_and(|variants| {
                variants.iter().any(|(_, fields, _)| {
                    fields.iter().any(|(_, t)| self.ty_drop_check(t, depth + 1))
                })
            }),
            Ty::Tuple(elems) => elems.iter().any(|e| self.ty_drop_check(e, depth + 1)),
            Ty::OwnedString => true,
            // 标量与引用没有资源需要释放，视为满足析构约束（析构为空操作）。
            Ty::I64 | Ty::F64 | Ty::Bool | Ty::Char | Ty::Void | Ty::Ref(_, _) => true,
            _ => false,
        }
    }

    fn target_name_for(&self, target: &Ty) -> Option<String> {
        match target {
            Ty::Struct(name) | Ty::Enum(name) => Some(name.clone()),
            Ty::OwnedString => Some("字符串".to_string()),
            Ty::String => Some("字符串切片".to_string()),
            _ => None,
        }
    }

    fn collect_impl(&mut self, decl: &ImplDecl) {
        self.collect_impl_with_subst(decl, HashMap::new(), decl.span);
    }

    fn collect_impl_with_subst(&mut self, decl: &ImplDecl, subst: HashMap<String, Ty>, span: Span) {
        let saved_subst = std::mem::replace(&mut self.type_subst, subst.clone());
        let target = match self.resolve_type(&decl.target, None) {
            Some(ty) => ty,
            None => {
                self.type_subst = saved_subst;
                return;
            }
        };
        self.type_subst = saved_subst;
        let Some(target_name) = self.target_name_for(&target) else {
            self.error(
                decl.target.span,
                "仅支持为具名结构体、枚举、字符串或字符串切片实现方法/内建接口",
                "methods/built-in interfaces may only be implemented for named structs, enums, strings, or string slices",
            );
            return;
        };
        let trusted = has_internal_attr(&decl.attrs)
            || target_name == "单元"
            || target_name == "引用单元"
            || target_name == "不安全单元";
        let Some(trait_name) = &decl.trait_name else {
            for func in &decl.funcs {
                let symbol = format!("{target_name}::{}", func.name);
                if let Some(sig) =
                    self.collect_func_sig(func, &symbol, Some(target.clone()), &subst)
                {
                    self.pending_funcs.push(PendingFunc {
                        func: func.clone(),
                        sig,
                        symbol,
                        self_ty: Some(target.clone()),
                        is_drop: false,
                        subst: subst.clone(),
                        trusted_unsafe: trusted || has_internal_attr(&func.attrs),
                    });
                }
            }
            return;
        };
        let trait_norm = match trait_name.as_str() {
            "Display" => "显示",
            "Compare" => "比较",
            "Hash" => "哈希",
            "Default" => "默认",
            "Copy" => "复制",
            "Clone" => "克隆",
            "Drop" => "析构",
            other => other,
        };
        match trait_norm {
            "复制" => {
                if !decl.funcs.is_empty() {
                    self.error(
                        decl.span,
                        "实现 复制 不应包含方法（复制是标记 trait）",
                        "实现 复制 (Copy) must not contain methods (it is a marker trait)",
                    );
                }
                if self
                    .trait_impls
                    .iter()
                    .any(|item| item.trait_name == "复制" && item.target == target)
                {
                    self.error(
                        decl.span,
                        format!("类型 '{}' 重复实现 复制", target_name),
                        format!("type '{}' implements 复制/Copy more than once", target_name),
                    );
                    return;
                }
                self.trait_impls.push(HirTraitImpl {
                    target,
                    trait_name: "复制".to_string(),
                    method: None,
                    span: decl.span,
                });
            }
            "克隆" => {
                let Some(func) = decl.funcs.iter().find(|f| f.name == "克隆") else {
                    self.error(
                        decl.span,
                        format!(
                            "为 '{}' 实现 克隆 需要提供 `函数 克隆(&self) -> {}` 方法",
                            target_name, target_name
                        ),
                        format!(
                            "implementing 克隆/Clone for '{}' requires a `函数 克隆(&self) -> {}` method",
                            target_name, target_name
                        ),
                    );
                    return;
                };
                if decl.funcs.len() != 1 {
                    self.error(
                        decl.span,
                        "实现 克隆 只应包含 克隆 方法",
                        "实现 克隆 (Clone) may only contain the 克隆 method",
                    );
                }
                let symbol = format!("{target_name}::克隆");
                let Some(sig) = self.collect_func_sig(func, &symbol, Some(target.clone()), &subst)
                else {
                    return;
                };
                if sig.params.len() != 1 || sig.ret != target {
                    self.error(
                        func.span,
                        format!("克隆 方法必须接受一个 self 接收者并返回 '{}'", target_name),
                        format!(
                            "the 克隆 method must take a self receiver and return '{}'",
                            target_name
                        ),
                    );
                }
                if self
                    .trait_impls
                    .iter()
                    .any(|item| item.trait_name == "克隆" && item.target == target)
                {
                    self.error(
                        decl.span,
                        format!("类型 '{}' 重复实现 克隆", target_name),
                        format!(
                            "type '{}' implements 克隆/Clone more than once",
                            target_name
                        ),
                    );
                    return;
                }
                self.trait_impls.push(HirTraitImpl {
                    target: target.clone(),
                    trait_name: "克隆".to_string(),
                    method: Some(symbol.clone()),
                    span: decl.span,
                });
                self.pending_funcs.push(PendingFunc {
                    func: func.clone(),
                    sig,
                    symbol,
                    self_ty: Some(target),
                    is_drop: false,
                    subst: subst.clone(),
                    trusted_unsafe: trusted,
                });
            }
            "析构" => {
                let Some(func) = decl.funcs.iter().find(|f| f.name == "析构") else {
                    self.error(
                        decl.span,
                        format!(
                            "为 '{}' 实现 析构 需要提供 `函数 析构(&可变 self)` 方法",
                            target_name
                        ),
                        format!(
                            "implementing 析构/Drop for '{}' requires a `函数 析构(&可变 self)` method",
                            target_name
                        ),
                    );
                    return;
                };
                if decl.funcs.len() != 1 {
                    self.error(
                        decl.span,
                        "实现 析构 只应包含 析构 方法",
                        "实现 析构 (Drop) may only contain the 析构 method",
                    );
                }
                let symbol = format!("{target_name}::析构");
                let Some(sig) = self.collect_func_sig(func, &symbol, Some(target.clone()), &subst)
                else {
                    return;
                };
                if sig.params.len() != 1 || sig.ret != Ty::Void {
                    self.error(
                        func.span,
                        format!(
                            "析构 方法必须只接受一个 self 接收者且返回类型为 空（实际参数 {} 个，返回 '{}'）",
                            sig.params.len(),
                            sig.ret.name_zh()
                        ),
                        format!(
                            "the 析构 method must take a single self receiver and return 空/void (found {} parameters and return '{}')",
                            sig.params.len(),
                            sig.ret.name_en()
                        ),
                    );
                }
                if self
                    .trait_impls
                    .iter()
                    .any(|item| item.trait_name == "析构" && item.target == target)
                {
                    self.error(
                        decl.span,
                        format!("类型 '{}' 重复实现 析构", target_name),
                        format!("type '{}' implements 析构/Drop more than once", target_name),
                    );
                    return;
                }
                self.trait_impls.push(HirTraitImpl {
                    target: target.clone(),
                    trait_name: "析构".to_string(),
                    method: Some(symbol.clone()),
                    span: decl.span,
                });
                self.pending_funcs.push(PendingFunc {
                    func: func.clone(),
                    sig,
                    symbol,
                    self_ty: Some(target),
                    is_drop: true,
                    subst: subst.clone(),
                    trusted_unsafe: trusted,
                });
            }
            "显示" | "比较" | "哈希" | "默认" => {
                let method_name = trait_norm;
                let Some(func) = decl.funcs.iter().find(|f| f.name == method_name) else {
                    self.error(
                        decl.span,
                        format!(
                            "为 '{}' 实现 {} 需要提供 `函数 {}` 方法",
                            target_name, trait_norm, method_name
                        ),
                        format!(
                            "implementing {} for '{}' requires a `{}` method",
                            trait_norm, target_name, method_name
                        ),
                    );
                    return;
                };
                if decl.funcs.len() != 1 {
                    self.error(
                        decl.span,
                        format!("实现 {} 只应包含 {} 方法", trait_norm, method_name),
                        format!(
                            "implementing {} may only contain the {} method",
                            trait_norm, method_name
                        ),
                    );
                }
                let symbol = format!("{target_name}::{method_name}");
                let Some(sig) = self.collect_func_sig(func, &symbol, Some(target.clone()), &subst)
                else {
                    return;
                };
                if trait_norm == "显示" && sig.ret != Ty::OwnedString {
                    self.error(
                        func.span,
                        format!(
                            "显示 方法必须返回 '字符串'（实际返回 '{}'）",
                            sig.ret.name_zh()
                        ),
                        format!(
                            "the 显示/Display method must return '字符串'/String (found '{}')",
                            sig.ret.name_en()
                        ),
                    );
                }
                if trait_norm == "哈希" && sig.ret != Ty::I64 {
                    self.error(
                        func.span,
                        "哈希 方法必须返回 '整数'",
                        "the 哈希/Hash method must return '整数'/integer",
                    );
                }
                if trait_norm == "比较" && !matches!(sig.ret, Ty::I64 | Ty::Bool) {
                    self.error(
                        func.span,
                        "比较 方法必须返回 '整数' 或 '布尔'",
                        "the 比较/Compare method must return '整数' or '布尔'",
                    );
                }
                if self
                    .trait_impls
                    .iter()
                    .any(|item| item.trait_name == trait_norm && item.target == target)
                {
                    self.error(
                        decl.span,
                        format!("类型 '{}' 重复实现 {}", target_name, trait_norm),
                        format!(
                            "type '{}' implements {} more than once",
                            target_name, trait_norm
                        ),
                    );
                    return;
                }
                self.trait_impls.push(HirTraitImpl {
                    target: target.clone(),
                    trait_name: trait_norm.to_string(),
                    method: Some(symbol.clone()),
                    span: decl.span,
                });
                self.pending_funcs.push(PendingFunc {
                    func: func.clone(),
                    sig,
                    symbol,
                    self_ty: Some(target),
                    is_drop: false,
                    subst: subst.clone(),
                    trusted_unsafe: trusted,
                });
            }
            other => {
                self.error(
                    span,
                    format!(
                        "Mx 支持：M3 不支持实现用户自定义 接口 '{other}' 的静态分发（仅支持 显示/比较/哈希/默认/复制/克隆/析构）"
                    ),
                    format!(
                        "Mx support: M3 does not support implementing user-defined 接口 '{other}' with static dispatch (only 显示/比较/哈希/默认/复制/克隆/析构 are built in)"
                    ),
                );
            }
        }
    }

    fn validate_trait_impls(&mut self) {
        // Copy + Drop 互斥。
        let mut pairs: Vec<(Ty, Span, Span)> = Vec::new();
        for copy in self.trait_impls.iter().filter(|t| t.trait_name == "复制") {
            if let Some(drop) = self
                .trait_impls
                .iter()
                .find(|t| t.trait_name == "析构" && t.target == copy.target)
            {
                pairs.push((copy.target.clone(), copy.span, drop.span));
            }
        }
        for (ty, copy_span, _drop_span) in pairs {
            self.error(
                copy_span,
                format!("类型 '{}' 不能同时实现 复制 和 析构", ty.name_zh()),
                format!(
                    "type '{}' cannot implement both 复制/Copy and 析构/Drop",
                    ty.name_en()
                ),
            );
        }
        // Copy 类型的所有字段也必须可复制。
        let copies: Vec<(Ty, Span)> = self
            .trait_impls
            .iter()
            .filter(|t| t.trait_name == "复制")
            .map(|t| (t.target.clone(), t.span))
            .collect();
        let copy_names: HashSet<String> = copies
            .iter()
            .filter_map(|(ty, _)| match ty {
                Ty::Struct(n) | Ty::Enum(n) => Some(n.clone()),
                _ => None,
            })
            .collect();
        for (ty, span) in copies {
            match &ty {
                Ty::Struct(name) => {
                    if let Some(fields) = self.struct_fields.get(name).cloned() {
                        for (fname, fty) in fields {
                            if !self.ty_is_copy_with(&fty, &copy_names, 0) {
                                self.error(
                                    span,
                                    format!(
                                        "类型 '{}' 实现 复制 要求所有字段均为可复制类型，但字段 '{}' 类型为 '{}'",
                                        name,
                                        fname,
                                        fty.name_zh()
                                    ),
                                    format!(
                                        "type '{}' implements 复制/Copy but field '{}' has non-Copy type '{}'",
                                        name,
                                        fname,
                                        fty.name_en()
                                    ),
                                );
                            }
                        }
                    }
                }
                Ty::Enum(name) => {
                    if let Some(variants) = self.enum_variants.get(name).cloned() {
                        for (vname, fields, _) in variants {
                            for (fname, fty) in fields {
                                if !self.ty_is_copy_with(&fty, &copy_names, 0) {
                                    self.error(
                                        span,
                                        format!(
                                            "类型 '{}' 实现 复制 要求所有变体字段均为可复制类型，但变体 '{}' 字段 '{}' 类型为 '{}'",
                                            name,
                                            vname,
                                            fname,
                                            fty.name_zh()
                                        ),
                                        format!(
                                            "type '{}' implements 复制/Copy but field '{}' of variant '{}' has non-Copy type '{}'",
                                            name,
                                            fname,
                                            vname,
                                            fty.name_en()
                                        ),
                                    );
                                }
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }

    fn ty_is_copy_with(&self, ty: &Ty, copies: &HashSet<String>, depth: usize) -> bool {
        if depth > 32 {
            return false;
        }
        match ty {
            Ty::Struct(name) | Ty::Enum(name) => {
                if !copies.contains(name) {
                    return false;
                }
                if let Some(fields) = self.struct_fields.get(name) {
                    fields
                        .iter()
                        .all(|(_, t)| self.ty_is_copy_with(t, copies, depth + 1))
                } else if let Some(variants) = self.enum_variants.get(name) {
                    variants.iter().all(|(_, fields, _)| {
                        fields
                            .iter()
                            .all(|(_, t)| self.ty_is_copy_with(t, copies, depth + 1))
                    })
                } else {
                    true
                }
            }
            Ty::Tuple(elems) => elems
                .iter()
                .all(|t| self.ty_is_copy_with(t, copies, depth + 1)),
            other => other.is_copy_builtin(),
        }
    }

    fn validate_panic_handler(&mut self) {
        let Some(name) = self.panic_handler.clone() else {
            return;
        };
        let Some(sig) = self.funcs.get(&name).cloned() else {
            return;
        };
        let expected = [Ty::String, Ty::I64, Ty::I64];
        let ok = sig.params == expected && sig.ret == Ty::Void;
        if !ok {
            self.error(
                Span::new(0, 0, 0, 1, 1, 1, 1),
                format!(
                    "恐慌处理器 '{}' 必须签名为 (消息: 字符串切片, 行: 整数, 列: 整数) -> 空",
                    name
                ),
                format!(
                    "panic handler '{}' must have signature (消息: 字符串切片, 行: 整数, 列: 整数) -> 空/void",
                    name
                ),
            );
        }
    }

    fn validate_global_allocator(&mut self) {
        let Some(name) = self.global_allocator.clone() else {
            return;
        };
        let Some(sig) = self.funcs.get(&name).cloned() else {
            return;
        };
        let expected = [Ty::I64, Ty::I64];
        let ok = sig.params == expected && sig.ret == Ty::I64;
        if !ok {
            self.error(
                Span::new(0, 0, 0, 1, 1, 1, 1),
                format!(
                    "全局分配器 '{}' 必须签名为 (大小: 整数, 对齐: 整数) -> 整数",
                    name
                ),
                format!(
                    "global allocator '{}' must have signature (size: integer, align: integer) -> integer",
                    name
                ),
            );
        }
    }

    fn resolve_type(&mut self, ty: &TypeExpr, self_ty: Option<&Ty>) -> Option<Ty> {
        match &ty.form {
            TypeForm::Ref { inner, mutable } => {
                let inner_ty = self.resolve_type(inner, self_ty)?;
                Some(Ty::Ref(Box::new(inner_ty), *mutable))
            }
            TypeForm::Tuple(elems) => {
                let mut resolved = Vec::new();
                for elem in elems {
                    resolved.push(self.resolve_type(elem, self_ty)?);
                }
                Some(Ty::Tuple(resolved))
            }
            TypeForm::Slice { inner, mutable } => {
                let inner_ty = self.resolve_type(inner, self_ty)?;
                Some(Ty::Slice(Box::new(inner_ty), *mutable))
            }
            TypeForm::Named => {
                let full_path = ty.path.join("::");
                let name = ty
                    .path
                    .last()
                    .map(String::as_str)
                    .unwrap_or(full_path.as_str());
                let base_name = canonical_type_name(name);
                // 泛型参数替换优先（`T` -> 具体类型）。
                if ty.generic_args.is_empty()
                    && ty.path.len() == 1
                    && !matches!(name, "自我" | "self")
                {
                    if let Some(concrete) = self.type_subst.get(name).cloned() {
                        return Some(concrete);
                    }
                }
                // 显式泛型实参：`列表<整数>` / `选项<T>`。
                if !ty.generic_args.is_empty() {
                    let mut args = Vec::new();
                    for arg in &ty.generic_args {
                        args.push(self.resolve_type(arg, self_ty)?);
                    }
                    if base_name == "不安全单元" && !self.trusted_unsafe {
                        self.error(
                            ty.span,
                            "`不安全单元<T>` 仅限核心库/分配库或编译器认可模块内部使用（用户直接使用需 M7 支持）",
                            "`不安全单元<T>`/UnsafeCell is restricted to core/alloc library or compiler-approved modules (direct user use requires M7 support)",
                        );
                        return None;
                    }
                    if matches!(base_name, "选项" | "结果") && base_name == "结果" {
                        self.error(
                            ty.span,
                            "泛型 `结果<T, E>` 与 `?` 错误传播需 M4 支持",
                            "generic `结果<T, E>` and `?` error propagation require M4 support",
                        );
                        return None;
                    }
                    if self.generic_structs.contains_key(base_name)
                        || self.generic_enums.contains_key(base_name)
                    {
                        return self.instantiate_type(base_name, &args, ty.span);
                    }
                    if !self.alloc_enabled && is_alloc_type_name(base_name) {
                        self.error(
                            ty.span,
                            format!("类型 '{}' 需要分配库（请勿使用 --无分配库/--仅核心库）", full_path),
                            format!("type '{}' requires the allocation library (do not use --无分配库/--仅核心库)", full_path),
                        );
                    } else {
                        self.error(
                            ty.span,
                            format!("未知泛型类型 '{}'", base_name),
                            format!("unknown generic type '{}'", base_name),
                        );
                    }
                    return None;
                }
                match base_name {
                    "整数" | "int" | "i64" => Some(Ty::I64),
                    "浮点" | "float" | "f64" => Some(Ty::F64),
                    "布尔" | "bool" => Some(Ty::Bool),
                    "字符" | "char" => Some(Ty::Char),
                    "空" | "void" | "null" => Some(Ty::Void),
                    "字符串切片" | "str" => Some(Ty::String),
                    "字符串" | "string" | "String" => {
                        if self.alloc_enabled {
                            Some(Ty::OwnedString)
                        } else {
                            self.error(
                                ty.span,
                                format!("类型 '{full_path}' 需要分配库（堆字符串属于 alloc；核心库仅提供 字符串切片）"),
                                format!("type '{full_path}' requires the allocation library (heap strings belong to alloc; the core library provides only 字符串切片/str)"),
                            );
                            None
                        }
                    }
                    "自我" | "self" => match self_ty {
                        Some(current) => Some(current.clone()),
                        None => {
                            self.error(
                                ty.span,
                                "类型 '自我'/'self' 只能在实现块的方法中使用",
                                "type '自我'/'self' can only be used inside methods of an impl block",
                            );
                            None
                        }
                    },
                    "结果" | "result" | "Result" => {
                        self.error(
                            ty.span,
                            "泛型 `结果<T, E>` 与 `?` 错误传播需 M4 支持",
                            "generic `结果<T, E>` and `?` error propagation require M4 support",
                        );
                        None
                    }
                    "向量" | "数组" | "vec" | "array" | "Vec" => {
                        self.error(
                            ty.span,
                            format!("类型 '{full_path}' 不在 M3 范围内（请使用 列表<T>；数组/向量泛型容器需 M4 支持）"),
                            format!("type '{full_path}' is outside M3 (use 列表<T>; array/vector generic containers require M4 support)"),
                        );
                        None
                    }
                    other if self.known_structs.contains(other) => {
                        Some(Ty::Struct(other.to_string()))
                    }
                    other if self.known_enums.contains(other) => Some(Ty::Enum(other.to_string())),
                    other
                        if self.generic_structs.contains_key(other)
                            || self.generic_enums.contains_key(other) =>
                    {
                        let expected = self
                            .generic_structs
                            .get(other)
                            .map(|d| d.generics.len())
                            .or_else(|| self.generic_enums.get(other).map(|d| d.generics.len()))
                            .unwrap_or(0);
                        self.error(
                            ty.span,
                            format!(
                                "泛型类型 '{}' 需要 {} 个类型实参（例如 {}<整数>）",
                                other, expected, other
                            ),
                            format!(
                                "generic type '{}' expects {} type argument(s) (e.g. {}<整数>)",
                                other, expected, other
                            ),
                        );
                        None
                    }
                    other if !self.alloc_enabled && is_alloc_type_name(other) => {
                        self.error(
                            ty.span,
                            format!("类型 '{}' 需要分配库（请勿使用 --无分配库/--仅核心库）", full_path),
                            format!("type '{}' requires the allocation library (do not use --无分配库/--仅核心库)", full_path),
                        );
                        None
                    }
                    other => {
                        if ty.path.len() > 1 {
                            self.error(
                                ty.span,
                                format!("M3 暂不支持模块路径类型 '{full_path}'（模块系统需 M4/M7 支持）"),
                                format!(
                                    "M3 does not yet support module-path type '{full_path}' (module system requires M4/M7 support)"
                                ),
                            );
                        } else {
                            self.error(
                                ty.span,
                                format!("未知类型 '{other}'"),
                                format!("unknown type '{other}'"),
                            );
                        }
                        None
                    }
                }
            }
        }
    }
}

impl TypeChecker {
    fn check_function(&mut self, task: PendingFunc) -> Option<HirFunc> {
        let PendingFunc {
            func,
            sig,
            symbol,
            self_ty,
            is_drop,
            subst,
            trusted_unsafe,
        } = task;
        self.locals.clear();
        self.scopes.clear();
        self.scopes.push(HashMap::new());
        self.func_name = symbol.clone();
        self.ret_ty = sig.ret.clone();
        self.loop_depth = 0;
        self.current_self = self_ty;
        self.in_drop = is_drop;
        self.type_subst = subst;
        self.trusted_unsafe = trusted_unsafe;

        let mut params = Vec::new();
        for (index, param) in func.params.iter().enumerate() {
            let ty = sig.params.get(index).cloned().unwrap_or(Ty::I64);
            let id = LocalId(index as u32);
            self.locals.push(HirLocal {
                id,
                name: param.name.clone(),
                ty: ty.clone(),
                mutable: false,
                span: param.span,
            });
            params.push(HirParam {
                id,
                name: param.name.clone(),
                ty,
                span: param.span,
            });
            self.scopes[0].entry(param.name.clone()).or_insert(id);
        }

        let body = self.check_block_inner(&func.body, false);
        let locals = std::mem::take(&mut self.locals);

        if let Some(tail) = &body.tail {
            if tail.ty != Ty::Never && sig.ret != Ty::Void && tail.ty != sig.ret {
                let tail_ty = tail.ty.clone();
                self.error(
                    tail.span,
                    format!(
                        "函数 '{}' 的返回类型为 '{}'，但函数体尾表达式类型为 '{}'",
                        symbol,
                        sig.ret.name_zh(),
                        tail_ty.name_zh()
                    ),
                    format!(
                        "function '{}' returns '{}' but its body tail expression has type '{}'",
                        symbol,
                        sig.ret.name_en(),
                        tail_ty.name_en()
                    ),
                );
            } else if sig.ret == Ty::Void && !matches!(tail.ty, Ty::Void | Ty::Never) {
                let tail_ty = tail.ty.clone();
                self.error(
                    tail.span,
                    format!(
                        "函数 '{}' 返回类型为 空，但函数体尾表达式类型为 '{}'",
                        symbol,
                        tail_ty.name_zh()
                    ),
                    format!(
                        "function '{}' returns void but its body tail expression has type '{}'",
                        symbol,
                        tail_ty.name_en()
                    ),
                );
            }
        }

        if sig.ret != Ty::Void && symbol != "主" {
            let has_value = body.tail.as_ref().is_some_and(|tail| tail.ty != Ty::Void);
            if !has_value && !block_always_diverges(&body) {
                self.error(
                    func.span,
                    format!(
                        "函数 '{}' 声明返回 '{}'，但存在未返回值的执行路径",
                        symbol,
                        sig.ret.name_zh()
                    ),
                    format!(
                        "function '{}' returns '{}' but may fall through without a return value",
                        symbol,
                        sig.ret.name_en()
                    ),
                );
            }
        }

        Some(HirFunc {
            name: symbol,
            params,
            ret: sig.ret,
            locals,
            body,
            span: func.span,
        })
    }

    fn check_block(&mut self, block: &Block) -> HirBlock {
        self.check_block_inner(block, true)
    }

    fn check_block_inner(&mut self, block: &Block, new_scope: bool) -> HirBlock {
        if new_scope {
            self.scopes.push(HashMap::new());
        }
        let mut stmts = Vec::new();
        for stmt in &block.stmts {
            match stmt {
                Stmt::Let {
                    name,
                    mutable,
                    ty,
                    init,
                    span,
                } => {
                    let hir_stmt = self.check_let(name, ty.as_ref(), init, *span, *mutable);
                    stmts.push(hir_stmt);
                }
                Stmt::Const {
                    name,
                    ty,
                    init,
                    span,
                } => {
                    let hir_stmt = self.check_let(name, Some(ty), init, *span, false);
                    stmts.push(hir_stmt);
                }
                Stmt::Assign {
                    target,
                    op,
                    value,
                    span,
                } => {
                    let hir_stmt = self.check_assign(target, *op, value, *span);
                    stmts.push(hir_stmt);
                }
                Stmt::Expr(expr) => {
                    let expr = self.check_expr(expr, block.span);
                    stmts.push(HirStmt::Expr(expr));
                }
            }
        }
        let tail = block
            .tail
            .as_ref()
            .map(|expr| Box::new(self.check_expr(expr, block.span)));
        let ty = tail.as_ref().map_or(Ty::Void, |expr| expr.ty.clone());
        if new_scope {
            self.scopes.pop();
        }
        let mut hir_block = HirBlock {
            stmts,
            tail,
            ty,
            span: block.span,
        };
        if hir_block.tail.is_none() && block_always_diverges(&hir_block) {
            hir_block.ty = Ty::Never;
        }
        hir_block
    }

    fn check_let(
        &mut self,
        name: &str,
        annotation: Option<&TypeExpr>,
        init: &Expr,
        span: Span,
        mutable: bool,
    ) -> HirStmt {
        let self_ty = self.current_self.clone();
        let resolved_annotation = annotation.map(|ty| self.resolve_type(ty, self_ty.as_ref()));
        let expected = resolved_annotation.clone().flatten();
        let init_hir = self.check_expr_expected(init, span, expected.as_ref());

        let actual_ty = match resolved_annotation {
            Some(Some(annotated)) => {
                if init_hir.ty != annotated && init_hir.ty != Ty::Never {
                    self.error(
                        span,
                        format!(
                            "变量 '{name}' 的类型标注为 '{}'，但初始化表达式类型为 '{}'",
                            annotated.name_zh(),
                            init_hir.ty.name_zh()
                        ),
                        format!(
                            "variable '{name}' is annotated as '{}' but its initializer has type '{}'",
                            annotated.name_en(),
                            init_hir.ty.name_en()
                        ),
                    );
                }
                annotated
            }
            Some(None) => init_hir.ty.clone(),
            None => {
                let inferred = init_hir.ty.clone();
                if inferred == Ty::Void {
                    self.error(
                        span,
                        format!("不能用空类型表达式初始化变量 '{name}'"),
                        format!("cannot initialize variable '{name}' with a void expression"),
                    );
                }
                inferred
            }
        };

        if self
            .scopes
            .last()
            .is_some_and(|scope| scope.contains_key(name))
        {
            self.error(
                span,
                format!("重复定义变量 '{name}'"),
                format!("duplicate definition of variable '{name}'"),
            );
        }

        let id = LocalId(self.locals.len() as u32);
        self.locals.push(HirLocal {
            id,
            name: name.to_string(),
            ty: actual_ty.clone(),
            mutable,
            span,
        });
        if let Some(scope) = self.scopes.last_mut() {
            scope.insert(name.to_string(), id);
        }

        HirStmt::Let {
            local: id,
            ty: actual_ty,
            init: init_hir,
            span,
        }
    }

    fn check_assign(&mut self, target: &Expr, op: AssignOp, value: &Expr, span: Span) -> HirStmt {
        let target_hir = self.check_expr(target, span);
        let value_hir = self.check_expr(value, span);
        self.check_assignable(&target_hir, span);
        let mut hir_op = None;
        if !matches!(op, AssignOp::Assign) {
            let op_name = match op {
                AssignOp::Add => "+",
                AssignOp::Sub => "-",
                AssignOp::Mul => "*",
                AssignOp::Div => "/",
                AssignOp::Rem => "%",
                AssignOp::Assign => "=",
            };
            match (&target_hir.ty, &value_hir.ty) {
                (Ty::I64, Ty::I64) => {
                    hir_op = Some(match op {
                        AssignOp::Add => HirBinaryOp::Add,
                        AssignOp::Sub => HirBinaryOp::Sub,
                        AssignOp::Mul => HirBinaryOp::Mul,
                        AssignOp::Div => HirBinaryOp::Div,
                        AssignOp::Rem => HirBinaryOp::Rem,
                        AssignOp::Assign => unreachable!(),
                    });
                }
                (Ty::F64, Ty::F64) if !matches!(op, AssignOp::Rem) => {
                    hir_op = Some(match op {
                        AssignOp::Add => HirBinaryOp::Add,
                        AssignOp::Sub => HirBinaryOp::Sub,
                        AssignOp::Mul => HirBinaryOp::Mul,
                        AssignOp::Div => HirBinaryOp::Div,
                        _ => unreachable!(),
                    });
                }
                (t, v) => {
                    if t == v && matches!(t, Ty::F64) && matches!(op, AssignOp::Rem) {
                        self.error(
                            span,
                            "浮点类型不支持取余赋值 '%='",
                            "float types do not support remainder assignment '%='",
                        );
                    } else {
                        self.error(
                            span,
                            format!(
                                "复合赋值运算符 '{op_name}=' 需要两侧为相同类型的整数或浮点操作数，实际为 '{}' 和 '{}'",
                                target_hir.ty.name_zh(),
                                value_hir.ty.name_zh()
                            ),
                            format!(
                                "compound assignment operator '{op_name}=' requires matching integer or float operands, found '{}' and '{}'",
                                target_hir.ty.name_en(),
                                value_hir.ty.name_en()
                            ),
                        );
                    }
                    hir_op = Some(match op {
                        AssignOp::Add => HirBinaryOp::Add,
                        AssignOp::Sub => HirBinaryOp::Sub,
                        AssignOp::Mul => HirBinaryOp::Mul,
                        AssignOp::Div => HirBinaryOp::Div,
                        AssignOp::Rem => HirBinaryOp::Rem,
                        AssignOp::Assign => unreachable!(),
                    });
                }
            }
        } else if target_hir.ty != value_hir.ty && value_hir.ty != Ty::Never {
            self.error(
                span,
                format!(
                    "赋值类型不匹配：目标类型为 '{}'，右值类型为 '{}'",
                    target_hir.ty.name_zh(),
                    value_hir.ty.name_zh()
                ),
                format!(
                    "assignment type mismatch: target has type '{}' but value has type '{}'",
                    target_hir.ty.name_en(),
                    value_hir.ty.name_en()
                ),
            );
        }
        HirStmt::Assign {
            target: target_hir,
            op: hir_op,
            value: value_hir,
            span,
        }
    }

    fn check_assignable(&mut self, target: &HirExpr, span: Span) {
        match &target.kind {
            HirExprKind::Local(id) => {
                let (mutable, name) = self
                    .locals
                    .get(id.0 as usize)
                    .map(|l| (l.mutable, l.name.clone()))
                    .unwrap_or((false, "<局部变量>".to_string()));
                if !mutable {
                    self.error(
                        span,
                        format!("不能给不可变变量 '{name}' 赋值（常量/参数/模式绑定不可变）"),
                        format!(
                            "cannot assign to immutable variable '{name}' (constants, parameters and pattern bindings are immutable)"
                        ),
                    );
                }
            }
            HirExprKind::Deref { expr } => match &expr.ty {
                Ty::Ref(_, true) => {}
                Ty::Ref(_, false) => self.error(
                    span,
                    "不能通过不可变引用赋值（需要 可变引用<T>）",
                    "cannot assign through an immutable reference (a mutable reference is required)",
                ),
                _ => self.error(
                    span,
                    "赋值目标解引用必须作用于引用类型",
                    "dereference in assignment target must operate on a reference",
                ),
            },
            HirExprKind::Field { base, .. } | HirExprKind::TupleField { base, .. } => {
                match &base.ty {
                    Ty::Ref(_, true) => {}
                    Ty::Ref(_, false) => self.error(
                        span,
                        "不能通过不可变引用修改字段",
                        "cannot mutate a field through an immutable reference",
                    ),
                    _ => self.check_assignable(base, span),
                }
            }
            _ => self.error(
                span,
                "赋值目标必须是可变的变量、字段或解引用",
                "assignment target must be a mutable variable, field, or dereference",
            ),
        }
    }

    fn lookup_local(&self, name: &str) -> Option<LocalId> {
        for scope in self.scopes.iter().rev() {
            if let Some(id) = scope.get(name) {
                return Some(*id);
            }
        }
        None
    }

    fn local_ty(&self, id: LocalId) -> Ty {
        self.locals
            .get(id.0 as usize)
            .map_or(Ty::I64, |local| local.ty.clone())
    }

    fn dummy(&self, span: Span, ty: Ty) -> HirExpr {
        HirExpr {
            kind: HirExprKind::IntLit(0),
            ty,
            span,
        }
    }

    fn unit_variant(&self, ty: &Ty, variant_name: &str) -> Option<(String, u32)> {
        let Ty::Enum(enum_name) = ty else {
            return None;
        };
        let variants = self.enum_variants.get(enum_name)?;
        variants
            .iter()
            .enumerate()
            .find(|(_, (name, fields, _))| name == variant_name && fields.is_empty())
            .map(|(index, _)| (enum_name.clone(), index as u32))
    }

    fn check_expr(&mut self, expr: &Expr, fallback: Span) -> HirExpr {
        match expr {
            Expr::IntLit(value) => HirExpr {
                kind: HirExprKind::IntLit(*value),
                ty: Ty::I64,
                span: fallback,
            },
            Expr::FloatLit(value) => HirExpr {
                kind: HirExprKind::FloatLit(*value),
                ty: Ty::F64,
                span: fallback,
            },
            Expr::StringLit(value) => HirExpr {
                kind: HirExprKind::StringLit(value.clone()),
                ty: Ty::String,
                span: fallback,
            },
            Expr::CharLit(value) => HirExpr {
                kind: HirExprKind::CharLit(*value),
                ty: Ty::Char,
                span: fallback,
            },
            Expr::BoolLit(value) => HirExpr {
                kind: HirExprKind::BoolLit(*value),
                ty: Ty::Bool,
                span: fallback,
            },
            Expr::Null => HirExpr {
                kind: HirExprKind::Null,
                ty: Ty::Void,
                span: fallback,
            },
            Expr::Ident(name) => {
                if let Some(id) = self.lookup_local(name) {
                    let ty = self.local_ty(id);
                    return HirExpr {
                        kind: HirExprKind::Local(id),
                        ty,
                        span: fallback,
                    };
                }
                if let Some(ty) = self.globals.get(name).cloned() {
                    return HirExpr {
                        kind: HirExprKind::Global(name.clone()),
                        ty,
                        span: fallback,
                    };
                }
                // 允许唯一枚举的单元变体裸名写法。
                let mut found: Option<(String, u32, Ty)> = None;
                let mut matches = 0usize;
                for (enum_name, variants) in &self.enum_variants {
                    for (index, (vname, fields, _)) in variants.iter().enumerate() {
                        if vname == name && fields.is_empty() {
                            matches += 1;
                            found = Some((
                                enum_name.clone(),
                                index as u32,
                                Ty::Enum(enum_name.clone()),
                            ));
                        }
                    }
                }
                if matches == 1 {
                    let (enum_name, index, ty) = found.unwrap();
                    return HirExpr {
                        kind: HirExprKind::EnumLit {
                            enum_name,
                            variant: name.clone(),
                            variant_index: index,
                            fields: Vec::new(),
                        },
                        ty,
                        span: fallback,
                    };
                }
                self.error(
                    fallback,
                    format!("未定义变量 '{name}'"),
                    format!("undefined variable '{name}'"),
                );
                self.dummy(fallback, Ty::I64)
            }
            Expr::Path { segments, span } => {
                let joined = segments.join("::");
                if let Some(ty) = self.globals.get(&joined).cloned() {
                    return HirExpr {
                        kind: HirExprKind::Global(joined),
                        ty,
                        span: *span,
                    };
                }
                if segments.len() >= 2 {
                    let enum_name = segments[segments.len() - 2].clone();
                    let variant_name = segments[segments.len() - 1].clone();
                    if let Some(variants) = self.enum_variants.get(&enum_name).cloned() {
                        if let Some((index, (_, fields, _))) = variants
                            .iter()
                            .enumerate()
                            .find(|(_, (name, _, _))| name == &variant_name)
                        {
                            if fields.is_empty() {
                                return HirExpr {
                                    kind: HirExprKind::EnumLit {
                                        enum_name: enum_name.clone(),
                                        variant: variant_name,
                                        variant_index: index as u32,
                                        fields: Vec::new(),
                                    },
                                    ty: Ty::Enum(enum_name),
                                    span: *span,
                                };
                            }
                            self.error(
                                *span,
                                format!(
                                    "枚举变体 '{enum_name}::{variant_name}' 需要 {} 个载荷参数",
                                    fields.len()
                                ),
                                format!(
                                    "enum variant '{enum_name}::{variant_name}' requires {} payload argument(s)",
                                    fields.len()
                                ),
                            );
                            return self.dummy(*span, Ty::Enum(enum_name));
                        }
                        self.error(
                            *span,
                            format!("枚举 '{enum_name}' 没有变体 '{variant_name}'"),
                            format!("enum '{enum_name}' has no variant '{variant_name}'"),
                        );
                        return self.dummy(*span, Ty::Enum(enum_name));
                    }
                }
                self.error(
                    *span,
                    format!("未定义变量或路径 '{joined}'"),
                    format!("undefined variable or path '{joined}'"),
                );
                self.dummy(*span, Ty::I64)
            }
            Expr::Unary { op, expr, span } => self.check_unary(*op, expr, *span),
            Expr::Binary { op, lhs, rhs, span } => self.check_binary(*op, lhs, rhs, *span),
            Expr::Call { callee, args, span } => self.check_call(callee, args, *span, None),
            Expr::MethodCall {
                receiver,
                method,
                args,
                span,
            } => self.check_method_call(receiver, method, args, *span),
            Expr::Field { base, field, span } => {
                let base_hir = self.check_expr(base, *span);
                let mut ty = base_hir.ty.clone();
                while let Ty::Ref(inner, _) = ty {
                    ty = *inner;
                }
                match &ty {
                    Ty::Struct(name) => {
                        let Some(fields) = self.struct_fields.get(name).cloned() else {
                            return self.dummy(*span, Ty::I64);
                        };
                        if let Some((index, (_, field_ty))) = fields
                            .iter()
                            .enumerate()
                            .find(|(_, (fname, _))| fname == field)
                        {
                            let field_ty = field_ty.clone();
                            HirExpr {
                                kind: HirExprKind::Field {
                                    base: Box::new(base_hir),
                                    name: field.clone(),
                                    index: index as u32,
                                },
                                ty: field_ty,
                                span: *span,
                            }
                        } else {
                            self.error(
                                *span,
                                format!("结构体 '{name}' 没有字段 '{field}'"),
                                format!("struct '{name}' has no field '{field}'"),
                            );
                            self.dummy(*span, Ty::I64)
                        }
                    }
                    other => {
                        self.error(
                            *span,
                            format!(
                                "字段访问需要结构体（或结构体引用），实际为 '{}'",
                                other.name_zh()
                            ),
                            format!(
                                "field access requires a struct (or reference to struct), found '{}'",
                                other.name_en()
                            ),
                        );
                        self.dummy(*span, Ty::I64)
                    }
                }
            }
            Expr::TupleIndex { base, index, span } => {
                let base_hir = self.check_expr(base, *span);
                let mut ty = base_hir.ty.clone();
                while let Ty::Ref(inner, _) = ty {
                    ty = *inner;
                }
                match &ty {
                    Ty::Tuple(elems) => {
                        if let Some(elem) = elems.get(*index as usize).cloned() {
                            HirExpr {
                                kind: HirExprKind::TupleField {
                                    base: Box::new(base_hir),
                                    index: *index,
                                },
                                ty: elem,
                                span: *span,
                            }
                        } else {
                            self.error(
                                *span,
                                format!("元组下标 {} 越界（元组长度为 {}）", index, elems.len()),
                                format!(
                                    "tuple index {} is out of range for tuple of length {}",
                                    index,
                                    elems.len()
                                ),
                            );
                            self.dummy(*span, Ty::I64)
                        }
                    }
                    other => {
                        self.error(
                            *span,
                            format!(
                                "元组下标访问需要元组（或元组引用），实际为 '{}'",
                                other.name_zh()
                            ),
                            format!(
                                "tuple index access requires a tuple (or reference to tuple), found '{}'",
                                other.name_en()
                            ),
                        );
                        self.dummy(*span, Ty::I64)
                    }
                }
            }
            Expr::Tuple { elems, span } => {
                let checked: Vec<HirExpr> = elems
                    .iter()
                    .map(|elem| self.check_expr(elem, *span))
                    .collect();
                let tys = checked.iter().map(|e| e.ty.clone()).collect();
                HirExpr {
                    kind: HirExprKind::Tuple { elems: checked },
                    ty: Ty::Tuple(tys),
                    span: *span,
                }
            }
            Expr::StructLit { name, fields, span } => self.check_struct_lit(name, fields, *span),
            Expr::MacroCall { name, args, span } => self.check_macro(name, args, *span),
            Expr::Generic {
                segments,
                type_args,
                span,
            } => self.check_generic_expr(segments, type_args, *span),
            Expr::NamedArg { name, value, span } => {
                let _ = self.check_expr(value, *span);
                self.error(
                    *span,
                    format!("命名实参 '{name}' 只能用于 格式!/format! 或 打印!/print! 宏"),
                    format!("named argument '{name}' is only valid in 格式!/format! or 打印!/print! macros"),
                );
                self.dummy(*span, Ty::I64)
            }
            Expr::Paren { inner, span } => self.check_expr(inner, *span),
            Expr::Block(block) => {
                let block = self.check_block(block);
                let ty = block.ty.clone();
                let span = block.span;
                HirExpr {
                    kind: HirExprKind::Block(block),
                    ty,
                    span,
                }
            }
            Expr::If {
                cond,
                then_block,
                else_branch,
                span,
            } => self.check_if(cond, then_block, else_branch.as_deref(), *span),
            Expr::While { cond, body, span } => {
                let cond_hir = self.check_expr(cond, *span);
                if cond_hir.ty != Ty::Bool {
                    self.error(
                        *span,
                        format!(
                            "当循环的条件必须是布尔类型，实际为 '{}'",
                            cond_hir.ty.name_zh()
                        ),
                        format!(
                            "while loop condition must be bool, found '{}'",
                            cond_hir.ty.name_en()
                        ),
                    );
                }
                self.loop_depth += 1;
                let body = self.check_block(body);
                self.loop_depth -= 1;
                HirExpr {
                    kind: HirExprKind::While {
                        cond: Box::new(cond_hir),
                        body,
                    },
                    ty: Ty::Void,
                    span: *span,
                }
            }
            Expr::For {
                var,
                iter,
                body,
                span,
            } => self.check_for(var, iter, body, *span),
            Expr::Match {
                scrutinee,
                arms,
                span,
            } => self.check_match(scrutinee, arms, *span),
            Expr::Return { value, span } => {
                let value = value.as_ref().map(|v| self.check_expr(v, *span));
                match (&value, self.ret_ty.clone()) {
                    (Some(v), Ty::Void) => {
                        self.error(
                            *span,
                            format!(
                                "函数 '{}' 返回类型为 空，不能返回 '{}' 类型的值",
                                self.func_name,
                                v.ty.name_zh()
                            ),
                            format!(
                                "function '{}' returns void and cannot return a value of type '{}'",
                                self.func_name,
                                v.ty.name_en()
                            ),
                        );
                    }
                    (Some(v), expected) if v.ty != expected && v.ty != Ty::Never => {
                        self.error(
                            *span,
                            format!(
                                "返回类型不匹配：函数 '{}' 返回 '{}'，实际为 '{}'",
                                self.func_name,
                                expected.name_zh(),
                                v.ty.name_zh()
                            ),
                            format!(
                                "return type mismatch: function '{}' returns '{}' but got '{}'",
                                self.func_name,
                                expected.name_en(),
                                v.ty.name_en()
                            ),
                        );
                    }
                    (None, expected) if expected != Ty::Void => {
                        self.error(
                            *span,
                            format!(
                                "返回类型不匹配：函数 '{}' 返回 '{}'，返回语句缺少值",
                                self.func_name,
                                expected.name_zh()
                            ),
                            format!(
                                "return type mismatch: function '{}' returns '{}' but the return statement has no value",
                                self.func_name,
                                expected.name_en()
                            ),
                        );
                    }
                    _ => {}
                }
                HirExpr {
                    kind: HirExprKind::Return {
                        value: value.map(Box::new),
                    },
                    ty: Ty::Never,
                    span: *span,
                }
            }
            Expr::Break { value, span } => {
                if self.loop_depth == 0 {
                    self.error(
                        *span,
                        "跳出 只能在循环内使用",
                        "break can only be used inside a loop",
                    );
                }
                if let Some(value) = value {
                    let checked = self.check_expr(value, *span);
                    self.error(
                        *span,
                        format!("M2 暂不支持带值的跳出（值类型 '{}'）", checked.ty.name_zh()),
                        format!(
                            "M2 does not yet support break with a value (value type '{}')",
                            checked.ty.name_en()
                        ),
                    );
                }
                HirExpr {
                    kind: HirExprKind::Break,
                    ty: Ty::Never,
                    span: *span,
                }
            }
            Expr::Continue { span } => {
                if self.loop_depth == 0 {
                    self.error(
                        *span,
                        "继续 只能在循环内使用",
                        "continue can only be used inside a loop",
                    );
                }
                HirExpr {
                    kind: HirExprKind::Continue,
                    ty: Ty::Never,
                    span: *span,
                }
            }
        }
    }
}

impl TypeChecker {
    fn check_unary(&mut self, op: UnaryOp, expr: &Expr, span: Span) -> HirExpr {
        match op {
            UnaryOp::Ref | UnaryOp::MutRef => {
                let inner = self.check_expr(expr, span);
                let mutable = matches!(op, UnaryOp::MutRef);
                if !is_borrow_place(&inner) && !self.allow_temp_borrow {
                    self.error(
                        span,
                        "只能对变量、字段或解引用取引用（不能借用临时值）",
                        "can only borrow a variable, field, or dereference (cannot borrow a temporary)",
                    );
                }
                if mutable {
                    if let HirExprKind::Global(name) = &inner.kind {
                        self.error(
                            span,
                            format!("不能可变借用只读全局项 '{name}'"),
                            format!("cannot mutably borrow read-only global item '{name}'"),
                        );
                    }
                }
                let ty = Ty::Ref(Box::new(inner.ty.clone()), mutable);
                HirExpr {
                    kind: HirExprKind::BorrowExpr {
                        target: Box::new(inner),
                        mutable,
                    },
                    ty,
                    span,
                }
            }
            UnaryOp::Deref => {
                let inner = self.check_expr(expr, span);
                match &inner.ty {
                    Ty::Ref(inner_ty, _) => {
                        let ty = (**inner_ty).clone();
                        HirExpr {
                            kind: HirExprKind::Deref {
                                expr: Box::new(inner),
                            },
                            ty,
                            span,
                        }
                    }
                    other => {
                        self.error(
                            span,
                            format!("解引用需要引用类型，实际为 '{}'", other.name_zh()),
                            format!(
                                "dereference requires a reference type, found '{}'",
                                other.name_en()
                            ),
                        );
                        self.dummy(span, Ty::I64)
                    }
                }
            }
            UnaryOp::Neg => {
                let inner = self.check_expr(expr, span);
                match &inner.ty {
                    Ty::I64 | Ty::F64 => {
                        let ty = inner.ty.clone();
                        HirExpr {
                            kind: HirExprKind::Unary {
                                op: HirUnaryOp::Neg,
                                expr: Box::new(inner),
                            },
                            ty,
                            span,
                        }
                    }
                    other => {
                        self.error(
                            span,
                            format!(
                                "一元 '-' 需要整数类型或浮点类型，实际为 '{}'",
                                other.name_zh()
                            ),
                            format!(
                                "unary '-' requires an integer or float, found '{}'",
                                other.name_en()
                            ),
                        );
                        self.dummy(span, Ty::I64)
                    }
                }
            }
            UnaryOp::Not => {
                let inner = self.check_expr(expr, span);
                if inner.ty != Ty::Bool {
                    self.error(
                        span,
                        format!(
                            "逻辑非 '非'/'not' 需要布尔类型，实际为 '{}'",
                            inner.ty.name_zh()
                        ),
                        format!(
                            "logical '非'/'not' requires bool, found '{}'",
                            inner.ty.name_en()
                        ),
                    );
                }
                HirExpr {
                    kind: HirExprKind::Unary {
                        op: HirUnaryOp::Not,
                        expr: Box::new(inner),
                    },
                    ty: Ty::Bool,
                    span,
                }
            }
        }
    }

    fn check_generic_expr(
        &mut self,
        segments: &[String],
        type_args: &[TypeExpr],
        span: Span,
    ) -> HirExpr {
        let explicit = self.resolve_type_args(type_args);
        if segments.len() == 2 {
            let base = canonical_type_name(&segments[0]);
            if self.generic_enums.contains_key(base) {
                let variant_name = &segments[1];
                if let Some(template) = self.generic_enums.get(base).cloned() {
                    if let Some(variant) =
                        template.variants.iter().find(|v| v.name == *variant_name)
                    {
                        if variant.fields.is_empty() && !variant.is_tuple {
                            if let Some(Ty::Enum(concrete)) =
                                self.instantiate_type(base, &explicit, span)
                            {
                                if let Some(variants) = self.enum_variants.get(&concrete).cloned() {
                                    if let Some((index, _)) = variants
                                        .iter()
                                        .enumerate()
                                        .find(|(_, (name, _, _))| name == variant_name)
                                    {
                                        return HirExpr {
                                            kind: HirExprKind::EnumLit {
                                                enum_name: concrete.clone(),
                                                variant: variant_name.clone(),
                                                variant_index: index as u32,
                                                fields: Vec::new(),
                                            },
                                            ty: Ty::Enum(concrete.clone()),
                                            span,
                                        };
                                    }
                                }
                            }
                            return self.dummy(span, Ty::I64);
                        }
                    }
                }
            }
        }
        self.error(
            span,
            "泛型路径表达式只能用于调用关联函数或宏（M3）",
            "generic path expressions are only valid when calling associated functions or macros (M3)",
        );
        self.dummy(span, Ty::I64)
    }

    fn check_binary(&mut self, op: BinaryOp, lhs: &Expr, rhs: &Expr, span: Span) -> HirExpr {
        let lhs_hir = self.check_expr(lhs, span);
        let rhs_hir = self.check_expr(rhs, span);
        if self.in_drop
            && matches!(
                op,
                BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div | BinaryOp::Rem
            )
        {
            self.error(
                span,
                format!(
                    "析构方法内禁止可能恐慌的算术运算 '{}'（请使用 +%/-%/*% 等放宽运算）",
                    op_symbol(op)
                ),
                format!(
                    "checked arithmetic '{}' is forbidden inside 析构/Drop (use wrapping +%/-%/*% instead)",
                    op_symbol(op)
                ),
            );
        }
        if self.in_drop && matches!(op, BinaryOp::Shl | BinaryOp::Shr) {
            self.error(
                span,
                "析构方法内禁止可能恐慌的移位运算（请使用 <<%）",
                "potentially panicking shift is forbidden inside 析构/Drop (use <<% instead)",
            );
        }
        let (hir_op, result_ty) = match op {
            BinaryOp::Or => {
                self.require_bool(&lhs_hir, &rhs_hir, op, span);
                (HirBinaryOp::Or, Ty::Bool)
            }
            BinaryOp::And => {
                self.require_bool(&lhs_hir, &rhs_hir, op, span);
                (HirBinaryOp::And, Ty::Bool)
            }
            BinaryOp::Eq | BinaryOp::Ne => {
                let equal = lhs_hir.ty == rhs_hir.ty;
                let comparable = matches!(
                    lhs_hir.ty,
                    Ty::I64
                        | Ty::F64
                        | Ty::Bool
                        | Ty::Char
                        | Ty::String
                        | Ty::OwnedString
                        | Ty::Struct(_)
                        | Ty::Enum(_)
                );
                if !equal || !comparable {
                    self.error(
                        span,
                        format!(
                            "运算符 '{}' 两侧类型必须相同且为整数、浮点、布尔、字符或字符串，实际为 '{}' 和 '{}'",
                            op_symbol(op),
                            lhs_hir.ty.name_zh(),
                            rhs_hir.ty.name_zh()
                        ),
                        format!(
                            "operator '{}' requires both operands to have the same comparable type (integer, float, bool, char, or string), found '{}' and '{}'",
                            op_symbol(op),
                            lhs_hir.ty.name_en(),
                            rhs_hir.ty.name_en()
                        ),
                    );
                }
                // 字符串比较按内容进行，而不是比较 {ptr,len} 的指针值。
                if equal
                    && matches!(
                        lhs_hir.ty,
                        Ty::String | Ty::OwnedString | Ty::Struct(_) | Ty::Enum(_)
                    )
                {
                    let ty = lhs_hir.ty.clone();
                    let eq = self.build_eq_expr(lhs_hir, rhs_hir, &ty, span);
                    let kind = if matches!(op, BinaryOp::Ne) {
                        HirExprKind::Unary {
                            op: HirUnaryOp::Not,
                            expr: Box::new(eq),
                        }
                    } else {
                        eq.kind
                    };
                    return HirExpr {
                        kind,
                        ty: Ty::Bool,
                        span,
                    };
                }
                let hir_op = if matches!(op, BinaryOp::Eq) {
                    HirBinaryOp::Eq
                } else {
                    HirBinaryOp::Ne
                };
                (hir_op, Ty::Bool)
            }
            BinaryOp::Lt | BinaryOp::Gt | BinaryOp::Le | BinaryOp::Ge => {
                let both_ok =
                    lhs_hir.ty == rhs_hir.ty && matches!(lhs_hir.ty, Ty::I64 | Ty::F64 | Ty::Char);
                if !both_ok {
                    self.error(
                        span,
                        format!(
                            "比较运算符 '{}' 需要两个整数、浮点或字符操作数，实际为 '{}' 和 '{}'",
                            op_symbol(op),
                            lhs_hir.ty.name_zh(),
                            rhs_hir.ty.name_zh()
                        ),
                        format!(
                            "comparison operator '{}' requires two integers, floats, or chars, found '{}' and '{}'",
                            op_symbol(op),
                            lhs_hir.ty.name_en(),
                            rhs_hir.ty.name_en()
                        ),
                    );
                }
                (map_int_op(op), Ty::Bool)
            }
            BinaryOp::BitOr
            | BinaryOp::BitXor
            | BinaryOp::BitAnd
            | BinaryOp::Shl
            | BinaryOp::Shr
            | BinaryOp::ShlPercent => {
                if lhs_hir.ty != Ty::I64 || rhs_hir.ty != Ty::I64 {
                    self.error(
                        span,
                        format!(
                            "运算符 '{}' 需要两个整数操作数，实际为 '{}' 和 '{}'",
                            op_symbol(op),
                            lhs_hir.ty.name_zh(),
                            rhs_hir.ty.name_zh()
                        ),
                        format!(
                            "operator '{}' requires two integer operands, found '{}' and '{}'",
                            op_symbol(op),
                            lhs_hir.ty.name_en(),
                            rhs_hir.ty.name_en()
                        ),
                    );
                }
                (map_int_op(op), Ty::I64)
            }
            BinaryOp::AddPercent
            | BinaryOp::AddPipe
            | BinaryOp::SubPercent
            | BinaryOp::SubPipe
            | BinaryOp::MulPercent
            | BinaryOp::MulPipe => {
                if lhs_hir.ty != Ty::I64 || rhs_hir.ty != Ty::I64 {
                    self.error(
                        span,
                        format!(
                            "放宽/饱和运算符 '{}' 需要两个整数操作数，实际为 '{}' 和 '{}'",
                            op_symbol(op),
                            lhs_hir.ty.name_zh(),
                            rhs_hir.ty.name_zh()
                        ),
                        format!(
                            "wrapping/saturating operator '{}' requires two integer operands, found '{}' and '{}'",
                            op_symbol(op),
                            lhs_hir.ty.name_en(),
                            rhs_hir.ty.name_en()
                        ),
                    );
                }
                (map_int_op(op), Ty::I64)
            }
            BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div | BinaryOp::Rem => {
                match (&lhs_hir.ty, &rhs_hir.ty) {
                    (Ty::I64, Ty::I64) => (map_int_op(op), Ty::I64),
                    (Ty::F64, Ty::F64) if !matches!(op, BinaryOp::Rem) => (map_int_op(op), Ty::F64),
                    (Ty::F64, Ty::F64) => {
                        self.error(
                            span,
                            "浮点类型不支持取余运算符 '%'",
                            "float types do not support the remainder operator '%'",
                        );
                        (map_int_op(op), Ty::F64)
                    }
                    (l, r) => {
                        self.error(
                            span,
                            format!(
                                "运算符 '{}' 需要两个整数操作数，实际为 '{}' 和 '{}'",
                                op_symbol(op),
                                l.name_zh(),
                                r.name_zh()
                            ),
                            format!(
                                "operator '{}' requires two integer operands, found '{}' and '{}'",
                                op_symbol(op),
                                l.name_en(),
                                r.name_en()
                            ),
                        );
                        (map_int_op(op), Ty::I64)
                    }
                }
            }
        };

        HirExpr {
            kind: HirExprKind::Binary {
                op: hir_op,
                lhs: Box::new(lhs_hir),
                rhs: Box::new(rhs_hir),
            },
            ty: result_ty,
            span,
        }
    }

    fn require_bool(&mut self, lhs: &HirExpr, rhs: &HirExpr, op: BinaryOp, span: Span) {
        if lhs.ty != Ty::Bool || rhs.ty != Ty::Bool {
            self.error(
                span,
                format!(
                    "逻辑运算符 '{}' 需要两个布尔操作数，实际为 '{}' 和 '{}'",
                    op_symbol(op),
                    lhs.ty.name_zh(),
                    rhs.ty.name_zh()
                ),
                format!(
                    "logical operator '{}' requires two bool operands, found '{}' and '{}'",
                    op_symbol(op),
                    lhs.ty.name_en(),
                    rhs.ty.name_en()
                ),
            );
        }
    }

    /// 带期望类型检查表达式（用于泛型关联函数/结构体字面量推断）。
    fn check_expr_expected(
        &mut self,
        expr: &Expr,
        fallback: Span,
        expected: Option<&Ty>,
    ) -> HirExpr {
        match expr {
            Expr::Call { callee, args, span } => self.check_call(callee, args, *span, expected),
            Expr::StructLit { name, fields, span } => {
                self.check_struct_lit_expected(name, fields, *span, expected)
            }
            Expr::Paren { inner, span } => self.check_expr_expected(inner, *span, expected),
            _ => self.check_expr(expr, fallback),
        }
    }

    /// 结构体字面量：若写了泛型基名（`列表 { ... }`），从期望类型/当前 `self` 推断具体实例。
    fn check_struct_lit_expected(
        &mut self,
        name: &str,
        fields: &[li_parser::FieldInit],
        span: Span,
        expected: Option<&Ty>,
    ) -> HirExpr {
        if !name.contains("::")
            && !self.struct_fields.contains_key(name)
            && !self.known_structs.contains(name)
        {
            let mut candidates: Vec<String> = Vec::new();
            if let Some(Ty::Struct(concrete)) = expected {
                candidates.push(concrete.clone());
            }
            if let Some(Ty::Struct(concrete)) = &self.current_self {
                candidates.push(concrete.clone());
            }
            if let Ty::Struct(concrete) = &self.ret_ty {
                candidates.push(concrete.clone());
            }
            for concrete in candidates {
                let base = concrete.split('<').next().unwrap_or("");
                if base == canonical_type_name(name) && self.struct_fields.contains_key(&concrete) {
                    return self.check_struct_lit(&concrete, fields, span);
                }
            }
        }
        self.check_struct_lit(name, fields, span)
    }

    fn check_call(
        &mut self,
        callee: &Expr,
        args: &[Expr],
        span: Span,
        expected: Option<&Ty>,
    ) -> HirExpr {
        match extract_callee(callee) {
            Callee::Generic {
                segments,
                type_args,
            } => {
                let explicit = self.resolve_type_args(&type_args);
                if segments.len() == 1 {
                    return self.check_named_call(
                        &segments[0],
                        Some(explicit),
                        args,
                        span,
                        expected,
                    );
                }
                self.check_assoc_call(&segments, Some(explicit), args, span, expected)
            }
            Callee::Path(segments) => {
                if segments.len() == 1 {
                    return self.check_named_call(&segments[0], None, args, span, expected);
                }
                let joined = segments.join("::");
                let base = canonical_type_name(&segments[0]);
                if self.funcs.contains_key(&joined) {
                    return self.check_direct_call(&joined, None, args, span);
                }
                if segments.len() >= 2 && self.generic_structs.contains_key(base)
                    || self.generic_enums.contains_key(base)
                {
                    if self.generic_enums.contains_key(base) && segments.len() == 2 {
                        return self.check_generic_enum_ctor(base, &segments[1], None, args, span);
                    }
                    if self.generic_structs.contains_key(base) {
                        return self.check_assoc_call(&segments, None, args, span, expected);
                    }
                }
                if segments.len() >= 2
                    && !self.funcs.contains_key(&joined)
                    && self
                        .enum_variants
                        .contains_key(&segments[segments.len() - 2])
                {
                    let enum_name = segments[segments.len() - 2].clone();
                    let variant_name = segments[segments.len() - 1].clone();
                    return self.check_enum_ctor(&enum_name, &variant_name, args, span);
                }
                self.check_direct_call(&joined, None, args, span)
            }
            Callee::Ident(name) => self.check_named_call(&name, None, args, span, expected),
            Callee::Other => {
                for arg in args {
                    let _ = self.check_expr(arg, span);
                }
                self.error(
                    span,
                    "M3 不支持间接函数调用或闭包调用（只支持直接调用函数名与 类型::方法 路径；闭包需 M4 支持）",
                    "M3 does not support indirect or closure calls (only direct function names and 类型::方法 paths are supported; closures require M4 support)",
                );
                self.dummy(span, Ty::I64)
            }
        }
    }

    fn resolve_type_args(&mut self, type_args: &[TypeExpr]) -> Vec<Ty> {
        let self_ty = self.current_self.clone();
        let mut out = Vec::new();
        for ty in type_args {
            if let Some(resolved) = self.resolve_type(ty, self_ty.as_ref()) {
                out.push(resolved);
            }
        }
        out
    }

    fn check_named_call(
        &mut self,
        name: &str,
        explicit: Option<Vec<Ty>>,
        args: &[Expr],
        span: Span,
        expected: Option<&Ty>,
    ) -> HirExpr {
        if name == "范围" || name == "range" {
            self.error(
                span,
                "范围(...) 只能用于 对于 循环",
                "范围(...) can only be used in a 对于/for loop",
            );
            for arg in args {
                let _ = self.check_expr(arg, span);
            }
            return self.dummy(span, Ty::I64);
        }
        if name.starts_with("__内建_") || name.starts_with("__li_") {
            return self.check_intrinsic(name, explicit, args, span, expected);
        }
        if matches!(
            name,
            "分配" | "释放" | "alloc" | "free" | "malloc" | "new" | "delete"
        ) {
            for arg in args {
                let _ = self.check_expr(arg, span);
            }
            self.error(
                span,
                format!(
                    "M3 堆分配统一通过分配库与内建分配器接口完成；不支持直接调用 '{name}'"
                ),
                format!(
                    "M3 heap allocation is performed through the allocation library and the built-in allocator interface; direct call to '{name}' is not supported"
                ),
            );
            return self.dummy(span, Ty::I64);
        }
        if self.generic_funcs.contains_key(name) {
            return self.check_generic_func_call(name, explicit, args, span, expected);
        }
        self.check_direct_call(name, explicit, args, span)
    }

    fn check_generic_func_call(
        &mut self,
        name: &str,
        explicit: Option<Vec<Ty>>,
        args: &[Expr],
        span: Span,
        expected: Option<&Ty>,
    ) -> HirExpr {
        let Some(template) = self.generic_funcs.get(name).cloned() else {
            return self.dummy(span, Ty::I64);
        };
        let mut checked_args = Vec::new();
        for arg in args {
            checked_args.push(self.check_expr(arg, span));
        }
        let generic_names: HashSet<String> =
            template.generics.iter().map(|p| p.name.clone()).collect();
        let mut subst: HashMap<String, Ty> = HashMap::new();
        if let Some(explicit) = explicit {
            if explicit.len() == template.generics.len() {
                for (param, ty) in template.generics.iter().zip(explicit) {
                    subst.insert(param.name.clone(), ty);
                }
            } else {
                self.error(
                    span,
                    format!(
                        "泛型函数 '{}' 需要 {} 个类型实参，实际提供 {} 个",
                        name,
                        template.generics.len(),
                        explicit.len()
                    ),
                    format!(
                        "generic function '{}' expects {} type argument(s) but {} were provided",
                        name,
                        template.generics.len(),
                        explicit.len()
                    ),
                );
            }
        }
        for (param, arg) in template.params.iter().zip(checked_args.iter()) {
            self.infer_type_expr(&param.ty, &arg.ty, &generic_names, &mut subst);
        }
        if let (Some(ret_ty), Some(exp)) = (template.ret_type.as_ref(), expected) {
            self.infer_type_expr(ret_ty, exp, &generic_names, &mut subst);
        }
        let Some(sig) = self.instantiate_generic_func(name, &subst, span) else {
            return self.dummy(span, expected.cloned().unwrap_or(Ty::I64));
        };
        self.check_call_args_against(name, &sig, &checked_args, span);
        HirExpr {
            kind: HirExprKind::Call {
                func: generic_symbol_name(name, &template, &subst),
                args: checked_args,
            },
            ty: sig.ret,
            span,
        }
    }

    fn check_call_args_against(
        &mut self,
        fname: &str,
        sig: &FnSig,
        checked_args: &[HirExpr],
        span: Span,
    ) {
        if checked_args.len() != sig.params.len() {
            self.error(
                span,
                format!(
                    "调用函数 '{fname}' 需要 {} 个参数，实际传入 {} 个",
                    sig.params.len(),
                    checked_args.len()
                ),
                format!(
                    "function '{fname}' expects {} arguments but {} were supplied",
                    sig.params.len(),
                    checked_args.len()
                ),
            );
        }
        for (index, (arg, expected)) in checked_args.iter().zip(sig.params.iter()).enumerate() {
            if &arg.ty != expected && arg.ty != Ty::Never {
                self.error(
                    span,
                    format!(
                        "调用函数 '{fname}' 的第 {} 个参数类型不匹配：期望 '{}'，实际为 '{}'",
                        index + 1,
                        expected.name_zh(),
                        arg.ty.name_zh()
                    ),
                    format!(
                        "argument {} of function '{fname}' has type '{}' but '{}' was expected",
                        index + 1,
                        arg.ty.name_en(),
                        expected.name_en()
                    ),
                );
            }
        }
    }

    fn check_direct_call(
        &mut self,
        fname: &str,
        _explicit: Option<Vec<Ty>>,
        args: &[Expr],
        span: Span,
    ) -> HirExpr {
        let mut checked_args = Vec::new();
        let saved_temp_borrow = self.allow_temp_borrow;
        self.allow_temp_borrow = true;
        for arg in args {
            checked_args.push(self.check_expr(arg, span));
        }
        self.allow_temp_borrow = saved_temp_borrow;
        let Some(sig) = self.funcs.get(fname).cloned() else {
            self.error(
                span,
                format!("未定义函数 '{fname}'"),
                format!("undefined function '{fname}'"),
            );
            return self.dummy(span, Ty::I64);
        };
        self.check_call_args_against(fname, &sig, &checked_args, span);
        HirExpr {
            kind: HirExprKind::Call {
                func: fname.to_string(),
                args: checked_args,
            },
            ty: sig.ret,
            span,
        }
    }

    /// 推断参数类型表达式中的泛型参数。
    fn infer_type_expr(
        &self,
        param: &TypeExpr,
        actual: &Ty,
        generic_names: &HashSet<String>,
        subst: &mut HashMap<String, Ty>,
    ) {
        match &param.form {
            TypeForm::Ref { inner, .. } => {
                if let Ty::Ref(actual_inner, _) = actual {
                    self.infer_type_expr(inner, actual_inner, generic_names, subst);
                }
            }
            TypeForm::Slice { inner, .. } => {
                if let Ty::Slice(actual_inner, _) = actual {
                    self.infer_type_expr(inner, actual_inner, generic_names, subst);
                }
            }
            TypeForm::Tuple(elems) => {
                if let Ty::Tuple(actual_elems) = actual {
                    for (p, a) in elems.iter().zip(actual_elems.iter()) {
                        self.infer_type_expr(p, a, generic_names, subst);
                    }
                }
            }
            TypeForm::Named => {
                if param.generic_args.is_empty() && param.path.len() == 1 {
                    let name = &param.path[0];
                    if generic_names.contains(name) {
                        subst.entry(name.clone()).or_insert_with(|| actual.clone());
                    }
                    return;
                }
                if !param.generic_args.is_empty() {
                    let base =
                        canonical_type_name(param.path.last().map(String::as_str).unwrap_or(""));
                    let concrete = match actual {
                        Ty::Struct(n) | Ty::Enum(n) => Some(n.as_str()),
                        _ => None,
                    };
                    if let Some((inst_base, inst_args)) =
                        concrete.and_then(|n| self.instantiated_types.get(n))
                    {
                        if inst_base == base && inst_args.len() == param.generic_args.len() {
                            for (p, a) in param.generic_args.iter().zip(inst_args.iter()) {
                                self.infer_type_expr(p, a, generic_names, subst);
                            }
                        }
                    }
                }
            }
        }
    }

    fn check_generic_enum_ctor(
        &mut self,
        base: &str,
        variant_name: &str,
        explicit: Option<Vec<Ty>>,
        args: &[Expr],
        span: Span,
    ) -> HirExpr {
        let Some(template) = self.generic_enums.get(base).cloned() else {
            return self.dummy(span, Ty::I64);
        };
        let mut checked_args = Vec::new();
        for arg in args {
            checked_args.push(self.check_expr(arg, span));
        }
        let mut subst: HashMap<String, Ty> = HashMap::new();
        let generic_names: HashSet<String> =
            template.generics.iter().map(|p| p.name.clone()).collect();
        if let Some(explicit) = explicit {
            for (p, t) in template.generics.iter().zip(explicit) {
                subst.insert(p.name.clone(), t);
            }
        }
        if let Some(variant) = template.variants.iter().find(|v| v.name == variant_name) {
            for (field, arg) in variant.fields.iter().zip(checked_args.iter()) {
                self.infer_type_expr(&field.ty, &arg.ty, &generic_names, &mut subst);
            }
        }
        let mut type_args = Vec::new();
        for p in &template.generics {
            let Some(t) = subst.get(&p.name).cloned() else {
                self.error(
                    span,
                    format!("无法推断泛型枚举 '{base}' 的类型参数 '{}'（请使用 {base}::<类型>::{variant_name}）", p.name),
                    format!("cannot infer type parameter '{}' of generic enum '{base}' (use {base}::<Type>::{variant_name})", p.name),
                );
                return self.dummy(span, Ty::I64);
            };
            type_args.push(t);
        }
        let Some(ty) = self.instantiate_type(base, &type_args, span) else {
            return self.dummy(span, Ty::I64);
        };
        let concrete = match &ty {
            Ty::Enum(n) => n.clone(),
            _ => return self.dummy(span, Ty::I64),
        };
        let Some((variant_index, (_, fields, _))) =
            self.enum_variants.get(&concrete).and_then(|vs| {
                vs.iter()
                    .enumerate()
                    .find(|(_, (n, _, _))| n == variant_name)
                    .map(|(i, v)| (i, v.clone()))
            })
        else {
            self.error(
                span,
                format!("泛型枚举 '{concrete}' 没有变体 '{variant_name}'"),
                format!("generic enum '{concrete}' has no variant '{variant_name}'"),
            );
            return self.dummy(span, ty);
        };
        if checked_args.len() != fields.len() {
            self.error(
                span,
                format!(
                    "枚举变体 '{concrete}::{variant_name}' 需要 {} 个参数，实际传入 {} 个",
                    fields.len(),
                    checked_args.len()
                ),
                format!(
                    "enum variant '{concrete}::{variant_name}' expects {} arguments but {} were supplied",
                    fields.len(),
                    checked_args.len()
                ),
            );
        }
        for (index, (arg, (_, expected))) in checked_args.iter().zip(fields.iter()).enumerate() {
            if &arg.ty != expected && arg.ty != Ty::Never {
                self.error(
                    span,
                    format!(
                        "枚举变体 '{concrete}::{variant_name}' 的第 {} 个参数类型不匹配：期望 '{}'，实际为 '{}'",
                        index + 1,
                        expected.name_zh(),
                        arg.ty.name_zh()
                    ),
                    format!(
                        "argument {} of enum variant '{concrete}::{variant_name}' has type '{}' but '{}' was expected",
                        index + 1,
                        arg.ty.name_en(),
                        expected.name_en()
                    ),
                );
            }
        }
        HirExpr {
            kind: HirExprKind::EnumLit {
                enum_name: concrete,
                variant: variant_name.to_string(),
                variant_index: variant_index as u32,
                fields: checked_args
                    .into_iter()
                    .enumerate()
                    .map(|(i, e)| (i as u32, e))
                    .collect(),
            },
            ty,
            span,
        }
    }

    fn check_assoc_call(
        &mut self,
        segments: &[String],
        explicit: Option<Vec<Ty>>,
        args: &[Expr],
        span: Span,
        expected: Option<&Ty>,
    ) -> HirExpr {
        let base = canonical_type_name(&segments[0]);
        let method = segments[1..].join("::");
        let mut type_args = explicit.unwrap_or_default();
        if type_args.is_empty() {
            if let Some(exp) = expected {
                let exp_inner = match exp {
                    Ty::Ref(inner, _) => inner.as_ref(),
                    other => other,
                };
                if let Ty::Struct(n) | Ty::Enum(n) = exp_inner {
                    if let Some((inst_base, inst_args)) = self.instantiated_types.get(n) {
                        if inst_base == base {
                            type_args = inst_args.clone();
                        }
                    }
                }
            }
        }
        if type_args.is_empty() && !self.generic_impls.is_empty() {
            let generic_names: Vec<String> = self
                .generic_structs
                .get(base)
                .map(|template| template.generics.iter().map(|g| g.name.clone()).collect())
                .unwrap_or_default();
            let method_func = self
                .generic_impls
                .iter()
                .find(|decl| {
                    decl.trait_name.is_none()
                        && decl.target.path.last().map(String::as_str) == Some(base)
                })
                .and_then(|decl| {
                    decl.funcs.iter().find(|func| {
                        func.name == method
                            && !func
                                .params
                                .first()
                                .is_some_and(|param| param.name == "self")
                    })
                })
                .cloned();
            if let Some(func) = method_func {
                let actual_types: Vec<Ty> = args
                    .iter()
                    .map(|arg| self.check_expr(arg, span).ty)
                    .collect();
                let mut subst: HashMap<String, Ty> = HashMap::new();
                for (param, actual) in func.params.iter().zip(actual_types.iter()) {
                    unify_type_expr_with_ty(&param.ty, actual, &generic_names, &mut subst);
                }
                if generic_names.iter().all(|name| subst.contains_key(name)) {
                    type_args = generic_names
                        .iter()
                        .map(|name| subst[name].clone())
                        .collect();
                }
            }
        }
        if self.generic_enums.contains_key(base) && segments.len() == 2 {
            return self.check_generic_enum_ctor(base, &segments[1], Some(type_args), args, span);
        }
        let Some(template) = self.generic_structs.get(base).cloned() else {
            self.error(
                span,
                format!("未知泛型类型 '{base}' 的关联函数 '{}'", segments.join("::")),
                format!(
                    "unknown associated function '{}' for generic type '{base}'",
                    segments.join("::")
                ),
            );
            for arg in args {
                let _ = self.check_expr(arg, span);
            }
            return self.dummy(span, expected.cloned().unwrap_or(Ty::I64));
        };
        if type_args.is_empty() && template.generics.is_empty() {
            type_args = Vec::new();
        }
        if type_args.len() != template.generics.len() {
            self.error(
                span,
                format!(
                    "泛型类型 '{}' 需要 {} 个类型实参（无法从上下文推断时请写 {}<类型>::{}）",
                    base,
                    template.generics.len(),
                    base,
                    method
                ),
                format!(
                    "generic type '{}' expects {} type argument(s) (write {}<Type>::{} when it cannot be inferred)",
                    base,
                    template.generics.len(),
                    base,
                    method
                ),
            );
            for arg in args {
                let _ = self.check_expr(arg, span);
            }
            return self.dummy(span, expected.cloned().unwrap_or(Ty::I64));
        }
        let Some(ty) = self.instantiate_type(base, &type_args, span) else {
            return self.dummy(span, Ty::I64);
        };
        let Some(concrete) = self.target_name_for(&ty) else {
            return self.dummy(span, Ty::I64);
        };
        let symbol = format!("{concrete}::{method}");
        self.check_direct_call(&symbol, None, args, span)
    }

    /// 编译器内建原语（供核心库/分配库使用）。
    /// 生成内建 `默认::<T>()` 的默认值表达式。
    fn default_value_expr(&mut self, ty: &Ty, span: Span) -> HirExpr {
        match ty {
            Ty::I64 => HirExpr {
                kind: HirExprKind::IntLit(0),
                ty: Ty::I64,
                span,
            },
            Ty::F64 => HirExpr {
                kind: HirExprKind::FloatLit(0.0),
                ty: Ty::F64,
                span,
            },
            Ty::Bool => HirExpr {
                kind: HirExprKind::BoolLit(false),
                ty: Ty::Bool,
                span,
            },
            Ty::Char => HirExpr {
                kind: HirExprKind::CharLit('\0'),
                ty: Ty::Char,
                span,
            },
            Ty::OwnedString => HirExpr {
                kind: HirExprKind::Call {
                    func: "__li_make_string".to_string(),
                    args: vec![
                        HirExpr {
                            kind: HirExprKind::IntLit(0),
                            ty: Ty::I64,
                            span,
                        },
                        HirExpr {
                            kind: HirExprKind::IntLit(0),
                            ty: Ty::I64,
                            span,
                        },
                    ],
                },
                ty: Ty::OwnedString,
                span,
            },
            other => {
                self.error(
                    span,
                    format!("类型 '{}' 未实现默认接口，无法取默认值", other.name_zh()),
                    format!(
                        "type '{}' does not implement the Default interface",
                        other.name_en()
                    ),
                );
                self.dummy(span, other.clone())
            }
        }
    }

    /// 生成泛型内建 `相等::<T>(lhs, rhs)` 的比较表达式。
    fn build_eq_expr(&mut self, lhs: HirExpr, rhs: HirExpr, ty: &Ty, span: Span) -> HirExpr {
        let unwrap_ref = |mut expr: HirExpr, this: &mut TypeChecker| {
            while let Ty::Ref(inner, _) = expr.ty.clone() {
                expr = HirExpr {
                    kind: HirExprKind::Deref {
                        expr: Box::new(expr),
                    },
                    ty: *inner,
                    span,
                };
            }
            let _ = this;
            expr
        };
        let lhs = unwrap_ref(lhs, self);
        let rhs = unwrap_ref(rhs, self);
        match ty {
            Ty::I64 | Ty::F64 | Ty::Bool | Ty::Char => HirExpr {
                kind: HirExprKind::Binary {
                    op: HirBinaryOp::Eq,
                    lhs: Box::new(lhs),
                    rhs: Box::new(rhs),
                },
                ty: Ty::Bool,
                span,
            },
            Ty::String | Ty::OwnedString => {
                let wrap = |expr: HirExpr| HirExpr {
                    kind: HirExprKind::BorrowExpr {
                        target: Box::new(expr),
                        mutable: false,
                    },
                    ty: Ty::Ref(Box::new(ty.clone()), false),
                    span,
                };
                HirExpr {
                    kind: HirExprKind::Call {
                        func: "__li_string_eq".to_string(),
                        args: vec![wrap(lhs), wrap(rhs)],
                    },
                    ty: Ty::Bool,
                    span,
                }
            }
            Ty::Struct(name) | Ty::Enum(name) => {
                let cmp = format!("{name}::比较");
                if self.funcs.contains_key(&cmp) {
                    let wrap = |expr: HirExpr| HirExpr {
                        kind: HirExprKind::BorrowExpr {
                            target: Box::new(expr),
                            mutable: false,
                        },
                        ty: Ty::Ref(Box::new(ty.clone()), false),
                        span,
                    };
                    let call = HirExpr {
                        kind: HirExprKind::Call {
                            func: cmp,
                            args: vec![wrap(lhs), wrap(rhs)],
                        },
                        ty: Ty::I64,
                        span,
                    };
                    HirExpr {
                        kind: HirExprKind::Binary {
                            op: HirBinaryOp::Eq,
                            lhs: Box::new(call),
                            rhs: Box::new(HirExpr {
                                kind: HirExprKind::IntLit(0),
                                ty: Ty::I64,
                                span,
                            }),
                        },
                        ty: Ty::Bool,
                        span,
                    }
                } else {
                    self.error(
                        span,
                        format!("类型 '{name}' 未实现比较接口，无法判断相等"),
                        format!("type '{name}' does not implement Compare"),
                    );
                    HirExpr {
                        kind: HirExprKind::BoolLit(false),
                        ty: Ty::Bool,
                        span,
                    }
                }
            }
            other => {
                self.error(
                    span,
                    format!("类型 '{}' 不支持内建相等比较", other.name_zh()),
                    format!(
                        "type '{}' does not support intrinsic equality",
                        other.name_en()
                    ),
                );
                HirExpr {
                    kind: HirExprKind::BoolLit(false),
                    ty: Ty::Bool,
                    span,
                }
            }
        }
    }

    fn check_intrinsic(
        &mut self,
        name: &str,
        explicit: Option<Vec<Ty>>,
        args: &[Expr],
        span: Span,
        _expected: Option<&Ty>,
    ) -> HirExpr {
        let type_args = explicit.unwrap_or_default();
        let mut checked = Vec::new();
        for arg in args {
            checked.push(self.check_expr(arg, span));
        }
        let need_ty_arg = |this: &mut TypeChecker, index: usize, what: &str| -> Option<Ty> {
            if let Some(ty) = type_args.get(index).cloned() {
                Some(ty)
            } else {
                this.error(
                    span,
                    format!("内建原语 '{name}' 需要显式泛型类型实参（用于 {what}）"),
                    format!("intrinsic '{name}' requires an explicit generic type argument (for {what})"),
                );
                None
            }
        };
        let call = |func: &str, args: Vec<HirExpr>, ty: Ty| HirExpr {
            kind: HirExprKind::Call {
                func: func.to_string(),
                args,
            },
            ty,
            span,
        };
        match name {
            "__内建_大小" => {
                let Some(ty) = need_ty_arg(self, 0, "类型大小") else {
                    return self.dummy(span, Ty::I64);
                };
                let size = self.ty_size_checker(&ty, 0) as i64;
                HirExpr {
                    kind: HirExprKind::IntLit(size),
                    ty: Ty::I64,
                    span,
                }
            }
            "__内建_分配" => {
                if checked.len() != 2 {
                    self.error(
                        span,
                        "内建 分配 需要 2 个整数参数 (大小, 对齐)",
                        "intrinsic 分配 requires 2 integer arguments (size, align)",
                    );
                    return self.dummy(span, Ty::I64);
                }
                let target = self
                    .global_allocator
                    .clone()
                    .unwrap_or_else(|| "__li_alloc".to_string());
                call(&target, checked, Ty::I64)
            }
            "__内建_释放" => {
                if checked.len() != 3 {
                    self.error(
                        span,
                        "内建 释放 需要 3 个整数参数 (指针, 大小, 对齐)",
                        "intrinsic 释放 requires 3 integer arguments (ptr, size, align)",
                    );
                    return self.dummy(span, Ty::Void);
                }
                call("__li_free", checked, Ty::Void)
            }
            "__内建_地址" => {
                if checked.len() != 1 {
                    self.error(
                        span,
                        "内建 地址 需要 1 个引用参数",
                        "intrinsic 地址 requires 1 reference argument",
                    );
                    return self.dummy(span, Ty::I64);
                }
                call("__li_identity", checked, Ty::I64)
            }
            "__内建_引用" | "__内建_可变引用" => {
                let mutable = name == "__内建_可变引用";
                let Some(ty) = need_ty_arg(self, 0, "目标类型") else {
                    return self.dummy(span, Ty::I64);
                };
                if checked.len() != 1 {
                    self.error(
                        span,
                        format!("内建 {name} 需要 1 个地址参数"),
                        format!("intrinsic {name} requires 1 address argument"),
                    );
                    return self.dummy(span, Ty::Ref(Box::new(ty), mutable));
                }
                call("__li_identity", checked, Ty::Ref(Box::new(ty), mutable))
            }
            "__内建_读" => {
                let Some(ty) = need_ty_arg(self, 0, "读取类型") else {
                    return self.dummy(span, Ty::I64);
                };
                if checked.len() != 1 {
                    self.error(
                        span,
                        "内建 读 需要 1 个地址参数",
                        "intrinsic 读 requires 1 address argument",
                    );
                    return self.dummy(span, ty);
                }
                let rty = Ty::Ref(Box::new(ty.clone()), false);
                let ptr = call("__li_identity", checked, rty);
                HirExpr {
                    kind: HirExprKind::Deref {
                        expr: Box::new(ptr),
                    },
                    ty,
                    span,
                }
            }
            "__内建_写" => {
                let Some(ty) = need_ty_arg(self, 0, "写入类型") else {
                    return self.dummy(span, Ty::Void);
                };
                if checked.len() != 2 {
                    self.error(
                        span,
                        "内建 写 需要 2 个参数 (地址, 值)",
                        "intrinsic 写 requires 2 arguments (address, value)",
                    );
                    return self.dummy(span, Ty::Void);
                }
                let value = checked.pop().unwrap();
                let addr = checked.pop().unwrap();
                if value.ty != ty && value.ty != Ty::Never {
                    self.error(
                        span,
                        format!(
                            "内建 写 的值类型不匹配：期望 '{}'，实际为 '{}'",
                            ty.name_zh(),
                            value.ty.name_zh()
                        ),
                        format!(
                            "intrinsic 写 value type mismatch: expected '{}', found '{}'",
                            ty.name_en(),
                            value.ty.name_en()
                        ),
                    );
                }
                let rty = Ty::Ref(Box::new(ty.clone()), true);
                let target = HirExpr {
                    kind: HirExprKind::Deref {
                        expr: Box::new(call("__li_identity", vec![addr], rty)),
                    },
                    ty,
                    span,
                };
                HirExpr {
                    kind: HirExprKind::Block(HirBlock {
                        stmts: vec![HirStmt::Assign {
                            target,
                            op: None,
                            value,
                            span,
                        }],
                        tail: None,
                        ty: Ty::Void,
                        span,
                    }),
                    ty: Ty::Void,
                    span,
                }
            }
            "__内建_读字节" => {
                if checked.len() != 1 {
                    self.error(
                        span,
                        "内建 读字节 需要 1 个地址参数",
                        "intrinsic 读字节 requires 1 address argument",
                    );
                    return self.dummy(span, Ty::I64);
                }
                call("__li_read8", checked, Ty::I64)
            }
            "__内建_写字节" => {
                if checked.len() != 2 {
                    self.error(
                        span,
                        "内建 写字节 需要 2 个参数 (地址, 字节)",
                        "intrinsic 写字节 requires 2 arguments (address, byte)",
                    );
                    return self.dummy(span, Ty::Void);
                }
                call("__li_write8", checked, Ty::Void)
            }
            "__内建_内存复制" => {
                if checked.len() != 3 {
                    self.error(
                        span,
                        "内建 内存复制 需要 3 个整数参数",
                        "intrinsic 内存复制 requires 3 integer arguments",
                    );
                    return self.dummy(span, Ty::Void);
                }
                call("__li_memcpy", checked, Ty::Void)
            }
            "__内建_内存清零" => {
                if checked.len() != 3 {
                    self.error(
                        span,
                        "内建 内存清零 需要 3 个整数参数",
                        "intrinsic 内存清零 requires 3 integer arguments",
                    );
                    return self.dummy(span, Ty::Void);
                }
                call("__li_memset", checked, Ty::Void)
            }
            "__内建_原子加"
            | "__内建_原子减"
            | "__内建_原子加载"
            | "__内建_原子存储"
            | "__内建_原子交换" => {
                let expected_len = if name == "__内建_原子加载" {
                    1
                } else {
                    2
                };
                if checked.len() != expected_len {
                    self.error(
                        span,
                        format!("内建 {name} 需要 {expected_len} 个整数参数"),
                        format!("intrinsic {name} requires {expected_len} integer argument(s)"),
                    );
                }
                let func = match name {
                    "__内建_原子加" => "__li_atomic_add",
                    "__内建_原子减" => "__li_atomic_sub",
                    "__内建_原子加载" => "__li_atomic_load",
                    "__内建_原子存储" => "__li_atomic_store",
                    _ => "__li_atomic_swap",
                };
                let ty = if name == "__内建_原子存储" {
                    Ty::Void
                } else {
                    Ty::I64
                };
                call(func, checked, ty)
            }
            "__内建_新字符串" | "__内建_新切片" => {
                if checked.len() != 2 {
                    self.error(
                        span,
                        format!("内建 {name} 需要 2 个整数参数 (指针, 长度)"),
                        format!("intrinsic {name} requires 2 integer arguments (ptr, len)"),
                    );
                }
                let ty = if name == "__内建_新字符串" {
                    Ty::OwnedString
                } else {
                    Ty::String
                };
                let func = if name == "__内建_新字符串" {
                    "__li_make_string"
                } else {
                    "__li_make_slice"
                };
                call(func, checked, ty)
            }
            "__内建_切片指针" | "__内建_切片长度" => {
                let func = if name == "__内建_切片指针" {
                    "__li_string_ptr"
                } else {
                    "__li_string_len"
                };
                call(func, checked, Ty::I64)
            }
            "__内建_字符串指针" | "__内建_字符串长度" => {
                let func = if name == "__内建_字符串指针" {
                    "__li_string_ptr"
                } else {
                    "__li_string_len"
                };
                call(func, checked, Ty::I64)
            }
            "__内建_码转字符" => {
                if checked.len() != 1 {
                    self.error(
                        span,
                        "内建 码转字符 需要 1 个整数参数",
                        "intrinsic 码转字符 requires 1 integer argument",
                    );
                    return self.dummy(span, Ty::Char);
                }
                call("__li_identity", checked, Ty::Char)
            }
            "__内建_字符码" => {
                if checked.len() != 1 {
                    self.error(
                        span,
                        "内建 字符码 需要 1 个字符参数",
                        "intrinsic 字符码 requires 1 char argument",
                    );
                    return self.dummy(span, Ty::I64);
                }
                call("__li_identity", checked, Ty::I64)
            }
            "__内建_写出字符串" => {
                if checked.len() != 1 {
                    self.error(
                        span,
                        "内建 写出字符串 需要 1 个字符串引用参数",
                        "intrinsic 写出字符串 requires 1 string reference argument",
                    );
                    return self.dummy(span, Ty::Void);
                }
                call("__li_write_string", checked, Ty::Void)
            }
            "__内建_浮点转字符串" => {
                if checked.len() != 1 {
                    self.error(
                        span,
                        "内建 浮点转字符串 需要 1 个浮点参数",
                        "intrinsic 浮点转字符串 requires 1 float argument",
                    );
                    return self.dummy(span, Ty::OwnedString);
                }
                call("__li_f64_to_string", checked, Ty::OwnedString)
            }
            "__内建_字符串连接" => {
                if checked.len() != 2 {
                    self.error(
                        span,
                        "内建 字符串连接 需要 2 个字符串引用参数",
                        "intrinsic 字符串连接 requires 2 string reference arguments",
                    );
                    return self.dummy(span, Ty::OwnedString);
                }
                call("__li_string_concat", checked, Ty::OwnedString)
            }
            "__内建_字符串复制" => {
                if checked.len() != 1 {
                    self.error(
                        span,
                        "内建 字符串复制 需要 1 个字符串切片参数",
                        "intrinsic 字符串复制 requires 1 string slice argument",
                    );
                    return self.dummy(span, Ty::OwnedString);
                }
                call("__li_string_clone", checked, Ty::OwnedString)
            }
            "__内建_字符串释放" => {
                if checked.len() != 1 {
                    self.error(
                        span,
                        "内建 字符串释放 需要 1 个字符串引用参数",
                        "intrinsic 字符串释放 requires 1 string reference argument",
                    );
                    return self.dummy(span, Ty::Void);
                }
                call("__li_string_free", checked, Ty::Void)
            }
            "__内建_字符计数" => {
                if checked.len() != 2 {
                    self.error(
                        span,
                        "内建 字符计数 需要 2 个整数参数 (指针, 字节长度)",
                        "intrinsic 字符计数 requires 2 integer arguments (ptr, len)",
                    );
                    return self.dummy(span, Ty::I64);
                }
                call("__li_char_count", checked, Ty::I64)
            }
            "__内建_字符串追加" => {
                if checked.len() != 2 {
                    self.error(
                        span,
                        "内建 字符串追加 需要 2 个参数 (字符串引用, 字符串切片)",
                        "intrinsic 字符串追加 requires 2 arguments (string ref, slice)",
                    );
                    return self.dummy(span, Ty::Void);
                }
                call("__li_string_push_str", checked, Ty::Void)
            }
            "__内建_字符串推入" => {
                if checked.len() != 2 {
                    self.error(
                        span,
                        "内建 字符串推入 需要 2 个参数 (字符串引用, 字符)",
                        "intrinsic 字符串推入 requires 2 arguments (string ref, char)",
                    );
                    return self.dummy(span, Ty::Void);
                }
                call("__li_string_push_char", checked, Ty::Void)
            }
            "__内建_字符串切片" => {
                if checked.len() != 4 {
                    self.error(
                        span,
                        "内建 字符串切片 需要 4 个整数参数 (指针, 长度, 起, 止)",
                        "intrinsic 字符串切片 requires 4 integer arguments (ptr, len, start, end)",
                    );
                    return self.dummy(span, Ty::String);
                }
                call("__li_string_slice", checked, Ty::String)
            }
            "__内建_默认" => {
                let Some(ty) = need_ty_arg(self, 0, "默认值") else {
                    return self.dummy(span, Ty::I64);
                };
                if checked.is_empty() {
                    return self.default_value_expr(&ty, span);
                }
                self.error(
                    span,
                    "内建 默认 不接受参数",
                    "intrinsic 默认 takes no arguments",
                );
                self.dummy(span, ty)
            }
            "__内建_克隆" => {
                let Some(ty) = need_ty_arg(self, 0, "克隆") else {
                    return self.dummy(span, Ty::I64);
                };
                if checked.len() != 1 {
                    self.error(
                        span,
                        "内建 克隆 需要 1 个值参数",
                        "intrinsic 克隆 requires 1 value argument",
                    );
                    return self.dummy(span, ty);
                }
                let value = checked.pop().unwrap();
                let func = match &ty {
                    Ty::Struct(n) | Ty::Enum(n) => self
                        .funcs
                        .contains_key(&format!("{n}::克隆"))
                        .then(|| format!("{n}::克隆")),
                    Ty::OwnedString => Some("字符串::克隆".to_string()),
                    _ => None,
                };
                HirExpr {
                    kind: HirExprKind::Clone {
                        expr: Box::new(value),
                        func,
                    },
                    ty,
                    span,
                }
            }
            "__内建_析构" => {
                let Some(ty) = need_ty_arg(self, 0, "析构") else {
                    return self.dummy(span, Ty::Void);
                };
                if checked.len() != 1 {
                    self.error(
                        span,
                        "内建 析构 需要 1 个值参数",
                        "intrinsic 析构 requires 1 value argument",
                    );
                    return self.dummy(span, Ty::Void);
                }
                let value = checked.pop().unwrap();
                let drop_func = match &ty {
                    Ty::Struct(n) | Ty::Enum(n) => self
                        .funcs
                        .contains_key(&format!("{n}::析构"))
                        .then(|| format!("{n}::析构")),
                    Ty::OwnedString => Some("字符串::析构".to_string()),
                    _ => None,
                };
                if let Some(func) = drop_func {
                    let receiver = HirExpr {
                        kind: HirExprKind::BorrowExpr {
                            target: Box::new(value),
                            mutable: true,
                        },
                        ty: Ty::Ref(Box::new(ty.clone()), true),
                        span,
                    };
                    HirExpr {
                        kind: HirExprKind::Call {
                            func,
                            args: vec![receiver],
                        },
                        ty: Ty::Void,
                        span,
                    }
                } else {
                    HirExpr {
                        kind: HirExprKind::Block(HirBlock {
                            stmts: vec![HirStmt::Expr(value)],
                            tail: None,
                            ty: Ty::Void,
                            span,
                        }),
                        ty: Ty::Void,
                        span,
                    }
                }
            }
            "__内建_相等" => {
                let Some(ty) = need_ty_arg(self, 0, "相等比较") else {
                    return self.dummy(span, Ty::Bool);
                };
                if checked.len() != 2 {
                    self.error(
                        span,
                        "内建 相等 需要 2 个参数",
                        "intrinsic 相等 requires 2 arguments",
                    );
                    return self.dummy(span, Ty::Bool);
                }
                let mut it = checked.into_iter();
                let lhs = it.next().unwrap();
                let rhs = it.next().unwrap();
                self.build_eq_expr(lhs, rhs, &ty, span)
            }
            other => {
                self.error(
                    span,
                    format!("未知编译器内建原语 '{other}'"),
                    format!("unknown compiler intrinsic '{other}'"),
                );
                self.dummy(span, Ty::I64)
            }
        }
    }

    fn ty_size_checker(&self, ty: &Ty, depth: usize) -> u64 {
        if depth > 24 {
            return 0;
        }
        match ty {
            Ty::I64 | Ty::F64 | Ty::Bool | Ty::Char | Ty::Void | Ty::Never | Ty::Ref(_, _) => 8,
            Ty::String | Ty::OwnedString | Ty::Slice(_, _) => 16,
            Ty::Tuple(elems) => elems
                .iter()
                .map(|e| self.ty_size_checker(e, depth + 1))
                .sum(),
            Ty::Struct(name) => self.struct_fields.get(name).map_or(0, |fields| {
                fields
                    .iter()
                    .map(|(_, t)| self.ty_size_checker(t, depth + 1))
                    .sum()
            }),
            Ty::Enum(name) => self.enum_variants.get(name).map_or(8, |variants| {
                let max_payload = variants
                    .iter()
                    .map(|(_, fields, _)| {
                        fields
                            .iter()
                            .map(|(_, t)| self.ty_size_checker(t, depth + 1))
                            .sum::<u64>()
                    })
                    .max()
                    .unwrap_or(0);
                8 + max_payload
            }),
        }
    }

    fn check_enum_ctor(
        &mut self,
        enum_name: &str,
        variant_name: &str,
        args: &[Expr],
        span: Span,
    ) -> HirExpr {
        let Some(variants) = self.enum_variants.get(enum_name).cloned() else {
            self.error(
                span,
                format!("未定义枚举 '{enum_name}'"),
                format!("undefined enum '{enum_name}'"),
            );
            return self.dummy(span, Ty::I64);
        };
        let Some((variant_index, (_, fields, is_tuple))) = variants
            .iter()
            .enumerate()
            .find(|(_, (name, _, _))| name == variant_name)
            .map(|(index, v)| (index, v.clone()))
        else {
            self.error(
                span,
                format!("枚举 '{enum_name}' 没有变体 '{variant_name}'"),
                format!("enum '{enum_name}' has no variant '{variant_name}'"),
            );
            return self.dummy(span, Ty::Enum(enum_name.to_string()));
        };
        if !fields.is_empty() && !is_tuple {
            self.error(
                span,
                format!(
                    "枚举变体 '{enum_name}::{variant_name}' 是结构体变体，需使用结构体字面量语法 '{enum_name}::{variant_name} {{ ... }}' 构造"
                ),
                format!(
                    "enum variant '{enum_name}::{variant_name}' is a struct variant; construct it with struct-literal syntax '{enum_name}::{variant_name} {{ ... }}'"
                ),
            );
        }
        if args.len() != fields.len() {
            self.error(
                span,
                format!(
                    "枚举变体 '{enum_name}::{variant_name}' 需要 {} 个参数，实际传入 {} 个",
                    fields.len(),
                    args.len()
                ),
                format!(
                    "enum variant '{enum_name}::{variant_name}' expects {} arguments but {} were supplied",
                    fields.len(),
                    args.len()
                ),
            );
        }
        let mut checked = Vec::new();
        for (index, arg) in args.iter().enumerate() {
            let value = self.check_expr(arg, span);
            if let Some((_, expected)) = fields.get(index) {
                if &value.ty != expected && value.ty != Ty::Never {
                    self.error(
                        span,
                        format!(
                            "枚举变体 '{enum_name}::{variant_name}' 的第 {} 个参数类型不匹配：期望 '{}'，实际为 '{}'",
                            index + 1,
                            expected.name_zh(),
                            value.ty.name_zh()
                        ),
                        format!(
                            "argument {} of enum variant '{enum_name}::{variant_name}' has type '{}' but '{}' was expected",
                            index + 1,
                            value.ty.name_en(),
                            expected.name_en()
                        ),
                    );
                }
            }
            checked.push((index as u32, value));
        }
        HirExpr {
            kind: HirExprKind::EnumLit {
                enum_name: enum_name.to_string(),
                variant: variant_name.to_string(),
                variant_index: variant_index as u32,
                fields: checked,
            },
            ty: Ty::Enum(enum_name.to_string()),
            span,
        }
    }

    fn check_method_call(
        &mut self,
        receiver: &Expr,
        method: &str,
        args: &[Expr],
        span: Span,
    ) -> HirExpr {
        let receiver_hir = self.check_expr(receiver, span);
        let mut base_ty = receiver_hir.ty.clone();
        while let Ty::Ref(inner, _) = base_ty {
            base_ty = *inner;
        }
        let base_name = match &base_ty {
            Ty::Struct(name) | Ty::Enum(name) => Some(name.clone()),
            Ty::OwnedString => Some("字符串".to_string()),
            Ty::String => Some("字符串切片".to_string()),
            _ => None,
        };

        if method == "克隆" && args.is_empty() {
            let user_method = base_name
                .as_ref()
                .map(|n| format!("{n}::克隆"))
                .filter(|symbol| self.funcs.contains_key(symbol));
            if user_method.is_none() {
                let expr_ty = receiver_hir.ty.clone();
                return HirExpr {
                    kind: HirExprKind::Clone {
                        expr: Box::new(receiver_hir),
                        func: None,
                    },
                    ty: expr_ty,
                    span,
                };
            }
        }

        let Some(base_name) = base_name else {
            self.error(
                span,
                format!(
                    "类型 '{}' 没有方法 '{method}'（仅结构体/枚举支持方法，.克隆() 为内建）",
                    receiver_hir.ty.name_zh()
                ),
                format!(
                    "type '{}' has no method '{method}' (methods exist on structs/enums; .克隆() is built in)",
                    receiver_hir.ty.name_en()
                ),
            );
            for arg in args {
                let _ = self.check_expr(arg, span);
            }
            return self.dummy(span, receiver_hir.ty.clone());
        };
        let symbol = format!("{base_name}::{method}");
        let Some(sig) = self.funcs.get(&symbol).cloned() else {
            self.error(
                span,
                format!("类型 '{base_name}' 没有方法 '{method}'"),
                format!("type '{base_name}' has no method '{method}'"),
            );
            for arg in args {
                let _ = self.check_expr(arg, span);
            }
            return self.dummy(span, receiver_hir.ty.clone());
        };
        if sig.params.is_empty() {
            self.error(
                span,
                format!("关联函数 '{symbol}' 没有 self 接收者，不能通过 . 调用"),
                format!(
                    "associated function '{symbol}' has no self receiver and cannot be called with '.'"
                ),
            );
            return self.dummy(span, sig.ret.clone());
        }
        let expected0 = &sig.params[0];
        let passed_receiver = if *expected0 == receiver_hir.ty {
            receiver_hir
        } else if let Ty::Ref(inner, mutable) = expected0 {
            if **inner == base_ty {
                HirExpr {
                    kind: HirExprKind::BorrowExpr {
                        target: Box::new(receiver_hir),
                        mutable: *mutable,
                    },
                    ty: expected0.clone(),
                    span,
                }
            } else {
                self.error(
                    span,
                    format!(
                        "方法 '{symbol}' 的接收者类型不匹配：期望 '{}'，实际为 '{}'",
                        expected0.name_zh(),
                        receiver_hir.ty.name_zh()
                    ),
                    format!(
                        "receiver type mismatch for method '{symbol}': expected '{}', found '{}'",
                        expected0.name_en(),
                        receiver_hir.ty.name_en()
                    ),
                );
                self.dummy(span, expected0.clone())
            }
        } else {
            self.error(
                span,
                format!(
                    "方法 '{symbol}' 的接收者类型不匹配：期望 '{}'，实际为 '{}'",
                    expected0.name_zh(),
                    receiver_hir.ty.name_zh()
                ),
                format!(
                    "receiver type mismatch for method '{symbol}': expected '{}', found '{}'",
                    expected0.name_en(),
                    receiver_hir.ty.name_en()
                ),
            );
            self.dummy(span, expected0.clone())
        };

        let saved_temp_borrow = self.allow_temp_borrow;
        self.allow_temp_borrow = true;
        let mut checked_args = vec![passed_receiver];
        for arg in args {
            checked_args.push(self.check_expr(arg, span));
        }
        self.allow_temp_borrow = saved_temp_borrow;
        if checked_args.len() != sig.params.len() {
            self.error(
                span,
                format!(
                    "调用方法 '{symbol}' 需要 {} 个参数（含接收者），实际传入 {} 个",
                    sig.params.len(),
                    checked_args.len()
                ),
                format!(
                    "method '{symbol}' expects {} arguments (including receiver) but {} were supplied",
                    sig.params.len(),
                    checked_args.len()
                ),
            );
        }
        for (index, (arg, expected)) in checked_args.iter().zip(sig.params.iter()).enumerate() {
            if &arg.ty != expected && arg.ty != Ty::Never {
                self.error(
                    span,
                    format!(
                        "调用方法 '{symbol}' 的第 {} 个参数类型不匹配：期望 '{}'，实际为 '{}'",
                        index + 1,
                        expected.name_zh(),
                        arg.ty.name_zh()
                    ),
                    format!(
                        "argument {} of method '{symbol}' has type '{}' but '{}' was expected",
                        index + 1,
                        arg.ty.name_en(),
                        expected.name_en()
                    ),
                );
            }
        }
        HirExpr {
            kind: HirExprKind::Call {
                func: symbol,
                args: checked_args,
            },
            ty: sig.ret,
            span,
        }
    }

    fn check_struct_lit(
        &mut self,
        name: &str,
        fields: &[li_parser::FieldInit],
        span: Span,
    ) -> HirExpr {
        if let Some((enum_name, variant_name)) = name.split_once("::") {
            let Some(variants) = self.enum_variants.get(enum_name).cloned() else {
                self.error(
                    span,
                    format!("未定义枚举 '{enum_name}'"),
                    format!("undefined enum '{enum_name}'"),
                );
                return self.dummy(span, Ty::I64);
            };
            let Some((variant_index, (_, variant_fields, _))) = variants
                .iter()
                .enumerate()
                .find(|(_, (vname, _, _))| vname == variant_name)
                .map(|(i, v)| (i, v.clone()))
            else {
                self.error(
                    span,
                    format!("枚举 '{enum_name}' 没有变体 '{variant_name}'"),
                    format!("enum '{enum_name}' has no variant '{variant_name}'"),
                );
                return self.dummy(span, Ty::Enum(enum_name.to_string()));
            };
            let mut seen = HashSet::new();
            let mut values: Vec<Option<HirExpr>> = vec![None; variant_fields.len()];
            for init in fields {
                let Some(index) = variant_fields
                    .iter()
                    .position(|(fname, _)| fname == &init.name)
                else {
                    self.error(
                        init.span,
                        format!(
                            "枚举变体 '{enum_name}::{variant_name}' 没有字段 '{}'",
                            init.name
                        ),
                        format!(
                            "enum variant '{enum_name}::{variant_name}' has no field '{}'",
                            init.name
                        ),
                    );
                    continue;
                };
                if !seen.insert(index) {
                    self.error(
                        init.span,
                        format!("字段 '{}' 重复初始化", init.name),
                        format!("field '{}' initialized more than once", init.name),
                    );
                }
                let value = self.check_expr(&init.value, init.span);
                let expected = variant_fields[index].1.clone();
                if value.ty != expected && value.ty != Ty::Never {
                    self.error(
                        init.span,
                        format!(
                            "字段 '{}' 类型不匹配：期望 '{}'，实际为 '{}'",
                            init.name,
                            expected.name_zh(),
                            value.ty.name_zh()
                        ),
                        format!(
                            "field '{}' has type '{}' but '{}' was expected",
                            init.name,
                            value.ty.name_en(),
                            expected.name_en()
                        ),
                    );
                }
                values[index] = Some(value);
            }
            let mut out_fields = Vec::new();
            for (index, (fname, _)) in variant_fields.iter().enumerate() {
                match values[index].take() {
                    Some(value) => out_fields.push((index as u32, value)),
                    None => self.error(
                        span,
                        format!(
                            "枚举变体 '{enum_name}::{variant_name}' 缺少字段 '{fname}' 的初始化"
                        ),
                        format!(
                            "missing initializer for field '{fname}' of enum variant '{enum_name}::{variant_name}'"
                        ),
                    ),
                }
            }
            return HirExpr {
                kind: HirExprKind::EnumLit {
                    enum_name: enum_name.to_string(),
                    variant: variant_name.to_string(),
                    variant_index: variant_index as u32,
                    fields: out_fields,
                },
                ty: Ty::Enum(enum_name.to_string()),
                span,
            };
        }
        let mut literal_name = name.to_string();
        if !self.struct_fields.contains_key(&literal_name) {
            for candidate in [self.current_self.as_ref(), Some(&self.ret_ty)]
                .into_iter()
                .flatten()
            {
                if let Ty::Struct(concrete) = candidate {
                    let base = concrete.split('<').next().unwrap_or("");
                    if base == canonical_type_name(name)
                        && self.struct_fields.contains_key(concrete)
                    {
                        literal_name = concrete.clone();
                        break;
                    }
                }
            }
        }
        if !self.struct_fields.contains_key(&literal_name) {
            let prefix = format!("{}<", canonical_type_name(name));
            let matches: Vec<String> = self
                .struct_fields
                .keys()
                .filter(|key| key.starts_with(&prefix))
                .cloned()
                .collect();
            if matches.len() == 1 {
                literal_name = matches[0].clone();
            }
        }
        let name = literal_name.as_str();
        let Some(decl_fields) = self.struct_fields.get(name).cloned() else {
            self.error(
                span,
                format!("未定义结构体 '{name}'"),
                format!("undefined struct '{name}'"),
            );
            return self.dummy(span, Ty::I64);
        };
        let mut seen = HashSet::new();
        let mut values: Vec<Option<HirExpr>> = vec![None; decl_fields.len()];
        for init in fields {
            let Some(index) = decl_fields.iter().position(|(f, _)| f == &init.name) else {
                self.error(
                    init.span,
                    format!("结构体 '{name}' 没有字段 '{}'", init.name),
                    format!("struct '{name}' has no field '{}'", init.name),
                );
                continue;
            };
            if !seen.insert(index) {
                self.error(
                    init.span,
                    format!("字段 '{}' 重复初始化", init.name),
                    format!("field '{}' initialized more than once", init.name),
                );
            }
            let value = self.check_expr(&init.value, init.span);
            let expected = decl_fields[index].1.clone();
            if value.ty != expected && value.ty != Ty::Never {
                self.error(
                    init.span,
                    format!(
                        "字段 '{}' 类型不匹配：期望 '{}'，实际为 '{}'",
                        init.name,
                        expected.name_zh(),
                        value.ty.name_zh()
                    ),
                    format!(
                        "field '{}' has type '{}' but '{}' was expected",
                        init.name,
                        value.ty.name_en(),
                        expected.name_en()
                    ),
                );
            }
            values[index] = Some(value);
        }
        let mut out_fields = Vec::new();
        for (index, (fname, _)) in decl_fields.iter().enumerate() {
            match values[index].take() {
                Some(value) => out_fields.push((index as u32, value)),
                None => self.error(
                    span,
                    format!("结构体 '{name}' 缺少字段 '{fname}' 的初始化"),
                    format!("missing initializer for field '{fname}' of struct '{name}'"),
                ),
            }
        }
        HirExpr {
            kind: HirExprKind::StructLit {
                name: name.to_string(),
                fields: out_fields,
            },
            ty: Ty::Struct(name.to_string()),
            span,
        }
    }

    fn check_macro(&mut self, name: &str, args: &[Expr], span: Span) -> HirExpr {
        match name {
            "打印" | "print" => {
                let (fmt, hargs, _) = self.check_format_macro("打印", "print", args, span);
                HirExpr {
                    kind: HirExprKind::Print { fmt, args: hargs },
                    ty: Ty::Void,
                    span,
                }
            }
            "格式" | "format" => {
                let (fmt, hargs, placeholders) =
                    self.check_format_macro("格式", "format", args, span);
                let ty = if placeholders > 0 {
                    Ty::OwnedString
                } else {
                    Ty::String
                };
                HirExpr {
                    kind: HirExprKind::Format { fmt, args: hargs },
                    ty,
                    span,
                }
            }
            "断言" | "assert" => {
                if self.in_drop {
                    self.error(
                        span,
                        "析构方法内禁止使用 断言!（可能恐慌）",
                        "断言!/assert! is forbidden inside 析构/Drop (it may panic)",
                    );
                }
                if args.is_empty() {
                    self.error(
                        span,
                        "断言! 需要至少一个布尔条件参数",
                        "assert! requires at least one bool condition argument",
                    );
                    return self.dummy(span, Ty::Void);
                }
                let cond = self.check_expr(&args[0], span);
                if cond.ty != Ty::Bool {
                    self.error(
                        span,
                        format!("断言! 的条件必须是布尔类型，实际为 '{}'", cond.ty.name_zh()),
                        format!(
                            "assert! condition must be bool, found '{}'",
                            cond.ty.name_en()
                        ),
                    );
                }
                let message = if let Some(second) = args.get(1) {
                    match second {
                        Expr::StringLit(text) => Some(text.clone()),
                        _ => {
                            let _ = self.check_expr(second, span);
                            self.error(
                                span,
                                "断言! 的第二个参数必须是字符串字面量",
                                "the second argument of assert! must be a string literal",
                            );
                            None
                        }
                    }
                } else {
                    None
                };
                if args.len() > 2 {
                    for extra in &args[2..] {
                        let _ = self.check_expr(extra, span);
                    }
                    self.error(
                        span,
                        format!("断言! 最多接受 2 个参数，实际传入 {} 个", args.len()),
                        format!(
                            "assert! accepts at most 2 arguments but {} were supplied",
                            args.len()
                        ),
                    );
                }
                HirExpr {
                    kind: HirExprKind::Assert {
                        cond: Box::new(cond),
                        message,
                    },
                    ty: Ty::Void,
                    span,
                }
            }
            "恐慌" | "panic" => {
                if self.in_drop {
                    self.error(
                        span,
                        "析构方法内禁止使用 恐慌!（析构过程中不能再次恐慌）",
                        "恐慌!/panic! is forbidden inside 析构/Drop (dropping must not panic)",
                    );
                }
                let message = if args.is_empty() {
                    "恐慌 (panic)".to_string()
                } else {
                    match &args[0] {
                        Expr::StringLit(text) => text.clone(),
                        other => {
                            let _ = self.check_expr(other, span);
                            self.error(
                                span,
                                "恐慌! 的参数必须是字符串字面量",
                                "the argument of panic! must be a string literal",
                            );
                            "恐慌 (panic)".to_string()
                        }
                    }
                };
                if args.len() > 1 {
                    for extra in &args[1..] {
                        let _ = self.check_expr(extra, span);
                    }
                    self.error(
                        span,
                        format!("恐慌! 最多接受 1 个参数，实际传入 {} 个", args.len()),
                        format!(
                            "panic! accepts at most 1 argument but {} were supplied",
                            args.len()
                        ),
                    );
                }
                HirExpr {
                    kind: HirExprKind::Panic {
                        message,
                        line: span.start_line,
                        col: span.start_col,
                    },
                    ty: Ty::Never,
                    span,
                }
            }
            "忘记" | "forget" => {
                if args.len() != 1 {
                    self.error(
                        span,
                        format!("忘记! 需要恰好 1 个参数，实际传入 {} 个", args.len()),
                        format!(
                            "forget requires exactly 1 argument but {} were supplied",
                            args.len()
                        ),
                    );
                    for arg in args {
                        let _ = self.check_expr(arg, span);
                    }
                    return self.dummy(span, Ty::Void);
                }
                let value = self.check_expr(&args[0], span);
                HirExpr {
                    kind: HirExprKind::Forget(Box::new(value)),
                    ty: Ty::Void,
                    span,
                }
            }
            other => {
                for arg in args {
                    let _ = self.check_expr(arg, span);
                }
                self.error(
                    span,
                    format!(
                        "Mx 支持：宏 '{other}!' 尚未实现（M1 暂不支持宏 '{other}!'；M2 仅支持 打印!/print!、断言!/assert!、格式!/format!、恐慌!/panic!、忘记!/forget!）"
                    ),
                    format!(
                        "requires Mx support: macro '{other}!' is not yet implemented (M1 does not yet support macro '{other}!'; M2 supports 打印!/print!, 断言!/assert!, 格式!/format!, 恐慌!/panic!, 忘记!/forget!; supported in Mx)"
                    ),
                );
                self.dummy(span, Ty::Void)
            }
        }
    }

    /// 格式化实参：基础类型保持原样；实现内建 `显示` 的类型改写为 `类型::显示(&值)`，
    /// 返回值统一为 `字符串`，交给动态格式化运行时追加。
    fn coerce_format_arg(
        &mut self,
        zh_name: &str,
        en_name: &str,
        expr: HirExpr,
        span: Span,
    ) -> HirExpr {
        if matches!(
            expr.ty,
            Ty::I64 | Ty::F64 | Ty::Bool | Ty::Char | Ty::String | Ty::OwnedString | Ty::Never
        ) {
            return expr;
        }
        // 引用实参先剥离引用再查找其目标类型的 显示 实现。
        let mut target_ty = expr.ty.clone();
        let mut ref_depth = 0;
        while let Ty::Ref(inner, _) = target_ty.clone() {
            target_ty = *inner;
            ref_depth += 1;
        }
        let display_method = self
            .trait_impls
            .iter()
            .find(|item| item.trait_name == "显示" && item.target == target_ty)
            .and_then(|item| item.method.clone());
        if let Some(func) = display_method {
            let receiver = if matches!(expr.ty, Ty::Ref(..)) {
                let mut current = expr;
                // 多级引用时解引用到单层引用，满足 &self 接收者。
                while ref_depth > 1 {
                    let inner_ty = match current.ty.clone() {
                        Ty::Ref(inner, _) => *inner,
                        other => other,
                    };
                    current = HirExpr {
                        kind: HirExprKind::Deref {
                            expr: Box::new(current),
                        },
                        ty: inner_ty,
                        span,
                    };
                    ref_depth -= 1;
                }
                current
            } else {
                HirExpr {
                    kind: HirExprKind::BorrowExpr {
                        target: Box::new(expr),
                        mutable: false,
                    },
                    ty: Ty::Ref(Box::new(target_ty), false),
                    span,
                }
            };
            return HirExpr {
                kind: HirExprKind::Call {
                    func,
                    args: vec![receiver],
                },
                ty: Ty::OwnedString,
                span,
            };
        }
        self.error(
            span,
            format!(
                "{zh_name}! 的格式化参数仅支持整数、浮点、布尔、字符或字符串，实际为 '{}'",
                expr.ty.name_zh()
            ),
            format!(
                "{en_name}! format arguments support only integers, floats, bools, chars, or strings, found '{}'",
                expr.ty.name_en()
            ),
        );
        expr
    }

    fn check_format_macro(
        &mut self,
        zh_name: &str,
        en_name: &str,
        args: &[Expr],
        span: Span,
    ) -> (String, Vec<HirExpr>, usize) {
        let mut fmt = String::new();
        let mut had_format = false;
        if args.is_empty() {
            self.error(
                span,
                format!("{zh_name}! 至少需要一个格式字符串字面量参数"),
                format!("{en_name}! requires at least one format string literal argument"),
            );
            return (fmt, Vec::new(), 0);
        }
        match &args[0] {
            Expr::StringLit(text) => {
                fmt = text.clone();
                had_format = true;
            }
            _ => {
                self.error(
                    span,
                    format!("{zh_name}! 的第一个参数必须是字符串字面量"),
                    format!("the first argument of {en_name}! must be a string literal"),
                );
            }
        }

        let mut parts = Vec::new();
        let mut format_valid = false;
        if had_format {
            match parse_format(&fmt) {
                Ok(parsed) => {
                    parts = parsed;
                    format_valid = true;
                }
                Err((zh, en)) => {
                    self.error(span, zh, en);
                }
            }
        }

        // 分离位置实参与命名实参（`名字 = 表达式`）。
        let mut positional = Vec::new();
        let mut named: Vec<(String, HirExpr)> = Vec::new();
        for arg in &args[1..] {
            if let Expr::NamedArg { name, value, .. } = arg {
                let checked = self.check_expr(value, span);
                let checked = self.coerce_format_arg(zh_name, en_name, checked, span);
                if named.iter().any(|(existing, _)| existing == name) {
                    self.error(
                        span,
                        format!("{zh_name}! 重复的命名实参 '{name}'"),
                        format!("duplicate named argument '{name}' in {en_name}!"),
                    );
                } else {
                    named.push((name.clone(), checked));
                }
            } else {
                let checked = self.check_expr(arg, span);
                let checked = self.coerce_format_arg(zh_name, en_name, checked, span);
                positional.push(checked);
            }
        }

        if !format_valid {
            return (fmt, positional, 0);
        }

        let positional_count = parts
            .iter()
            .filter(|part| matches!(part, li_hir::FormatPart::Placeholder))
            .count();
        let placeholders = parts
            .iter()
            .filter(|part| {
                matches!(
                    part,
                    li_hir::FormatPart::Placeholder | li_hir::FormatPart::Named(_)
                )
            })
            .count();
        let positional_len = positional.len();

        let mut resolved_fmt = String::new();
        let mut hargs = Vec::with_capacity(placeholders);
        let mut positional_iter = positional.into_iter();
        let mut used_named = vec![false; named.len()];
        for part in parts {
            match part {
                li_hir::FormatPart::Text(text) => resolved_fmt.push_str(text),
                li_hir::FormatPart::Literal('{') => resolved_fmt.push_str("{{"),
                li_hir::FormatPart::Literal('}') => resolved_fmt.push_str("}}"),
                li_hir::FormatPart::Literal(ch) => resolved_fmt.push(ch),
                li_hir::FormatPart::Placeholder => {
                    resolved_fmt.push_str("{}");
                    if let Some(expr) = positional_iter.next() {
                        hargs.push(expr);
                    }
                }
                li_hir::FormatPart::Named(name) => {
                    resolved_fmt.push_str("{}");
                    if let Some(index) = named.iter().position(|(key, _)| key == name) {
                        used_named[index] = true;
                        hargs.push(named[index].1.clone());
                    } else if let Some(id) = self.lookup_local(name) {
                        let ty = self.local_ty(id);
                        let captured = HirExpr {
                            kind: HirExprKind::Local(id),
                            ty,
                            span,
                        };
                        hargs.push(self.coerce_format_arg(zh_name, en_name, captured, span));
                    } else {
                        self.error(
                            span,
                            format!(
                                "格式占位符 '{{{name}}}' 未找到同名命名实参或局部变量"
                            ),
                            format!(
                                "format placeholder '{{{name}}}' has no matching named argument or local variable"
                            ),
                        );
                        hargs.push(self.dummy(span, Ty::I64));
                    }
                }
            }
        }

        if positional_count != positional_len {
            self.error(
                span,
                format!(
                    "{zh_name}! 的格式占位符数量为 {positional_count}，但提供了 {positional_len} 个参数"
                ),
                format!(
                    "{en_name}! has {positional_count} '{{}}' placeholders but {positional_len} arguments were provided"
                ),
            );
        }
        for (index, (name, _)) in named.iter().enumerate() {
            if !used_named[index] {
                self.error(
                    span,
                    format!("{zh_name}! 的命名实参 '{name}' 未被格式字符串使用"),
                    format!("named argument '{name}' is unused in {en_name}!"),
                );
            }
        }
        (resolved_fmt, hargs, placeholders)
    }

    fn check_if(
        &mut self,
        cond: &Expr,
        then_block: &Block,
        else_branch: Option<&Expr>,
        span: Span,
    ) -> HirExpr {
        let cond_hir = self.check_expr(cond, span);
        if cond_hir.ty != Ty::Bool {
            self.error(
                span,
                format!("如果条件必须是布尔类型，实际为 '{}'", cond_hir.ty.name_zh()),
                format!(
                    "if condition must be bool, found '{}'",
                    cond_hir.ty.name_en()
                ),
            );
        }
        let then_hir = self.check_block(then_block);
        if let Some(else_ast) = else_branch {
            let else_hir = self.check_expr(else_ast, span);
            let then_ty = then_hir.ty.clone();
            let else_ty = else_hir.ty.clone();
            let ty = if then_ty == else_ty {
                then_ty
            } else if then_ty == Ty::Never {
                else_ty
            } else if else_ty == Ty::Never {
                then_ty
            } else {
                self.error(
                    span,
                    format!(
                        "如果/否则 两个分支类型不一致：真分支为 '{}'，否则分支为 '{}'",
                        then_ty.name_zh(),
                        else_ty.name_zh()
                    ),
                    format!(
                        "if/else branches have incompatible types: then branch is '{}', else branch is '{}'",
                        then_ty.name_en(),
                        else_ty.name_en()
                    ),
                );
                if then_ty == Ty::Void {
                    else_ty
                } else {
                    then_ty
                }
            };
            HirExpr {
                kind: HirExprKind::If {
                    cond: Box::new(cond_hir),
                    then_block: then_hir,
                    else_branch: Some(Box::new(else_hir)),
                },
                ty,
                span,
            }
        } else {
            if !matches!(then_hir.ty, Ty::Void | Ty::Never) {
                self.error(
                    span,
                    format!(
                        "没有否则分支的 如果 表达式必须为 空 类型，实际真分支为 '{}'",
                        then_hir.ty.name_zh()
                    ),
                    format!(
                        "an if expression without else must be void, but its then branch has type '{}'",
                        then_hir.ty.name_en()
                    ),
                );
            }
            HirExpr {
                kind: HirExprKind::If {
                    cond: Box::new(cond_hir),
                    then_block: then_hir,
                    else_branch: None,
                },
                ty: Ty::Void,
                span,
            }
        }
    }

    fn check_for(&mut self, var: &str, iter: &Expr, body: &Block, span: Span) -> HirExpr {
        let mut start_hir = self.dummy(span, Ty::I64);
        let mut end_hir = self.dummy(span, Ty::I64);

        let is_range_call = matches!(
            iter,
            Expr::Call { callee, .. }
                if matches!(strip_parens(callee), Expr::Ident(name) if name == "范围" || name == "range")
        );

        if is_range_call {
            let Expr::Call {
                args,
                span: call_span,
                ..
            } = iter
            else {
                unreachable!()
            };
            if args.len() != 2 {
                self.error(
                    *call_span,
                    format!(
                        "范围(...) 需要恰好 2 个参数（起始, 结束），实际传入 {} 个",
                        args.len()
                    ),
                    format!(
                        "范围(...) expects exactly 2 arguments (start, end) but {} were supplied",
                        args.len()
                    ),
                );
                let mut checked: Vec<HirExpr> = args
                    .iter()
                    .map(|arg| self.check_expr(arg, *call_span))
                    .collect();
                if !checked.is_empty() {
                    start_hir = checked.remove(0);
                }
                if !checked.is_empty() {
                    end_hir = checked.remove(0);
                }
            } else {
                start_hir = self.check_expr(&args[0], *call_span);
                end_hir = self.check_expr(&args[1], *call_span);
            }
            if start_hir.ty != Ty::I64 {
                self.error(
                    span,
                    format!(
                        "范围(...) 的起始值必须是整数类型，实际为 '{}'",
                        start_hir.ty.name_zh()
                    ),
                    format!(
                        "the start of 范围(...) must be an integer, found '{}'",
                        start_hir.ty.name_en()
                    ),
                );
            }
            if end_hir.ty != Ty::I64 {
                self.error(
                    span,
                    format!(
                        "范围(...) 的结束值必须是整数类型，实际为 '{}'",
                        end_hir.ty.name_zh()
                    ),
                    format!(
                        "the end of 范围(...) must be an integer, found '{}'",
                        end_hir.ty.name_en()
                    ),
                );
            }
        } else {
            let _ = self.check_expr(iter, span);
            self.error(
                span,
                "M2 对于循环仅支持 范围(起始, 结束)（左闭右开；迭代器适配器属于 Mx 支持）",
                "M2 for loops only support 范围(start, end) (half-open range; iterator adapters require Mx support)",
            );
        }

        self.scopes.push(HashMap::new());
        let id = LocalId(self.locals.len() as u32);
        self.locals.push(HirLocal {
            id,
            name: var.to_string(),
            ty: Ty::I64,
            mutable: false,
            span,
        });
        if let Some(scope) = self.scopes.last_mut() {
            scope.insert(var.to_string(), id);
        }
        self.loop_depth += 1;
        let body_hir = self.check_block(body);
        self.loop_depth -= 1;
        self.scopes.pop();

        HirExpr {
            kind: HirExprKind::ForRange {
                var: id,
                start: Box::new(start_hir),
                end: Box::new(end_hir),
                body: body_hir,
            },
            ty: Ty::Void,
            span,
        }
    }
}

fn canonical_type_name(name: &str) -> &str {
    match name {
        "int" | "i64" => "整数",
        "float" | "f64" => "浮点",
        "bool" => "布尔",
        "char" => "字符",
        "void" | "null" => "空",
        "str" => "字符串切片",
        "string" | "String" => "字符串",
        "list" | "List" | "vec" | "Vec" => "列表",
        "set" | "Set" => "集合",
        "dict" | "map" | "Map" | "Dict" => "字典",
        "box" | "Box" => "装箱",
        "rc" | "Rc" => "共享指针",
        "arc" | "Arc" => "原子共享指针",
        "cell" | "Cell" => "单元",
        "refcell" | "RefCell" => "引用单元",
        "UnsafeCell" | "unsafe_cell" => "不安全单元",
        "option" | "Option" => "选项",
        "result" | "Result" => "结果",
        other => other,
    }
}

fn is_alloc_type_name(name: &str) -> bool {
    matches!(
        name,
        "列表"
            | "集合"
            | "字典"
            | "装箱"
            | "共享指针"
            | "原子共享指针"
            | "单元"
            | "引用单元"
            | "不安全单元"
            | "字符串"
    )
}

fn has_internal_attr(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|a| {
        matches!(
            a.name.as_str(),
            "内部" | "internal" | "允许不安全" | "allow_unsafe"
        )
    })
}

fn type_args_name(args: &[Ty]) -> String {
    args.iter()
        .map(|ty| ty.name_zh())
        .collect::<Vec<_>>()
        .join(",")
}

fn concrete_type_name(base: &str, args: &[Ty]) -> String {
    if args.is_empty() {
        base.to_string()
    } else {
        format!("{}<{}>", base, type_args_name(args))
    }
}

fn bind_generic_params(params: &[GenericParam], args: &[Ty]) -> Option<HashMap<String, Ty>> {
    if params.len() != args.len() {
        return None;
    }
    let mut subst = HashMap::new();
    for (param, arg) in params.iter().zip(args.iter()) {
        subst.insert(param.name.clone(), arg.clone());
    }
    Some(subst)
}

/// 将参数类型表达式（可能含泛型参数）与实际实参类型简单统一，用于关联函数类型推断。
fn unify_type_expr_with_ty(
    param: &TypeExpr,
    actual: &Ty,
    generic_names: &[String],
    subst: &mut HashMap<String, Ty>,
) {
    match &param.form {
        TypeForm::Named => {
            if param.path.len() == 1
                && param.generic_args.is_empty()
                && generic_names.iter().any(|name| name == &param.path[0])
            {
                subst
                    .entry(param.path[0].clone())
                    .or_insert_with(|| actual.clone());
            }
        }
        TypeForm::Ref { inner, .. } => {
            let inner_actual = match actual {
                Ty::Ref(inner_ty, _) | Ty::Slice(inner_ty, _) => inner_ty.as_ref(),
                other => other,
            };
            unify_type_expr_with_ty(inner, inner_actual, generic_names, subst);
        }
        TypeForm::Tuple(params) => {
            if let Ty::Tuple(actuals) = actual {
                for (p, a) in params.iter().zip(actuals.iter()) {
                    unify_type_expr_with_ty(p, a, generic_names, subst);
                }
            }
        }
        _ => {}
    }
}

enum Callee {
    Ident(String),
    Path(Vec<String>),
    Generic {
        segments: Vec<String>,
        type_args: Vec<TypeExpr>,
    },
    Other,
}

fn strip_parens(expr: &Expr) -> &Expr {
    let mut current = expr;
    while let Expr::Paren { inner, .. } = current {
        current = inner;
    }
    current
}

fn extract_callee(expr: &Expr) -> Callee {
    match strip_parens(expr) {
        Expr::Ident(name) => Callee::Ident(name.clone()),
        Expr::Path { segments, .. } => Callee::Path(segments.clone()),
        Expr::Generic {
            segments,
            type_args,
            ..
        } => Callee::Generic {
            segments: segments.clone(),
            type_args: type_args.clone(),
        },
        _ => Callee::Other,
    }
}

fn generic_symbol_name(fname: &str, template: &FuncDecl, subst: &HashMap<String, Ty>) -> String {
    let args: Vec<Ty> = template
        .generics
        .iter()
        .filter_map(|p| subst.get(&p.name).cloned())
        .collect();
    format!("{}<{}>", fname, type_args_name(&args))
}

fn is_borrow_place(expr: &HirExpr) -> bool {
    matches!(
        &expr.kind,
        HirExprKind::Local(_)
            | HirExprKind::Global(_)
            | HirExprKind::Field { .. }
            | HirExprKind::TupleField { .. }
            | HirExprKind::Deref { .. }
    )
}

fn is_const_expr(expr: &HirExpr) -> bool {
    match &expr.kind {
        HirExprKind::IntLit(_)
        | HirExprKind::FloatLit(_)
        | HirExprKind::CharLit(_)
        | HirExprKind::BoolLit(_)
        | HirExprKind::StringLit(_)
        | HirExprKind::Null
        | HirExprKind::Global(_) => true,
        HirExprKind::Unary { expr, .. } => is_const_expr(expr),
        HirExprKind::Binary { lhs, rhs, .. } => is_const_expr(lhs) && is_const_expr(rhs),
        HirExprKind::Tuple { elems } => elems.iter().all(is_const_expr),
        HirExprKind::StructLit { fields, .. } | HirExprKind::EnumLit { fields, .. } => {
            fields.iter().all(|(_, value)| is_const_expr(value))
        }
        _ => false,
    }
}

fn map_int_op(op: BinaryOp) -> HirBinaryOp {
    match op {
        BinaryOp::Or => HirBinaryOp::Or,
        BinaryOp::And => HirBinaryOp::And,
        BinaryOp::Eq => HirBinaryOp::Eq,
        BinaryOp::Ne => HirBinaryOp::Ne,
        BinaryOp::Lt => HirBinaryOp::Lt,
        BinaryOp::Gt => HirBinaryOp::Gt,
        BinaryOp::Le => HirBinaryOp::Le,
        BinaryOp::Ge => HirBinaryOp::Ge,
        BinaryOp::BitOr => HirBinaryOp::BitOr,
        BinaryOp::BitXor => HirBinaryOp::BitXor,
        BinaryOp::BitAnd => HirBinaryOp::BitAnd,
        BinaryOp::Shl => HirBinaryOp::Shl,
        BinaryOp::Shr => HirBinaryOp::Shr,
        BinaryOp::ShlPercent => HirBinaryOp::ShlPercent,
        BinaryOp::Add => HirBinaryOp::Add,
        BinaryOp::Sub => HirBinaryOp::Sub,
        BinaryOp::AddPercent => HirBinaryOp::AddPercent,
        BinaryOp::AddPipe => HirBinaryOp::AddPipe,
        BinaryOp::SubPercent => HirBinaryOp::SubPercent,
        BinaryOp::SubPipe => HirBinaryOp::SubPipe,
        BinaryOp::Mul => HirBinaryOp::Mul,
        BinaryOp::Div => HirBinaryOp::Div,
        BinaryOp::Rem => HirBinaryOp::Rem,
        BinaryOp::MulPercent => HirBinaryOp::MulPercent,
        BinaryOp::MulPipe => HirBinaryOp::MulPipe,
    }
}

fn op_symbol(op: BinaryOp) -> &'static str {
    map_int_op(op).symbol()
}

fn expr_always_diverges(expr: &HirExpr) -> bool {
    match &expr.kind {
        HirExprKind::Return { .. }
        | HirExprKind::Break
        | HirExprKind::Continue
        | HirExprKind::Panic { .. } => true,
        HirExprKind::Block(block) => block_always_diverges(block),
        HirExprKind::If {
            then_block,
            else_branch: Some(else_branch),
            ..
        } => block_always_diverges(then_block) && expr_always_diverges(else_branch),
        HirExprKind::Match { arms, .. } if !arms.is_empty() => {
            arms.iter().all(|arm| expr_always_diverges(&arm.body))
        }
        _ => false,
    }
}

fn block_always_diverges(block: &HirBlock) -> bool {
    for stmt in &block.stmts {
        match stmt {
            HirStmt::Let { init, .. } if expr_always_diverges(init) => return true,
            HirStmt::Assign { value, .. } if expr_always_diverges(value) => return true,
            HirStmt::Expr(expr) if expr_always_diverges(expr) => return true,
            _ => {}
        }
    }
    block
        .tail
        .as_ref()
        .is_some_and(|tail| expr_always_diverges(tail))
}

#[derive(Default)]
struct Coverage {
    wildcard: bool,
    bools: (bool, bool),
    enum_name: Option<String>,
    variants: HashSet<u32>,
}

struct OrCtx {
    first_ids: HashMap<String, LocalId>,
    after_first: bool,
    current_seen: HashSet<String>,
}

impl TypeChecker {
    fn check_match(&mut self, scrutinee: &Expr, arms: &[MatchArm], span: Span) -> HirExpr {
        let scrutinee_hir = self.check_expr(scrutinee, span);
        let scrut_ty = scrutinee_hir.ty.clone();
        if arms.is_empty() {
            self.error(
                span,
                "匹配表达式至少需要一个分支",
                "match expression must have at least one arm",
            );
        }
        let mut hir_arms = Vec::new();
        let mut result_ty: Option<Ty> = None;
        let mut coverage = Coverage::default();
        for (index, arm) in arms.iter().enumerate() {
            let mut bindings: HashMap<String, LocalId> = HashMap::new();
            let pattern = self.check_pattern(&arm.pattern, &scrut_ty, &mut bindings, arm.span);
            self.scopes.push(bindings.clone());
            let body = self.check_expr(&arm.body, arm.span);
            self.scopes.pop();
            match &result_ty {
                None => result_ty = Some(body.ty.clone()),
                Some(existing) if *existing == body.ty => {}
                Some(existing) if *existing == Ty::Never => result_ty = Some(body.ty.clone()),
                Some(_) if body.ty == Ty::Never => {}
                Some(existing) => {
                    let existing = existing.clone();
                    self.error(
                        arm.span,
                        format!(
                            "匹配分支类型不一致：期望 '{}'，第 {} 个分支为 '{}'",
                            existing.name_zh(),
                            index + 1,
                            body.ty.name_zh()
                        ),
                        format!(
                            "match arm types are incompatible: expected '{}' but arm {} has type '{}'",
                            existing.name_en(),
                            index + 1,
                            body.ty.name_en()
                        ),
                    );
                }
            }
            self.collect_coverage(&pattern, &scrut_ty, &mut coverage);
            hir_arms.push(li_hir::HirMatchArm {
                pattern,
                body,
                span: arm.span,
            });
        }
        if !arms.is_empty() && !self.is_exhaustive(&scrut_ty, &coverage) {
            self.error(
                span,
                format!(
                    "匹配表达式未覆盖所有情况（非穷尽匹配，类型 '{}'）",
                    scrut_ty.name_zh()
                ),
                format!(
                    "match expression is not exhaustive (missing cases for type '{}')",
                    scrut_ty.name_en()
                ),
            );
        }
        let ty = result_ty.unwrap_or(Ty::Void);
        HirExpr {
            kind: HirExprKind::Match {
                scrutinee: Box::new(scrutinee_hir),
                arms: hir_arms,
            },
            ty,
            span,
        }
    }

    fn bind_pattern_var(
        &mut self,
        name: &str,
        ty: &Ty,
        span: Span,
        bindings: &mut HashMap<String, LocalId>,
        or_ctx: &mut Option<OrCtx>,
    ) -> LocalId {
        if let Some(ctx) = or_ctx.as_mut() {
            if ctx.after_first {
                if let Some(&id) = ctx.first_ids.get(name) {
                    let existing_ty = self.local_ty(id);
                    if &existing_ty != ty {
                        self.error(
                            span,
                            format!(
                                "或模式绑定变量 '{name}' 类型不一致：'{}' 与 '{}'",
                                existing_ty.name_zh(),
                                ty.name_zh()
                            ),
                            format!(
                                "or-pattern binding '{name}' has inconsistent types: '{}' vs '{}'",
                                existing_ty.name_en(),
                                ty.name_en()
                            ),
                        );
                    }
                    ctx.current_seen.insert(name.to_string());
                    bindings.entry(name.to_string()).or_insert(id);
                    return id;
                }
                self.error(
                    span,
                    format!(
                        "或模式的每个分支必须绑定相同的变量（分支新增了 '{name}'）"
                    ),
                    format!(
                        "every alternative of an or-pattern must bind the same variables (new binding '{name}')"
                    ),
                );
            }
        }
        if let Some(&id) = bindings.get(name) {
            let existing_ty = self.local_ty(id);
            if &existing_ty != ty {
                self.error(
                    span,
                    format!(
                        "变量 '{name}' 在模式中重复绑定且类型不一致"
                    ),
                    format!("variable '{name}' is bound more than once in the pattern with a different type"),
                );
            } else {
                self.error(
                    span,
                    format!("变量 '{name}' 在同一个模式中重复绑定"),
                    format!("variable '{name}' is bound more than once in the same pattern"),
                );
            }
            return id;
        }
        let id = LocalId(self.locals.len() as u32);
        self.locals.push(HirLocal {
            id,
            name: name.to_string(),
            ty: ty.clone(),
            mutable: false,
            span,
        });
        bindings.insert(name.to_string(), id);
        if let Some(ctx) = or_ctx.as_mut() {
            if !ctx.after_first {
                ctx.first_ids.insert(name.to_string(), id);
            }
        }
        id
    }

    fn pattern_type_error(&mut self, span: Span, expected: &str, actual: &Ty) {
        self.error(
            span,
            format!(
                "模式类型不匹配：期望 '{}'，实际为 '{}'",
                expected,
                actual.name_zh()
            ),
            format!(
                "pattern type mismatch: expected '{}', found '{}'",
                expected,
                actual.name_en()
            ),
        );
    }

    fn check_pattern(
        &mut self,
        pat: &Pattern,
        ty: &Ty,
        bindings: &mut HashMap<String, LocalId>,
        span: Span,
    ) -> HirPattern {
        self.check_pattern_inner(pat, ty, bindings, span, &mut None)
    }

    fn check_pattern_inner(
        &mut self,
        pat: &Pattern,
        ty: &Ty,
        bindings: &mut HashMap<String, LocalId>,
        span: Span,
        or_ctx: &mut Option<OrCtx>,
    ) -> HirPattern {
        match pat {
            Pattern::Wild => HirPattern::Wild,
            Pattern::Ident(name) => {
                if let Some((_enum_name, variant_index)) = self.unit_variant(ty, name) {
                    return HirPattern::Enum {
                        enum_name: match ty {
                            Ty::Enum(n) => n.clone(),
                            _ => String::new(),
                        },
                        variant_index,
                        fields: Vec::new(),
                    };
                }
                let id = self.bind_pattern_var(name, ty, span, bindings, or_ctx);
                HirPattern::Bind(id)
            }
            Pattern::Literal(lit) => match lit {
                LiteralPattern::Int(value) => {
                    if *ty != Ty::I64 {
                        self.pattern_type_error(span, "整数", ty);
                    }
                    HirPattern::Int(*value)
                }
                LiteralPattern::Float(value) => {
                    if *ty != Ty::F64 {
                        self.pattern_type_error(span, "浮点", ty);
                    }
                    HirPattern::Float(*value)
                }
                LiteralPattern::Bool(value) => {
                    if *ty != Ty::Bool {
                        self.pattern_type_error(span, "布尔", ty);
                    }
                    HirPattern::Bool(*value)
                }
                LiteralPattern::Char(value) => {
                    if *ty != Ty::Char {
                        self.pattern_type_error(span, "字符", ty);
                    }
                    HirPattern::Char(*value)
                }
                LiteralPattern::String(value) => {
                    if *ty != Ty::String {
                        self.pattern_type_error(span, "字符串切片", ty);
                    }
                    HirPattern::String(value.clone())
                }
                LiteralPattern::Null => {
                    if *ty != Ty::Void {
                        self.pattern_type_error(span, "空", ty);
                    }
                    HirPattern::Null
                }
            },
            Pattern::Variant {
                segments,
                fields,
                span: vspan,
            } => {
                let Ty::Enum(actual_enum) = ty else {
                    self.pattern_type_error(*vspan, "枚举", ty);
                    self.resolve_variant_fields_without_types(fields, bindings, span, or_ctx);
                    return HirPattern::Wild;
                };
                let mut enum_name = if segments.len() >= 2 {
                    segments[segments.len() - 2].clone()
                } else {
                    segments
                        .first()
                        .cloned()
                        .unwrap_or_else(|| actual_enum.clone())
                };
                let variant_name = segments.last().cloned().unwrap_or_default();
                if &enum_name != actual_enum {
                    let actual_base = actual_enum.split('<').next().unwrap_or(actual_enum);
                    if canonical_type_name(&enum_name) == actual_base {
                        enum_name = actual_enum.clone();
                    }
                }
                if &enum_name != actual_enum {
                    self.error(
                        *vspan,
                        format!(
                            "枚举模式路径 '{enum_name}::{variant_name}' 与被匹配类型 '{actual_enum}' 不一致"
                        ),
                        format!(
                            "enum pattern path '{enum_name}::{variant_name}' does not match scrutinee type '{actual_enum}'"
                        ),
                    );
                }
                let Some(variants) = self.enum_variants.get(actual_enum).cloned() else {
                    return HirPattern::Wild;
                };
                let Some((variant_index, (_, field_defs, is_tuple))) = variants
                    .iter()
                    .enumerate()
                    .find(|(_, (name, _, _))| name == &variant_name)
                    .map(|(i, v)| (i, v.clone()))
                else {
                    self.error(
                        *vspan,
                        format!("枚举 '{actual_enum}' 没有变体 '{variant_name}'"),
                        format!("enum '{actual_enum}' has no variant '{variant_name}'"),
                    );
                    self.resolve_variant_fields_without_types(fields, bindings, span, or_ctx);
                    return HirPattern::Wild;
                };
                let mut out_fields = Vec::new();
                match fields {
                    PatternFields::Unit => {
                        if !field_defs.is_empty() {
                            self.error(
                                *vspan,
                                format!(
                                    "枚举变体 '{actual_enum}::{variant_name}' 需要 {} 个载荷模式，实际为单元模式",
                                    field_defs.len()
                                ),
                                format!(
                                    "enum variant '{actual_enum}::{variant_name}' expects {} payload pattern(s), found a unit pattern",
                                    field_defs.len()
                                ),
                            );
                        }
                    }
                    PatternFields::Tuple(pats) => {
                        if !is_tuple && !field_defs.is_empty() {
                            self.error(
                                *vspan,
                                format!(
                                    "枚举变体 '{actual_enum}::{variant_name}' 是结构体变体，需使用 {{ 字段: 模式 }} 语法"
                                ),
                                format!(
                                    "enum variant '{actual_enum}::{variant_name}' is a struct variant; use {{ field: pattern }} syntax"
                                ),
                            );
                        }
                        if pats.len() != field_defs.len() {
                            self.error(
                                *vspan,
                                format!(
                                    "枚举变体 '{actual_enum}::{variant_name}' 需要 {} 个载荷模式，实际提供 {} 个",
                                    field_defs.len(),
                                    pats.len()
                                ),
                                format!(
                                    "enum variant '{actual_enum}::{variant_name}' expects {} payload pattern(s), found {}",
                                    field_defs.len(),
                                    pats.len()
                                ),
                            );
                        }
                        for (index, pat) in pats.iter().enumerate() {
                            let field_ty = field_defs
                                .get(index)
                                .map(|(_, t)| t.clone())
                                .unwrap_or(Ty::I64);
                            let sub =
                                self.check_pattern_inner(pat, &field_ty, bindings, span, or_ctx);
                            out_fields.push((index as u32, sub));
                        }
                    }
                    PatternFields::Struct(named) => {
                        if is_tuple && !field_defs.is_empty() {
                            self.error(
                                *vspan,
                                format!(
                                    "枚举变体 '{actual_enum}::{variant_name}' 是元组变体，需使用 (模式, ...) 语法"
                                ),
                                format!(
                                    "enum variant '{actual_enum}::{variant_name}' is a tuple variant; use (pattern, ...) syntax"
                                ),
                            );
                        }
                        let mut seen = HashSet::new();
                        for (fname, pat) in named {
                            let Some(index) = field_defs.iter().position(|(name, _)| name == fname)
                            else {
                                self.error(
                                    *vspan,
                                    format!(
                                        "枚举变体 '{actual_enum}::{variant_name}' 没有字段 '{fname}'"
                                    ),
                                    format!(
                                        "enum variant '{actual_enum}::{variant_name}' has no field '{fname}'"
                                    ),
                                );
                                continue;
                            };
                            if !seen.insert(index) {
                                self.error(
                                    *vspan,
                                    format!("模式中字段 '{fname}' 重复出现"),
                                    format!(
                                        "field '{fname}' appears more than once in the pattern"
                                    ),
                                );
                            }
                            let field_ty = field_defs[index].1.clone();
                            let sub =
                                self.check_pattern_inner(pat, &field_ty, bindings, span, or_ctx);
                            out_fields.push((index as u32, sub));
                        }
                        for (index, (fname, _)) in field_defs.iter().enumerate() {
                            if !seen.contains(&index) {
                                self.error(
                                    *vspan,
                                    format!("枚举变体模式缺少字段 '{fname}'"),
                                    format!("enum variant pattern is missing field '{fname}'"),
                                );
                            }
                        }
                        out_fields.sort_by_key(|(idx, _)| *idx);
                    }
                }
                HirPattern::Enum {
                    enum_name: actual_enum.clone(),
                    variant_index: variant_index as u32,
                    fields: out_fields,
                }
            }
            Pattern::Struct {
                name,
                fields,
                span: sspan,
            } => {
                let Ty::Struct(actual) = ty else {
                    self.pattern_type_error(*sspan, "结构体", ty);
                    for (_, p) in fields {
                        let _ = self.check_pattern_inner(p, &Ty::I64, bindings, span, or_ctx);
                    }
                    return HirPattern::Wild;
                };
                let short_name = name.rsplit("::").next().unwrap_or(name);
                if short_name != actual {
                    self.error(
                        *sspan,
                        format!("结构体模式 '{name}' 与被匹配类型 '{actual}' 不一致"),
                        format!("struct pattern '{name}' does not match scrutinee type '{actual}'"),
                    );
                }
                let Some(field_defs) = self.struct_fields.get(actual).cloned() else {
                    return HirPattern::Wild;
                };
                let mut seen = HashSet::new();
                let mut out_fields = Vec::new();
                for (fname, pat) in fields {
                    let Some(index) = field_defs.iter().position(|(name, _)| name == fname) else {
                        self.error(
                            *sspan,
                            format!("结构体 '{actual}' 没有字段 '{fname}'"),
                            format!("struct '{actual}' has no field '{fname}'"),
                        );
                        continue;
                    };
                    if !seen.insert(index) {
                        self.error(
                            *sspan,
                            format!("模式中字段 '{fname}' 重复出现"),
                            format!("field '{fname}' appears more than once in the pattern"),
                        );
                    }
                    let field_ty = field_defs[index].1.clone();
                    let sub = self.check_pattern_inner(pat, &field_ty, bindings, span, or_ctx);
                    out_fields.push((index as u32, sub));
                }
                for (index, (fname, _)) in field_defs.iter().enumerate() {
                    if !seen.contains(&index) {
                        self.error(
                            *sspan,
                            format!("结构体模式缺少字段 '{fname}'"),
                            format!("struct pattern is missing field '{fname}'"),
                        );
                    }
                }
                out_fields.sort_by_key(|(idx, _)| *idx);
                HirPattern::Struct {
                    name: actual.clone(),
                    fields: out_fields,
                }
            }
            Pattern::Tuple(pats, sspan) => {
                let Ty::Tuple(elems) = ty else {
                    self.pattern_type_error(*sspan, "元组", ty);
                    for p in pats {
                        let _ = self.check_pattern_inner(p, &Ty::I64, bindings, span, or_ctx);
                    }
                    return HirPattern::Wild;
                };
                if pats.len() != elems.len() {
                    self.error(
                        *sspan,
                        format!(
                            "元组模式需要 {} 个元素，实际提供 {} 个",
                            elems.len(),
                            pats.len()
                        ),
                        format!(
                            "tuple pattern expects {} element(s), found {}",
                            elems.len(),
                            pats.len()
                        ),
                    );
                }
                let mut out = Vec::new();
                for (index, p) in pats.iter().enumerate() {
                    let elem_ty = elems.get(index).cloned().unwrap_or(Ty::I64);
                    out.push(self.check_pattern_inner(p, &elem_ty, bindings, span, or_ctx));
                }
                HirPattern::Tuple(out)
            }
            Pattern::Or(alts, sspan) => {
                let mut ctx = OrCtx {
                    first_ids: HashMap::new(),
                    after_first: false,
                    current_seen: HashSet::new(),
                };
                let mut out = Vec::new();
                for (index, alt) in alts.iter().enumerate() {
                    ctx.after_first = index > 0;
                    ctx.current_seen.clear();
                    let mut local_or = Some(ctx);
                    let resolved = self.check_pattern_inner(alt, ty, bindings, span, &mut local_or);
                    ctx = local_or.unwrap();
                    if index > 0 {
                        for name in ctx.first_ids.keys() {
                            if !ctx.current_seen.contains(name) {
                                self.error(
                                    *sspan,
                                    format!(
                                        "或模式的每个分支必须绑定相同的变量（分支缺少 '{name}'）"
                                    ),
                                    format!(
                                        "every alternative of an or-pattern must bind the same variables (missing '{name}')"
                                    ),
                                );
                            }
                        }
                    }
                    out.push(resolved);
                }
                HirPattern::Or(out)
            }
            Pattern::Ref {
                inner,
                mutable,
                span: rspan,
            } => {
                let Ty::Ref(inner_ty, ref_mutable) = ty else {
                    self.pattern_type_error(*rspan, "引用", ty);
                    return self.check_pattern_inner(inner, &Ty::I64, bindings, span, or_ctx);
                };
                if *mutable && !*ref_mutable {
                    self.error(
                        *rspan,
                        "可变引用模式 '&可变 ...' 需要匹配可变引用类型",
                        "mutable reference pattern '&mut ...' requires a mutable reference type",
                    );
                }
                let resolved = self.check_pattern_inner(inner, inner_ty, bindings, span, or_ctx);
                HirPattern::Ref {
                    inner: Box::new(resolved),
                    mutable: *mutable,
                }
            }
        }
    }

    fn resolve_variant_fields_without_types(
        &mut self,
        fields: &PatternFields,
        bindings: &mut HashMap<String, LocalId>,
        span: Span,
        or_ctx: &mut Option<OrCtx>,
    ) {
        match fields {
            PatternFields::Unit => {}
            PatternFields::Tuple(pats) => {
                for p in pats {
                    let _ = self.check_pattern_inner(p, &Ty::I64, bindings, span, or_ctx);
                }
            }
            PatternFields::Struct(named) => {
                for (_, p) in named {
                    let _ = self.check_pattern_inner(p, &Ty::I64, bindings, span, or_ctx);
                }
            }
        }
    }

    fn is_irrefutable_pattern(&self, pat: &HirPattern, ty: &Ty) -> bool {
        match pat {
            HirPattern::Wild | HirPattern::Bind(_) => true,
            HirPattern::Or(alts) => alts.iter().any(|alt| self.is_irrefutable_pattern(alt, ty)),
            HirPattern::Ref { inner, .. } => match ty {
                Ty::Ref(inner_ty, _) => self.is_irrefutable_pattern(inner, inner_ty),
                _ => false,
            },
            HirPattern::Tuple(pats) => match ty {
                Ty::Tuple(elems) if elems.len() == pats.len() => pats
                    .iter()
                    .zip(elems.iter())
                    .all(|(p, t)| self.is_irrefutable_pattern(p, t)),
                _ => false,
            },
            HirPattern::Struct { name, fields } => match ty {
                Ty::Struct(actual) if actual == name => {
                    self.struct_fields.get(actual).is_some_and(|defs| {
                        defs.len() == fields.len()
                            && fields.len() == defs.len()
                            && fields.iter().all(|(idx, p)| {
                                defs.get(*idx as usize)
                                    .is_some_and(|(_, t)| self.is_irrefutable_pattern(p, t))
                            })
                    })
                }
                _ => false,
            },
            HirPattern::Enum {
                enum_name,
                variant_index,
                fields,
            } => {
                if ty != &Ty::Enum(enum_name.clone()) {
                    return false;
                }
                let Some(variants) = self.enum_variants.get(enum_name) else {
                    return false;
                };
                if variants.len() != 1 || *variant_index != 0 {
                    return false;
                }
                let field_defs = &variants[0].1;
                field_defs.len() == fields.len()
                    && fields.iter().all(|(idx, p)| {
                        field_defs
                            .get(*idx as usize)
                            .is_some_and(|(_, t)| self.is_irrefutable_pattern(p, t))
                    })
            }
            _ => false,
        }
    }

    fn collect_coverage(&self, pat: &HirPattern, ty: &Ty, cov: &mut Coverage) {
        match pat {
            HirPattern::Wild | HirPattern::Bind(_) => cov.wildcard = true,
            HirPattern::Or(alts) => {
                for alt in alts {
                    self.collect_coverage(alt, ty, cov);
                }
            }
            HirPattern::Bool(value) => {
                if matches!(ty, Ty::Bool) {
                    if *value {
                        cov.bools.0 = true;
                    } else {
                        cov.bools.1 = true;
                    }
                }
            }
            HirPattern::Enum {
                enum_name,
                variant_index,
                fields,
            } => {
                if let Some(field_defs) = self
                    .enum_variants
                    .get(enum_name)
                    .and_then(|variants| variants.get(*variant_index as usize))
                    .map(|(_, fields, _)| fields.clone())
                {
                    let covered = field_defs.len() == fields.len()
                        && fields.iter().all(|(idx, p)| {
                            field_defs
                                .get(*idx as usize)
                                .is_some_and(|(_, t)| self.is_irrefutable_pattern(p, t))
                        });
                    if covered {
                        cov.enum_name = Some(enum_name.clone());
                        cov.variants.insert(*variant_index);
                    }
                }
            }
            _ => {
                if self.is_irrefutable_pattern(pat, ty) {
                    cov.wildcard = true;
                }
            }
        }
    }

    fn is_exhaustive(&self, ty: &Ty, cov: &Coverage) -> bool {
        if cov.wildcard {
            return true;
        }
        match ty {
            Ty::Bool => cov.bools.0 && cov.bools.1,
            Ty::Enum(name) => {
                if cov.enum_name.as_deref() != Some(name.as_str()) {
                    return false;
                }
                self.enum_variants.get(name).is_some_and(|variants| {
                    variants
                        .iter()
                        .enumerate()
                        .all(|(index, _)| cov.variants.contains(&(index as u32)))
                })
            }
            _ => false,
        }
    }
}
