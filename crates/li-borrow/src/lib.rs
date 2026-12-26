//! # li-borrow
//!
//! “李 / li”语言 M2 借用与移动检查器。
//!
//! 在类型化 HIR 上执行：
//! - 未初始化/移动后使用的数据流检查；
//! - Copy 与非 Copy 聚合类型的移动语义（移动局部变量后不可再使用）；
//! - 基于 place 路径（局部变量 + 字段/元组下标/解引用）的借用冲突检查：
//!   同一路径或父子路径上不可变借用可共享，可变借用独占，不同字段互不冲突；
//! - 可变借用需要可变绑定或可变引用；
//! - 禁止返回局部变量的引用；
//! - 调用接收者等表达式内部的临时借用不会泄漏到后续语句；
//! - 保留 M1 的 `Borrow` / `Move` / `Declare` 留待词法深度的兼容行为。

use std::collections::{HashMap, HashSet};
use std::fmt;

use li_hir::{
    HirBlock, HirExpr, HirExprKind, HirFunc, HirMatchArm, HirPattern, HirProgram, HirStmt, LocalId,
    Ty,
};
use li_lexer::Span;

/// 借用/移动检查错误。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BorrowError {
    /// 中文错误消息。
    pub message_zh: String,
    /// 英文错误消息。
    pub message_en: String,
    /// 出错位置。
    pub span: Span,
}

impl BorrowError {
    /// 创建借用检查错误。
    pub fn new(message_zh: impl Into<String>, message_en: impl Into<String>, span: Span) -> Self {
        Self {
            message_zh: message_zh.into(),
            message_en: message_en.into(),
            span,
        }
    }
}

impl fmt::Display for BorrowError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}:{}: {} ({})",
            self.span.start_line, self.span.start_col, self.message_zh, self.message_en
        )
    }
}

impl std::error::Error for BorrowError {}

/// 对类型化 HIR 程序执行借用/移动检查。
pub fn check_borrow(program: &HirProgram) -> Vec<BorrowError> {
    let mut errors = Vec::new();
    for func in &program.funcs {
        let mut checker = FuncChecker::new(program, func, &mut errors);
        checker.check_func(func);
    }
    errors
}

/// place 路径投影。
#[derive(Debug, Clone, PartialEq, Eq)]
enum Proj {
    /// 结构体字段下标。
    Field(u32),
    /// 元组元素下标。
    Tuple(u32),
    /// 解引用一层。
    Deref,
}

/// place = 根局部变量 + 投影路径。
#[derive(Debug, Clone)]
struct Place {
    root: LocalId,
    path: Vec<Proj>,
}

#[derive(Debug, Clone)]
struct BorrowRecord {
    mutable: bool,
    depth: u32,
    path: Vec<Proj>,
}

#[derive(Debug, Clone, Default)]
struct LocalState {
    initialized: bool,
    moved: bool,
    borrows: Vec<BorrowRecord>,
}

impl LocalState {
    fn live() -> Self {
        Self {
            initialized: true,
            moved: false,
            borrows: Vec::new(),
        }
    }
}

struct FuncChecker<'a, 'p> {
    program: &'p HirProgram,
    names: HashMap<LocalId, String>,
    types: HashMap<LocalId, Ty>,
    mutables: HashMap<LocalId, bool>,
    states: HashMap<LocalId, LocalState>,
    params: HashSet<LocalId>,
    depth: u32,
    errors: &'a mut Vec<BorrowError>,
}

impl<'a, 'p> FuncChecker<'a, 'p> {
    fn new(program: &'p HirProgram, func: &HirFunc, errors: &'a mut Vec<BorrowError>) -> Self {
        let mut names = HashMap::new();
        let mut types = HashMap::new();
        let mut mutables = HashMap::new();
        for local in &func.locals {
            names.insert(local.id, local.name.clone());
            types.insert(local.id, local.ty.clone());
            mutables.insert(local.id, local.mutable);
        }
        Self {
            program,
            names,
            types,
            mutables,
            states: HashMap::new(),
            params: HashSet::new(),
            depth: 0,
            errors,
        }
    }

    fn check_func(&mut self, func: &HirFunc) {
        for param in &func.params {
            self.states.insert(param.id, LocalState::live());
            self.params.insert(param.id);
        }
        if matches!(func.ret, Ty::Ref(_, _) | Ty::String | Ty::Slice(_, _)) {
            if let Some(tail) = &func.body.tail {
                self.check_dangling_borrow(tail, tail.span);
            }
        }
        self.check_block(&func.body);
    }

    fn name_of(&self, local: LocalId) -> String {
        self.names
            .get(&local)
            .cloned()
            .unwrap_or_else(|| "<局部变量>".to_string())
    }

    fn ty_of(&self, local: LocalId) -> Ty {
        self.types.get(&local).cloned().unwrap_or(Ty::I64)
    }

    fn is_local_mutable(&self, local: LocalId) -> bool {
        self.mutables.get(&local).copied().unwrap_or(false)
    }

    /// 用于“按值使用是否移动”的 Copy 判断：引用视作可复制指针。
    fn is_copy_ty(&self, ty: &Ty) -> bool {
        matches!(ty, Ty::Ref(_, _)) || self.program.ty_is_copy(ty)
    }

    fn error(&mut self, span: Span, zh: impl Into<String>, en: impl Into<String>) {
        self.errors.push(BorrowError::new(zh, en, span));
    }

    // ------------------------------------------------------------------
    // place 分析
    // ------------------------------------------------------------------

    fn place_of(&self, expr: &HirExpr) -> Option<Place> {
        match &expr.kind {
            HirExprKind::Local(id) => Some(Place {
                root: *id,
                path: Vec::new(),
            }),
            HirExprKind::Field { base, index, .. } => {
                let mut place = self.place_of(base)?;
                if matches!(base.ty, Ty::Ref(_, _)) {
                    place.path.push(Proj::Deref);
                }
                place.path.push(Proj::Field(*index));
                Some(place)
            }
            HirExprKind::TupleField { base, index } => {
                let mut place = self.place_of(base)?;
                if matches!(base.ty, Ty::Ref(_, _)) {
                    place.path.push(Proj::Deref);
                }
                place.path.push(Proj::Tuple(*index));
                Some(place)
            }
            HirExprKind::Deref { expr } => {
                let mut place = self.place_of(expr)?;
                place.path.push(Proj::Deref);
                Some(place)
            }
            _ => None,
        }
    }

    /// 两个 place 路径是否重叠（相等或一方为另一方前缀）。
    fn paths_conflict(a: &[Proj], b: &[Proj]) -> bool {
        for (pa, pb) in a.iter().zip(b.iter()) {
            if pa != pb {
                return false;
            }
        }
        true
    }

    // ------------------------------------------------------------------
    // 状态检查原语
    // ------------------------------------------------------------------

    /// 读取 place：要求已初始化且未被可变借用。
    fn check_place_read(&mut self, place: &Place, span: Span) -> bool {
        let name = self.name_of(place.root);
        let Some(state) = self.states.get(&place.root) else {
            self.error(
                span,
                format!("使用未初始化变量 '{name}'"),
                format!("use of uninitialized variable '{name}'"),
            );
            return false;
        };
        if !state.initialized || state.moved {
            if state.moved {
                self.error(
                    span,
                    format!("使用已移动的值 '{name}'"),
                    format!("use of moved value '{name}'"),
                );
            } else {
                self.error(
                    span,
                    format!("使用未初始化变量 '{name}'"),
                    format!("use of uninitialized variable '{name}'"),
                );
            }
            return false;
        }
        if state
            .borrows
            .iter()
            .any(|b| b.mutable && Self::paths_conflict(&b.path, &place.path))
        {
            self.error(
                span,
                format!("无法在可变借用期间使用 '{name}'"),
                format!("cannot use '{name}' while it is mutably borrowed"),
            );
            return false;
        }
        true
    }

    /// 把 place 根变量按值标记为已移动（仅非 Copy 且不是引用类型）。
    fn move_place_value(&mut self, place: &Place) {
        let ty = self.ty_of(place.root);
        if self.is_copy_ty(&ty) || matches!(ty, Ty::Ref(_, _)) {
            return;
        }
        if let Some(state) = self.states.get_mut(&place.root) {
            if state.initialized {
                state.initialized = false;
                state.moved = true;
            }
        }
    }

    /// 求值一个按值使用的表达式（会产生移动语义）。
    fn check_expr(&mut self, expr: &HirExpr) {
        match &expr.kind {
            HirExprKind::IntLit(_)
            | HirExprKind::FloatLit(_)
            | HirExprKind::CharLit(_)
            | HirExprKind::BoolLit(_)
            | HirExprKind::StringLit(_)
            | HirExprKind::Null
            | HirExprKind::Global(_)
            | HirExprKind::Break
            | HirExprKind::Continue
            | HirExprKind::Panic { .. } => {}

            HirExprKind::Local(_)
            | HirExprKind::Field { .. }
            | HirExprKind::TupleField { .. }
            | HirExprKind::Deref { .. } => {
                if let Some(place) = self.place_of(expr) {
                    let ok = self.check_place_read(&place, expr.span);
                    let root_ty = self.ty_of(place.root);
                    if ok && !matches!(root_ty, Ty::Ref(_, _)) && !self.is_copy_ty(&expr.ty) {
                        self.move_place_value(&place);
                    }
                } else {
                    // 基表达式不是简单 place（例如函数返回值字段），求值其子表达式。
                    self.check_non_place_projection(expr);
                }
            }

            HirExprKind::Unary { expr: inner, .. } => self.check_expr(inner),
            HirExprKind::Binary { lhs, rhs, .. } => {
                self.check_expr(lhs);
                self.check_expr(rhs);
            }
            HirExprKind::Call { args, .. } => {
                self.check_call_args(args);
            }
            HirExprKind::Block(block) => self.check_block(block),
            HirExprKind::If {
                cond,
                then_block,
                else_branch,
            } => self.check_if(cond, then_block, else_branch.as_deref()),
            HirExprKind::While { cond, body } => self.check_while(cond, body),
            HirExprKind::ForRange {
                var,
                start,
                end,
                body,
            } => self.check_for_range(*var, start, end, body, expr.span),
            HirExprKind::Return { value } => {
                if let Some(value) = value {
                    self.check_return_value(value, expr.span);
                }
            }
            HirExprKind::Print { args, .. } | HirExprKind::Format { args, .. } => {
                for arg in args {
                    self.check_expr_read(arg);
                }
            }
            HirExprKind::Assert { cond, .. } => self.check_expr_read(cond),
            HirExprKind::Borrow { local, mutable } => {
                self.create_borrow(*local, Vec::new(), *mutable, expr.span);
            }
            HirExprKind::Move { local } => self.check_move(*local, expr.span),
            HirExprKind::BorrowExpr { target, mutable } => {
                if let Some(place) = self.place_of(target) {
                    self.create_borrow(place.root, place.path, *mutable, expr.span);
                } else {
                    self.check_expr(target);
                }
            }
            HirExprKind::Tuple { elems } => {
                for elem in elems {
                    self.check_expr(elem);
                }
            }
            HirExprKind::StructLit { fields, .. } | HirExprKind::EnumLit { fields, .. } => {
                for (_, value) in fields {
                    self.check_expr(value);
                }
            }
            HirExprKind::Match { scrutinee, arms } => {
                self.check_expr(scrutinee);
                for arm in arms {
                    self.check_match_arm(arm);
                }
            }
            HirExprKind::Clone { expr: inner, .. } => self.check_expr_read(inner),
            HirExprKind::Forget(inner) => self.check_expr(inner),
        }
    }

    /// 只读求值表达式（不移动非 Copy 局部变量）。
    fn check_expr_read(&mut self, expr: &HirExpr) {
        match &expr.kind {
            HirExprKind::Local(_)
            | HirExprKind::Field { .. }
            | HirExprKind::TupleField { .. }
            | HirExprKind::Deref { .. } => {
                if let Some(place) = self.place_of(expr) {
                    let _ = self.check_place_read(&place, expr.span);
                } else {
                    self.check_non_place_projection_read(expr);
                }
            }
            HirExprKind::Unary { expr: inner, .. } => self.check_expr_read(inner),
            HirExprKind::Binary { lhs, rhs, .. } => {
                self.check_expr_read(lhs);
                self.check_expr_read(rhs);
            }
            HirExprKind::Clone { expr: inner, .. } => self.check_expr_read(inner),
            HirExprKind::BorrowExpr { target, mutable } => {
                if let Some(place) = self.place_of(target) {
                    self.create_borrow(place.root, place.path, *mutable, expr.span);
                } else {
                    self.check_expr(target);
                }
            }
            _ => self.check_expr(expr),
        }
    }

    fn check_non_place_projection_read(&mut self, expr: &HirExpr) {
        match &expr.kind {
            HirExprKind::Field { base, .. } | HirExprKind::TupleField { base, .. } => {
                self.check_expr_read(base);
            }
            HirExprKind::Deref { expr: inner } => self.check_expr_read(inner),
            _ => self.check_expr_read(expr),
        }
    }

    fn check_non_place_projection(&mut self, expr: &HirExpr) {
        match &expr.kind {
            HirExprKind::Field { base, .. } | HirExprKind::TupleField { base, .. } => {
                self.check_expr(base);
            }
            HirExprKind::Deref { expr: inner } => self.check_expr(inner),
            _ => self.check_expr(expr),
        }
    }

    // ------------------------------------------------------------------
    // 借用与移动
    // ------------------------------------------------------------------

    fn create_borrow(&mut self, local: LocalId, path: Vec<Proj>, mutable: bool, span: Span) {
        let name = self.name_of(local);
        let Some(state) = self.states.get(&local) else {
            self.error(
                span,
                format!("借用未初始化变量 '{name}'"),
                format!("borrow of uninitialized variable '{name}'"),
            );
            return;
        };
        if !state.initialized || state.moved {
            if state.moved {
                self.error(
                    span,
                    format!("借用已移动的值 '{name}'"),
                    format!("borrow of moved value '{name}'"),
                );
            } else {
                self.error(
                    span,
                    format!("借用未初始化变量 '{name}'"),
                    format!("borrow of uninitialized variable '{name}'"),
                );
            }
            return;
        }
        let conflict = state
            .borrows
            .iter()
            .any(|b| Self::paths_conflict(&b.path, &path) && (mutable || b.mutable));
        if conflict {
            let (zh, en) = if mutable {
                (
                    format!("可变借用 '{name}' 与已有借用冲突"),
                    format!("mutable borrow of '{name}' conflicts with an existing borrow"),
                )
            } else {
                (
                    format!("不可变借用 '{name}' 与可变借用冲突"),
                    format!("immutable borrow of '{name}' conflicts with a mutable borrow"),
                )
            };
            self.error(span, zh, en);
            return;
        }
        if mutable {
            let root_ty = self.ty_of(local);
            let allowed = self.is_local_mutable(local) || matches!(root_ty, Ty::Ref(_, true));
            if !allowed {
                self.error(
                    span,
                    format!("不能可变借用不可变变量 '{name}'（需要 定义/可变 绑定或 可变引用）"),
                    format!(
                        "cannot mutably borrow immutable variable '{name}' (a mutable binding or mutable reference is required)"
                    ),
                );
                return;
            }
        }
        if let Some(state) = self.states.get_mut(&local) {
            state.borrows.push(BorrowRecord {
                mutable,
                depth: self.depth,
                path,
            });
        }
    }

    fn check_move(&mut self, local: LocalId, span: Span) {
        let name = self.name_of(local);
        let is_copy = self.is_copy_ty(&self.ty_of(local));
        let snapshot = self.states.get(&local).cloned();
        let Some(state) = snapshot else {
            self.error(
                span,
                format!("移动了未初始化变量 '{name}'"),
                format!("move of uninitialized variable '{name}'"),
            );
            return;
        };
        if state.moved || !state.initialized {
            self.error(
                span,
                format!("移动已移动或未初始化的值 '{name}'"),
                format!("move of moved or uninitialized value '{name}'"),
            );
            return;
        }
        if !state.borrows.is_empty() {
            self.error(
                span,
                format!("无法移动被借用的变量 '{name}'"),
                format!("cannot move '{name}' while it is borrowed"),
            );
            return;
        }
        if !is_copy {
            if let Some(state) = self.states.get_mut(&local) {
                state.initialized = false;
                state.moved = true;
            }
        }
    }

    // ------------------------------------------------------------------
    // 调用与分支
    // ------------------------------------------------------------------

    fn check_call_args(&mut self, args: &[HirExpr]) {
        // 调用参数内部的借用是临时借用：调用返回后释放。
        let snapshot: Vec<(LocalId, usize)> = self
            .states
            .iter()
            .map(|(id, state)| (*id, state.borrows.len()))
            .collect();
        for arg in args {
            self.check_expr(arg);
        }
        for (id, len) in snapshot {
            if let Some(state) = self.states.get_mut(&id) {
                if state.borrows.len() > len {
                    state.borrows.truncate(len);
                }
            }
        }
    }

    fn check_if(&mut self, cond: &HirExpr, then_block: &HirBlock, else_branch: Option<&HirExpr>) {
        self.check_expr_read(cond);
        let before = self.states.clone();
        self.check_block(then_block);
        let after_then = self.states.clone();

        self.states = before;
        if let Some(branch) = else_branch {
            self.check_expr(branch);
        }
        let after_else = self.states.clone();
        self.states = merge_states(&after_then, &after_else);
    }

    fn check_while(&mut self, cond: &HirExpr, body: &HirBlock) {
        self.check_expr_read(cond);
        let before = self.states.clone();
        self.check_block(body);
        let after = self.states.clone();
        self.states = merge_states(&before, &after);
    }

    fn check_for_range(
        &mut self,
        var: LocalId,
        start: &HirExpr,
        end: &HirExpr,
        body: &HirBlock,
        span: Span,
    ) {
        self.check_expr(start);
        self.check_expr(end);
        let before = self.states.clone();
        self.states.insert(var, LocalState::live());
        self.check_block(body);
        self.states.remove(&var);
        let after = self.states.clone();
        self.states = merge_states(&before, &after);
        let _ = span;
    }

    fn check_return_value(&mut self, value: &HirExpr, span: Span) {
        if matches!(value.ty, Ty::Ref(_, _) | Ty::String | Ty::Slice(_, _)) {
            self.check_dangling_borrow(value, span);
        }
        self.check_expr(value);
    }

    /// 检测返回/尾部表达式直接借用局部变量存储（悬垂引用/切片）。
    fn check_dangling_borrow(&mut self, expr: &HirExpr, span: Span) {
        match &expr.kind {
            HirExprKind::BorrowExpr { target, .. } => {
                self.check_dangling_target(target, span);
            }
            HirExprKind::Call { args, .. } => {
                for arg in args {
                    if let HirExprKind::BorrowExpr { target, .. } = &arg.kind {
                        self.check_dangling_target(target, span);
                    }
                }
            }
            _ => {}
        }
    }

    fn check_dangling_target(&mut self, target: &HirExpr, span: Span) {
        if let Some(place) = self.place_of(target) {
            if !self.params.contains(&place.root)
                && !place.path.iter().any(|p| matches!(p, Proj::Deref))
            {
                let name = self.name_of(place.root);
                self.error(
                    span,
                    format!(
                        "不能返回局部变量 '{name}' 的引用或切片（局部变量在函数返回后失效；建议返回值本身或拥有所有权的数据）"
                    ),
                    format!(
                        "cannot return a reference to local variable '{name}' (nor a slice/view of it; it is dropped when the function returns; return the value itself or owned data instead)"
                    ),
                );
            }
        }
    }

    /// 记录由调用返回并绑定到新局部变量的借用视图（切片/引用），
    /// 使该借用持续到绑定所在块结束，从而检测后续可变借用冲突。
    fn record_view_borrow(&mut self, expr: &HirExpr) {
        if !matches!(expr.ty, Ty::Ref(_, _) | Ty::String | Ty::Slice(_, _)) {
            return;
        }
        let HirExprKind::Call { args, .. } = &expr.kind else {
            return;
        };
        for arg in args {
            if let HirExprKind::BorrowExpr { target, mutable } = &arg.kind {
                if let Some(place) = self.place_of(target) {
                    if !place.path.iter().any(|p| matches!(p, Proj::Deref)) {
                        self.create_borrow(place.root, place.path.clone(), *mutable, expr.span);
                    }
                }
            }
        }
    }

    fn check_match_arm(&mut self, arm: &HirMatchArm) {
        let mut binds = Vec::new();
        collect_pattern_binds(&arm.pattern, &mut binds);
        let mut seen = HashSet::new();
        binds.retain(|id| seen.insert(*id));
        self.depth += 1;
        let arm_depth = self.depth;
        for id in &binds {
            self.states.insert(*id, LocalState::live());
        }
        self.check_expr(&arm.body);
        for state in self.states.values_mut() {
            state.borrows.retain(|b| b.depth < arm_depth);
        }
        for id in binds {
            self.states.remove(&id);
        }
        self.depth -= 1;
    }

    // ------------------------------------------------------------------
    // 语句/块
    // ------------------------------------------------------------------

    fn check_block(&mut self, block: &HirBlock) {
        self.depth += 1;
        let block_depth = self.depth;
        let mut declared_here = Vec::new();

        for stmt in &block.stmts {
            match stmt {
                HirStmt::Let { local, init, .. } => {
                    self.check_expr(init);
                    self.record_view_borrow(init);
                    self.states.insert(*local, LocalState::live());
                    declared_here.push(*local);
                }
                HirStmt::Assign {
                    target,
                    op,
                    value,
                    span,
                } => {
                    self.check_assign(target, op.is_some(), value, *span);
                }
                HirStmt::Expr(expr) => self.check_expr(expr),
                HirStmt::Declare { local, .. } => {
                    self.states.insert(*local, LocalState::default());
                    declared_here.push(*local);
                }
            }
        }
        if let Some(tail) = &block.tail {
            self.check_expr(tail);
        }

        // 离开块时释放该块内建立的所有借用，并移除本块声明的局部状态。
        for state in self.states.values_mut() {
            state.borrows.retain(|b| b.depth < block_depth);
        }
        for local in declared_here {
            self.states.remove(&local);
        }
        self.depth -= 1;
    }

    fn check_assign(&mut self, target: &HirExpr, compound: bool, value: &HirExpr, span: Span) {
        let place = self.place_of(target);
        if let Some(place) = &place {
            self.check_assign_place(place, compound, span);
        } else {
            self.check_non_place_projection(target);
        }
        self.check_expr(value);
        if let Some(place) = &place {
            if place.path.is_empty() {
                if let Some(state) = self.states.get_mut(&place.root) {
                    state.initialized = true;
                    state.moved = false;
                }
            }
        }
    }

    fn check_assign_place(&mut self, place: &Place, compound: bool, span: Span) {
        let name = self.name_of(place.root);
        let Some(state) = self.states.get(&place.root) else {
            self.error(
                span,
                format!("使用未初始化变量 '{name}'"),
                format!("use of uninitialized variable '{name}'"),
            );
            return;
        };
        let root_ty = self.ty_of(place.root);
        let through_ref = matches!(root_ty, Ty::Ref(_, _));
        if (!state.initialized || state.moved) && !(place.path.is_empty() && !through_ref) {
            if state.moved {
                self.error(
                    span,
                    format!("使用已移动的值 '{name}'"),
                    format!("use of moved value '{name}'"),
                );
            } else {
                self.error(
                    span,
                    format!("使用未初始化变量 '{name}'"),
                    format!("use of uninitialized variable '{name}'"),
                );
            }
            return;
        }
        if compound && (!state.initialized || state.moved) {
            if state.moved {
                self.error(
                    span,
                    format!("使用已移动的值 '{name}'"),
                    format!("use of moved value '{name}'"),
                );
            } else {
                self.error(
                    span,
                    format!("使用未初始化变量 '{name}'"),
                    format!("use of uninitialized variable '{name}'"),
                );
            }
            return;
        }
        if state
            .borrows
            .iter()
            .any(|b| Self::paths_conflict(&b.path, &place.path))
        {
            self.error(
                span,
                format!("无法在借用期间赋值给 '{name}'（与已有借用冲突）"),
                format!("cannot assign to '{name}' while it is borrowed (conflicts with an existing borrow)"),
            );
        }
    }
}

fn merge_states(
    a: &HashMap<LocalId, LocalState>,
    b: &HashMap<LocalId, LocalState>,
) -> HashMap<LocalId, LocalState> {
    let mut out = HashMap::new();
    for (id, sa) in a {
        if let Some(sb) = b.get(id) {
            out.insert(
                *id,
                LocalState {
                    initialized: sa.initialized && sb.initialized,
                    moved: sa.moved || sb.moved,
                    borrows: sa
                        .borrows
                        .iter()
                        .filter(|ba| {
                            sb.borrows.iter().any(|bb| {
                                ba.mutable == bb.mutable
                                    && ba.depth == bb.depth
                                    && ba.path == bb.path
                            })
                        })
                        .cloned()
                        .collect(),
                },
            );
        }
    }
    out
}

fn collect_pattern_binds(pattern: &HirPattern, out: &mut Vec<LocalId>) {
    match pattern {
        HirPattern::Bind(id) => out.push(*id),
        HirPattern::Struct { fields, .. } | HirPattern::Enum { fields, .. } => {
            for (_, pat) in fields {
                collect_pattern_binds(pat, out);
            }
        }
        HirPattern::Tuple(pats) | HirPattern::Or(pats) => {
            for pat in pats {
                collect_pattern_binds(pat, out);
            }
        }
        HirPattern::Ref { inner, .. } => collect_pattern_binds(inner, out),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use li_hir::{
        HirBlock, HirExpr, HirExprKind, HirFunc, HirLocal, HirParam, HirProgram, HirStmt, LocalId,
        Ty,
    };
    use li_lexer::Span;

    fn span() -> Span {
        Span::new(0, 0, 1, 1, 1, 1, 2)
    }

    fn local_expr(id: u32, ty: Ty) -> HirExpr {
        HirExpr {
            kind: HirExprKind::Local(LocalId(id)),
            ty,
            span: span(),
        }
    }

    fn make_func(locals: Vec<(u32, Ty)>, body: HirBlock) -> HirProgram {
        let all_locals = locals
            .into_iter()
            .map(|(id, ty)| HirLocal {
                id: LocalId(id),
                name: format!("v{id}"),
                ty,
                mutable: true,
                span: span(),
            })
            .collect();
        HirProgram {
            funcs: vec![HirFunc {
                name: "主".to_string(),
                params: vec![],
                ret: Ty::Void,
                locals: all_locals,
                body,
                span: span(),
            }],
            structs: vec![],
            enums: vec![],
            trait_impls: vec![],
            globals: vec![],
            panic_handler: None,
            global_allocator: None,
            span: span(),
        }
    }

    #[test]
    fn use_before_initialization_is_reported() {
        let body = HirBlock {
            stmts: vec![
                HirStmt::Declare {
                    local: LocalId(0),
                    span: span(),
                },
                HirStmt::Expr(local_expr(0, Ty::I64)),
            ],
            tail: None,
            ty: Ty::Void,
            span: span(),
        };
        let program = make_func(vec![(0, Ty::I64)], body);
        let errors = check_borrow(&program);
        assert_eq!(errors.len(), 1, "错误: {errors:?}");
        assert!(errors[0].message_zh.contains("未初始化"));
        assert!(errors[0].message_en.contains("uninitialized"));
    }

    #[test]
    fn move_then_use_non_copy_is_reported() {
        let body = HirBlock {
            stmts: vec![
                HirStmt::Let {
                    local: LocalId(0),
                    ty: Ty::OwnedString,
                    init: HirExpr {
                        kind: HirExprKind::IntLit(0),
                        ty: Ty::OwnedString,
                        span: span(),
                    },
                    span: span(),
                },
                HirStmt::Expr(HirExpr {
                    kind: HirExprKind::Move { local: LocalId(0) },
                    ty: Ty::Void,
                    span: span(),
                }),
                HirStmt::Expr(local_expr(0, Ty::OwnedString)),
            ],
            tail: None,
            ty: Ty::Void,
            span: span(),
        };
        let program = make_func(vec![(0, Ty::OwnedString)], body);
        let errors = check_borrow(&program);
        assert_eq!(errors.len(), 1, "错误: {errors:?}");
        assert!(errors[0].message_zh.contains("已移动"));
        assert!(errors[0].message_en.contains("moved"));
    }

    #[test]
    fn string_literal_slice_is_copy_and_move_keeps_it_usable() {
        let body = HirBlock {
            stmts: vec![
                HirStmt::Let {
                    local: LocalId(0),
                    ty: Ty::String,
                    init: HirExpr {
                        kind: HirExprKind::StringLit("hi".to_string()),
                        ty: Ty::String,
                        span: span(),
                    },
                    span: span(),
                },
                HirStmt::Expr(HirExpr {
                    kind: HirExprKind::Move { local: LocalId(0) },
                    ty: Ty::Void,
                    span: span(),
                }),
                HirStmt::Expr(local_expr(0, Ty::String)),
            ],
            tail: None,
            ty: Ty::Void,
            span: span(),
        };
        let program = make_func(vec![(0, Ty::String)], body);
        let errors = check_borrow(&program);
        assert!(
            errors.is_empty(),
            "字符串字面量是 Copy，不应报错: {errors:?}"
        );
    }

    #[test]
    fn immutable_borrows_coexist_but_mutable_conflicts() {
        let borrow = |mutable: bool| HirExpr {
            kind: HirExprKind::Borrow {
                local: LocalId(0),
                mutable,
            },
            ty: Ty::Void,
            span: span(),
        };

        let init = HirStmt::Let {
            local: LocalId(0),
            ty: Ty::OwnedString,
            init: HirExpr {
                kind: HirExprKind::IntLit(0),
                ty: Ty::OwnedString,
                span: span(),
            },
            span: span(),
        };

        // 两个不可变借用允许
        let ok_body = HirBlock {
            stmts: vec![
                init.clone(),
                HirStmt::Expr(borrow(false)),
                HirStmt::Expr(borrow(false)),
            ],
            tail: None,
            ty: Ty::Void,
            span: span(),
        };
        let ok_program = make_func(vec![(0, Ty::OwnedString)], ok_body);
        assert!(check_borrow(&ok_program).is_empty());

        // 可变借用与已有不可变借用冲突
        let bad_body = HirBlock {
            stmts: vec![
                init.clone(),
                HirStmt::Expr(borrow(false)),
                HirStmt::Expr(borrow(true)),
            ],
            tail: None,
            ty: Ty::Void,
            span: span(),
        };
        let bad_program = make_func(vec![(0, Ty::OwnedString)], bad_body);
        let errors = check_borrow(&bad_program);
        assert_eq!(errors.len(), 1, "错误: {errors:?}");
        assert!(errors[0].message_zh.contains("冲突"));
        assert!(errors[0].message_en.contains("conflict"));

        // 可变借用期间不可使用/移动
        let use_body = HirBlock {
            stmts: vec![
                init,
                HirStmt::Expr(borrow(true)),
                HirStmt::Expr(local_expr(0, Ty::OwnedString)),
                HirStmt::Expr(HirExpr {
                    kind: HirExprKind::Move { local: LocalId(0) },
                    ty: Ty::Void,
                    span: span(),
                }),
            ],
            tail: None,
            ty: Ty::Void,
            span: span(),
        };
        let use_program = make_func(vec![(0, Ty::OwnedString)], use_body);
        let errors = check_borrow(&use_program);
        assert_eq!(errors.len(), 2, "错误: {errors:?}");
        assert!(errors.iter().any(|e| e.message_zh.contains("可变借用期间")));
        assert!(errors.iter().any(|e| e.message_zh.contains("被借用")));
    }

    #[test]
    fn parameters_are_initialized_and_named() {
        let body = HirBlock {
            stmts: vec![HirStmt::Expr(local_expr(0, Ty::I64))],
            tail: None,
            ty: Ty::Void,
            span: span(),
        };
        let program = HirProgram {
            funcs: vec![HirFunc {
                name: "f".to_string(),
                params: vec![HirParam {
                    id: LocalId(0),
                    name: "x".to_string(),
                    ty: Ty::I64,
                    span: span(),
                }],
                ret: Ty::Void,
                locals: vec![HirLocal {
                    id: LocalId(0),
                    name: "x".to_string(),
                    ty: Ty::I64,
                    mutable: false,
                    span: span(),
                }],
                body,
                span: span(),
            }],
            structs: vec![],
            enums: vec![],
            trait_impls: vec![],
            globals: vec![],
            panic_handler: None,
            global_allocator: None,
            span: span(),
        };
        assert!(check_borrow(&program).is_empty());
    }
}
