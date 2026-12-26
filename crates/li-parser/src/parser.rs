//! 递归下降解析器实现（M2）。
//!
//! 在 M1 的函数/表达式/控制流语法之上扩展顶层项（结构体、枚举、实现、
//! 常量、静态、模块、使用、属性）、赋值语句、结构体/枚举/元组表达式、
//! 字段与方法调用、匹配与模式，以及引用/元组/切片类型表达式。
//! 解析过程遇到错误会记录双语 [`ParseError`] 并尽量恢复到同步点。

use li_lexer::{Span, Token, TokenKind};

use crate::ast::{
    AssignOp, AttrValue, Attribute, BinaryOp, Block, CondExpr, ConstDecl, EnumDecl, Expr,
    FieldDecl, FieldInit, FuncDecl, GenericParam, ImplDecl, Item, LiteralPattern, MatchArm,
    ModDecl, Param, Pattern, PatternFields, Program, StaticDecl, Stmt, StructDecl, TraitDecl,
    TypeExpr, TypeForm, UnaryOp, UseDecl, VariantDecl,
};
use crate::error::ParseError;

/// 带完整区间的内部表达式节点。
#[derive(Debug, Clone)]
struct PExpr {
    expr: Expr,
    span: Span,
}

/// 顶层项公共前缀（属性与 `公开`）。
struct ItemPrefix {
    attrs: Vec<Attribute>,
    is_pub: bool,
    start: Span,
}

/// 递归下降解析器。
pub struct Parser {
    tokens: Vec<Token>,
    /// 当前 Token 下标。
    pos: usize,
    /// 最近一次消费的 Token 的 span。
    last_span: Span,
    errors: Vec<ParseError>,
    /// 控制流条件中禁止把 `标识符 {` 解析为结构体字面量。
    no_struct_lit: bool,
}

impl Parser {
    /// 从词法 Token 流创建解析器。
    pub fn new(mut tokens: Vec<Token>) -> Self {
        if !matches!(tokens.last().map(|t| &t.kind), Some(TokenKind::Eof)) {
            let span = tokens
                .last()
                .map(|t| t.span)
                .unwrap_or_else(|| Span::new(0, 0, 0, 1, 1, 1, 1));
            tokens.push(Token::new(TokenKind::Eof, span));
        }
        let last_span = tokens[0].span;
        Self {
            tokens,
            pos: 0,
            last_span,
            errors: Vec::new(),
            no_struct_lit: false,
        }
    }

    /// 解析整个程序，返回 AST 与所有语法错误。
    pub fn parse_program(&mut self) -> Program {
        let tokens = &self.tokens;
        let eof_span = tokens[tokens.len() - 1].span;
        let file_id = tokens[0].span.file_id;

        let mut items = Vec::new();
        while !self.at_eof() {
            let before = self.pos;
            self.parse_top_item(&mut items);
            if self.pos == before {
                self.bump();
            }
        }

        let span = Span::new(
            file_id,
            0,
            eof_span.end,
            1,
            1,
            eof_span.end_line,
            eof_span.end_col,
        );
        Program { items, span }
    }

    /// 取出解析过程中收集到的错误。
    pub fn into_errors(self) -> Vec<ParseError> {
        self.errors
    }

    // ------------------------------------------------------------------
    // 基础 Token 操作与错误记录
    // ------------------------------------------------------------------

    fn peek(&self) -> &Token {
        let index = self.pos.min(self.tokens.len() - 1);
        &self.tokens[index]
    }

    fn peek_n(&self, offset: usize) -> &Token {
        let index = (self.pos + offset).min(self.tokens.len() - 1);
        &self.tokens[index]
    }

    fn peek_kind(&self) -> &TokenKind {
        &self.peek().kind
    }

    fn at(&self, kind: &TokenKind) -> bool {
        self.peek_kind() == kind
    }

    fn at_eof(&self) -> bool {
        matches!(self.peek_kind(), TokenKind::Eof)
    }

    fn bump(&mut self) -> Token {
        let token = self.peek().clone();
        if !matches!(token.kind, TokenKind::Eof) {
            self.pos += 1;
        }
        self.last_span = token.span;
        token
    }

    fn eat(&mut self, kind: &TokenKind) -> bool {
        if self.at(kind) {
            self.bump();
            true
        } else {
            false
        }
    }

    fn error_at(
        &mut self,
        span: Span,
        message_zh: impl Into<String>,
        message_en: impl Into<String>,
    ) {
        self.errors
            .push(ParseError::new(message_zh, message_en, span));
    }

    fn error_here(&mut self, message_zh: impl Into<String>, message_en: impl Into<String>) {
        let span = self.peek().span;
        self.error_at(span, message_zh, message_en);
    }

    // ------------------------------------------------------------------
    // 顶层项、属性与可见性
    // ------------------------------------------------------------------

    fn parse_top_item(&mut self, items: &mut Vec<Item>) {
        let prefix = self.parse_item_prefix();
        let span = self.peek().span;
        match self.peek_kind().clone() {
            TokenKind::Func => {
                if let Some(func) = self.parse_func_with(prefix.attrs, prefix.is_pub) {
                    items.push(Item::Func(func));
                }
            }
            TokenKind::Struct => {
                if let Some(decl) = self.parse_struct(prefix.attrs, prefix.is_pub) {
                    items.push(Item::Struct(decl));
                }
            }
            TokenKind::Enum => {
                if let Some(decl) = self.parse_enum(prefix.attrs, prefix.is_pub) {
                    items.push(Item::Enum(decl));
                }
            }
            TokenKind::Impl => {
                if let Some(decl) = self.parse_impl(prefix.attrs, prefix.is_pub) {
                    items.push(Item::Impl(decl));
                }
            }
            TokenKind::Const => {
                if let Some(decl) = self.parse_const_decl(prefix.attrs, prefix.is_pub) {
                    items.push(Item::Const(decl));
                }
            }
            TokenKind::Static => {
                if let Some(decl) = self.parse_static_decl(prefix.attrs, prefix.is_pub) {
                    items.push(Item::Static(decl));
                }
            }
            TokenKind::Mod => {
                if let Some(decl) = self.parse_mod_decl() {
                    items.push(Item::Mod(decl));
                }
            }
            TokenKind::Use => {
                if let Some(decl) = self.parse_use_decl() {
                    items.push(Item::Use(decl));
                }
            }
            TokenKind::Trait => {
                if let Some(decl) = self.parse_trait_decl() {
                    items.push(Item::Trait(decl));
                }
            }
            TokenKind::ThreadLocal => {
                self.error_at(
                    span,
                    "Mx 支持：线程/锁/通道/线程局部存储尚未实现（M3 不提供并发运行时）",
                    "requires Mx support: threads/locks/channels/thread-local storage are not yet implemented (supported in Mx)",
                );
                self.bump();
                self.recover_top_level();
            }
            other => {
                if let TokenKind::Ident(name) = &other {
                    let lower = name.to_ascii_lowercase();
                    let is_mx = matches!(
                        name.as_str(),
                        "汇编"
                            | "内联汇编"
                            | "内联"
                            | "多架构"
                            | "通道"
                            | "锁"
                            | "线程"
                            | "同步"
                            | "目标"
                    ) || matches!(
                        lower.as_str(),
                        "asm" | "naked" | "thread" | "channel" | "mutex" | "target"
                    );
                    if is_mx {
                        self.error_at(
                            span,
                            format!(
                                "Mx 支持：关键字/特性 '{}' 尚未实现（内联汇编、线程/通道/锁、多架构属于 Mx）",
                                name
                            ),
                            format!(
                                "requires Mx support: keyword/feature '{}' is not yet implemented (inline assembly, threads/channels/locks, and multi-architecture are supported in Mx)",
                                name
                            ),
                        );
                        self.recover_top_level();
                        return;
                    }
                }
                if let Some((zh, en)) = unsupported_keyword(&other) {
                    self.error_at(
                        span,
                        format!("Mx 支持：关键字 '{}' / '{}' 尚未实现", zh, en),
                        format!(
                            "requires Mx support: keyword '{}' / '{}' is not yet implemented (supported in Mx)",
                            zh, en
                        ),
                    );
                } else {
                    self.error_at(
                        span,
                        "顶层只支持函数、结构体、枚举、实现、常量、静态、模块与使用声明（期望 '函数'/'func'）",
                        "only function, struct, enum, impl, const, static, mod and use items are allowed at top level",
                    );
                }
                self.recover_top_level();
            }
        }
        let _ = prefix.start;
    }

    /// 解析属性列表与可选 `公开`/`pub`（二者顺序均允许）。
    fn parse_item_prefix(&mut self) -> ItemPrefix {
        let start = self.peek().span;
        let mut attrs = Vec::new();
        let mut is_pub = false;
        loop {
            if self.at(&TokenKind::Hash) {
                let mut parsed = self.parse_attributes();
                attrs.append(&mut parsed);
            } else if self.at(&TokenKind::Pub) {
                self.bump();
                is_pub = true;
            } else {
                break;
            }
        }
        ItemPrefix {
            attrs,
            is_pub,
            start,
        }
    }

    /// 解析一个或多个连续属性：`#[...] #[...]`。
    fn parse_attributes(&mut self) -> Vec<Attribute> {
        let mut attrs = Vec::new();
        while self.at(&TokenKind::Hash) {
            if let Some(attr) = self.parse_attribute() {
                attrs.push(attr);
            } else {
                self.skip_attribute_recover();
            }
        }
        attrs
    }

    fn parse_attribute(&mut self) -> Option<Attribute> {
        let hash = self.bump(); // #
        let start = hash.span;
        if !self.eat(&TokenKind::LBracket) {
            self.error_here("期望 '[' 在属性 '#' 后", "expected '[' after '#'");
            return None;
        }
        let name = match self.peek_kind().clone() {
            TokenKind::Ident(name) => {
                self.bump();
                name
            }
            other => {
                if let Some((zh, _en)) = keyword_word(&other) {
                    self.bump();
                    zh.to_string()
                } else {
                    self.error_here(
                        "期望属性名（标识符）",
                        "expected attribute name (identifier)",
                    );
                    self.skip_to_rbracket();
                    return None;
                }
            }
        };
        let value = if self.eat(&TokenKind::Eq) {
            match self.peek_kind().clone() {
                TokenKind::StringLit(s) => {
                    self.bump();
                    AttrValue::Str(s)
                }
                _ => {
                    self.error_here(
                        "期望字符串字面量在属性 '=' 后",
                        "expected a string literal after '=' in attribute",
                    );
                    AttrValue::Flag
                }
            }
        } else if self.eat(&TokenKind::LParen) {
            if name == "条件" || name == "cfg" {
                let cond = self.parse_cond_expr();
                if !self.eat(&TokenKind::RParen) {
                    self.error_here(
                        "期望 ')' 结束 #[条件(...)]",
                        "expected ')' to close #[条件(...)]",
                    );
                }
                if let Some(cond) = cond {
                    AttrValue::Cond(cond)
                } else {
                    AttrValue::Flag
                }
            } else {
                let mut raw = Vec::new();
                let mut depth = 1usize;
                while !self.at_eof() && depth > 0 {
                    match self.peek_kind().clone() {
                        TokenKind::LParen => {
                            depth += 1;
                            self.bump();
                        }
                        TokenKind::RParen => {
                            depth -= 1;
                            self.bump();
                        }
                        TokenKind::Ident(s) => {
                            raw.push(s);
                            self.bump();
                        }
                        TokenKind::StringLit(s) => {
                            raw.push(s);
                            self.bump();
                        }
                        TokenKind::Comma => {
                            self.bump();
                        }
                        _ => {
                            raw.push(format!("{:?}", self.peek_kind()));
                            self.bump();
                        }
                    }
                }
                AttrValue::Raw(raw)
            }
        } else {
            AttrValue::Flag
        };
        if !self.eat(&TokenKind::RBracket) {
            self.error_here("期望 ']' 结束属性", "expected ']' to close attribute");
        }
        let span = join_span(start, self.last_span);
        Some(Attribute { name, value, span })
    }

    fn skip_attribute_recover(&mut self) {
        while !self.at_eof() && !self.at(&TokenKind::RBracket) {
            self.bump();
        }
        self.eat(&TokenKind::RBracket);
    }

    fn skip_to_rbracket(&mut self) {
        while !self.at_eof() && !self.at(&TokenKind::RBracket) {
            self.bump();
        }
        self.eat(&TokenKind::RBracket);
    }

    /// 解析条件编译表达式（或 < 且 < 非 < 原子；括号分组）。
    fn parse_cond_expr(&mut self) -> Option<CondExpr> {
        self.parse_cond_or()
    }

    fn parse_cond_or(&mut self) -> Option<CondExpr> {
        let mut lhs = self.parse_cond_and()?;
        while self.at(&TokenKind::Or) || self.at(&TokenKind::PipePipe) {
            self.bump();
            let rhs = self.parse_cond_and()?;
            lhs = CondExpr::Or(Box::new(lhs), Box::new(rhs));
        }
        Some(lhs)
    }

    fn parse_cond_and(&mut self) -> Option<CondExpr> {
        let mut lhs = self.parse_cond_not()?;
        while self.at(&TokenKind::And) || self.at(&TokenKind::AmpAmp) {
            self.bump();
            let rhs = self.parse_cond_not()?;
            lhs = CondExpr::And(Box::new(lhs), Box::new(rhs));
        }
        Some(lhs)
    }

    fn parse_cond_not(&mut self) -> Option<CondExpr> {
        if self.at(&TokenKind::Not) || self.at(&TokenKind::Bang) {
            self.bump();
            let inner = self.parse_cond_not()?;
            return Some(CondExpr::Not(Box::new(inner)));
        }
        self.parse_cond_atom()
    }

    fn parse_cond_atom(&mut self) -> Option<CondExpr> {
        if self.eat(&TokenKind::LParen) {
            let inner = self.parse_cond_expr()?;
            if !self.eat(&TokenKind::RParen) {
                self.error_here(
                    "期望 ')' 闭合条件表达式",
                    "expected ')' to close condition expression",
                );
            }
            return Some(inner);
        }
        let span = self.peek().span;
        let name = match self.peek_kind().clone() {
            TokenKind::Ident(name) => {
                self.bump();
                name
            }
            other => {
                if let Some((zh, _)) = keyword_word(&other) {
                    self.bump();
                    zh.to_string()
                } else {
                    self.error_here(
                        "期望条件谓词（如 目标系统 = \"linux\"）",
                        "expected a condition predicate (e.g. 目标系统 = \"linux\")",
                    );
                    return None;
                }
            }
        };
        if !self.eat(&TokenKind::Eq) {
            self.error_here(
                "条件谓词格式应为 '名字 = \"值\"'",
                "condition predicate must be of the form 'name = \"value\"'",
            );
            return None;
        }
        let value = match self.peek_kind().clone() {
            TokenKind::StringLit(s) => {
                self.bump();
                s
            }
            TokenKind::Ident(s) => {
                self.bump();
                s
            }
            _ => {
                self.error_here(
                    "期望字符串字面量作为条件谓词的值",
                    "expected a string literal as the condition predicate value",
                );
                return None;
            }
        };
        let end = self.last_span;
        Some(CondExpr::Predicate {
            name,
            value,
            span: join_span(span, end),
        })
    }

    fn parse_func_with(&mut self, attrs: Vec<Attribute>, is_pub: bool) -> Option<FuncDecl> {
        let kw = self.bump(); // 函数 / func
        let start = kw.span;

        let name = match self.peek_kind().clone() {
            TokenKind::Ident(name) => {
                self.bump();
                name
            }
            _ => {
                self.error_here(
                    "期望函数名（标识符）在 '函数'/'func' 后",
                    "expected function name (identifier) after '函数'/'func'",
                );
                self.recover_top_level();
                return None;
            }
        };

        let generics = if self.at(&TokenKind::Lt) {
            self.parse_generic_params()
        } else {
            Vec::new()
        };

        if !self.eat(&TokenKind::LParen) {
            self.error_here(
                "期望 '(' 开始函数参数列表",
                "expected '(' to start the parameter list",
            );
            self.recover_top_level();
            return None;
        }

        let params = self.parse_params();

        if !self.eat(&TokenKind::RParen) {
            self.error_here(
                "期望 ')' 结束函数参数列表",
                "expected ')' to close the parameter list",
            );
            if !self.at(&TokenKind::Arrow) && !self.at(&TokenKind::LBrace) {
                self.recover_top_level();
                return None;
            }
        }

        let ret_type = if self.eat(&TokenKind::Arrow) {
            self.parse_type()
        } else {
            None
        };

        if !self.at(&TokenKind::LBrace) {
            self.error_here(
                "期望 '{' 开始函数体",
                "expected '{' to start the function body",
            );
            self.recover_top_level();
            return None;
        }

        let body = self.parse_block();
        let span = join_span(start, body.span);

        Some(FuncDecl {
            name,
            generics,
            params,
            ret_type,
            body,
            span,
            is_pub,
            attrs,
        })
    }

    fn self_type_expr(&self, mutable: bool, span: Span) -> TypeExpr {
        let inner = TypeExpr {
            path: vec!["自我".to_string()],
            generic_args: Vec::new(),
            form: TypeForm::Named,
            span,
        };
        if mutable {
            TypeExpr {
                path: vec!["&可变".to_string()],
                generic_args: Vec::new(),
                form: TypeForm::Ref {
                    inner: Box::new(inner),
                    mutable: true,
                },
                span,
            }
        } else {
            inner
        }
    }

    fn parse_params(&mut self) -> Vec<Param> {
        let mut params = Vec::new();
        let stops = [
            TokenKind::RParen,
            TokenKind::Arrow,
            TokenKind::LBrace,
            TokenKind::Func,
            TokenKind::RBrace,
        ];

        loop {
            if self.at_eof() || self.at_any(&stops) {
                break;
            }

            // 方法接收者：self / &self / &mut self / &可变 self / 引用 self / 引用 可变 self
            let receiver_start = self.peek().span;
            let receiver = if self.at(&TokenKind::SelfKw) {
                self.bump();
                Some((false, false))
            } else if self.at(&TokenKind::Amp) {
                self.bump();
                let mutable = self.eat(&TokenKind::Mut);
                if self.eat(&TokenKind::SelfKw) {
                    Some((true, mutable))
                } else {
                    self.error_here(
                        "期望 'self' 在 '&' 后（接收者写法：&self 或 &可变 self）",
                        "expected 'self' after '&' (receiver forms: &self or &可变 self)",
                    );
                    Some((true, mutable))
                }
            } else if self.at(&TokenKind::Ref) {
                self.bump(); // 引用 / ref
                let mutable = self.eat(&TokenKind::Mut);
                if self.eat(&TokenKind::SelfKw) {
                    Some((true, mutable))
                } else {
                    self.error_here(
                        "期望 'self' 在 '引用' 后（接收者写法：引用 self）",
                        "expected 'self' after '引用' (receiver form: 引用 self)",
                    );
                    Some((true, mutable))
                }
            } else {
                None
            };

            let param = if let Some((is_ref, mutable)) = receiver {
                let mut ty = self.self_type_expr(is_ref && mutable, receiver_start);
                if is_ref && !mutable {
                    // `&self`：不可变引用
                    let inner = TypeExpr {
                        path: vec!["自我".to_string()],
                        generic_args: Vec::new(),
                        form: TypeForm::Named,
                        span: receiver_start,
                    };
                    ty = TypeExpr {
                        path: vec!["&".to_string()],
                        generic_args: Vec::new(),
                        form: TypeForm::Ref {
                            inner: Box::new(inner),
                            mutable: false,
                        },
                        span: receiver_start,
                    };
                }
                Some(Param {
                    name: "self".to_string(),
                    ty,
                    span: join_span(receiver_start, self.last_span),
                })
            } else {
                self.parse_param()
            };

            match param {
                Some(param) => params.push(param),
                None => {
                    self.recover_in_list(&stops);
                    if self.eat(&TokenKind::Comma) {
                        continue;
                    }
                    break;
                }
            }

            if self.eat(&TokenKind::Comma) {
                continue;
            }

            if self.at_eof() || self.at_any(&stops) {
                break;
            }

            self.error_here(
                "期望 ',' 或 ')' 分隔函数参数",
                "expected ',' or ')' between parameters",
            );
            self.recover_in_list(&stops);
            if self.eat(&TokenKind::Comma) {
                continue;
            }
            break;
        }

        params
    }

    fn parse_param(&mut self) -> Option<Param> {
        let start = self.peek().span;
        let name = match self.peek_kind().clone() {
            TokenKind::Ident(name) => {
                self.bump();
                name
            }
            TokenKind::SelfKw => {
                self.bump();
                "self".to_string()
            }
            _ => {
                self.error_here(
                    "期望参数名（标识符）",
                    "expected parameter name (identifier)",
                );
                return None;
            }
        };

        if !self.eat(&TokenKind::Colon) {
            self.error_here(
                "期望 ':' 在参数名后（格式：名字: 类型）",
                "expected ':' after parameter name (format: name: type)",
            );
            if !self.at_type_start() {
                return None;
            }
        }

        let ty = self.parse_type()?;
        let span = join_span(start, ty.span);
        Some(Param { name, ty, span })
    }

    // ------------------------------------------------------------------
    // 类型表达式
    // ------------------------------------------------------------------

    fn at_type_start(&self) -> bool {
        matches!(
            self.peek_kind(),
            TokenKind::Ident(_)
                | TokenKind::Null
                | TokenKind::Amp
                | TokenKind::Ref
                | TokenKind::Mut
                | TokenKind::LParen
                | TokenKind::SelfKw
        )
    }

    fn parse_type(&mut self) -> Option<TypeExpr> {
        let start_span = self.peek().span;
        match self.peek_kind().clone() {
            TokenKind::Amp => {
                self.bump();
                let mutable = self.eat(&TokenKind::Mut);
                let inner = self.parse_type()?;
                let span = join_span(start_span, inner.span);
                return Some(TypeExpr {
                    path: vec![if mutable { "&可变" } else { "&" }.to_string()],
                    generic_args: Vec::new(),
                    form: TypeForm::Ref {
                        inner: Box::new(inner),
                        mutable,
                    },
                    span,
                });
            }
            TokenKind::Mut => {
                self.bump();
                if self.eat(&TokenKind::Ref) {
                    // 可变引用<T> / 可变引用 T
                    let inner = self.parse_ref_inner()?;
                    let span = join_span(start_span, inner.span);
                    return Some(TypeExpr {
                        path: vec!["可变引用".to_string()],
                        generic_args: Vec::new(),
                        form: TypeForm::Ref {
                            inner: Box::new(inner),
                            mutable: true,
                        },
                        span,
                    });
                }
                if self.peek_kind() == &TokenKind::Ident("可变切片".to_string()) {
                    self.bump();
                    let inner = self.parse_generic_single("可变切片")?;
                    let span = join_span(start_span, inner.span);
                    return Some(TypeExpr {
                        path: vec!["可变切片".to_string()],
                        generic_args: Vec::new(),
                        form: TypeForm::Slice {
                            inner: Box::new(inner),
                            mutable: true,
                        },
                        span,
                    });
                }
                self.error_here(
                    "期望 '引用' 或 '可变切片' 在 '可变' 后",
                    "expected '引用' or '可变切片' after '可变'",
                );
                return None;
            }
            TokenKind::Ref => {
                self.bump();
                let inner = self.parse_ref_inner()?;
                let span = join_span(start_span, inner.span);
                return Some(TypeExpr {
                    path: vec!["引用".to_string()],
                    generic_args: Vec::new(),
                    form: TypeForm::Ref {
                        inner: Box::new(inner),
                        mutable: false,
                    },
                    span,
                });
            }
            TokenKind::LParen => {
                self.bump();
                if self.eat(&TokenKind::RParen) {
                    let span = join_span(start_span, self.last_span);
                    return Some(TypeExpr {
                        path: vec!["()".to_string()],
                        generic_args: Vec::new(),
                        form: TypeForm::Tuple(Vec::new()),
                        span,
                    });
                }
                let first = self.parse_type()?;
                if self.eat(&TokenKind::Comma) {
                    let mut elems = vec![first];
                    loop {
                        if self.at(&TokenKind::RParen) {
                            break;
                        }
                        elems.push(self.parse_type()?);
                        if !self.eat(&TokenKind::Comma) {
                            break;
                        }
                    }
                    if !self.eat(&TokenKind::RParen) {
                        self.error_here(
                            "期望 ')' 结束元组类型",
                            "expected ')' to close tuple type",
                        );
                    }
                    let span = join_span(start_span, self.last_span);
                    return Some(TypeExpr {
                        path: vec!["元组".to_string()],
                        generic_args: Vec::new(),
                        form: TypeForm::Tuple(elems),
                        span,
                    });
                }
                if !self.eat(&TokenKind::RParen) {
                    self.error_here(
                        "期望 ')' 闭合括号类型",
                        "expected ')' to close parenthesized type",
                    );
                }
                let span = join_span(start_span, self.last_span);
                return Some(TypeExpr {
                    path: first.path,
                    generic_args: Vec::new(),
                    form: first.form,
                    span,
                });
            }
            _ => {}
        }

        let first = match self.peek_kind().clone() {
            TokenKind::Ident(name) => {
                self.bump();
                name
            }
            TokenKind::Null => {
                self.bump();
                "空".to_string()
            }
            TokenKind::SelfKw => {
                self.bump();
                "自我".to_string()
            }
            _ => {
                self.error_here("期望类型名（标识符）", "expected type name (identifier)");
                return None;
            }
        };

        // 特殊泛型类型：切片<T> / 可变切片<T>；其余 `名字<实参...>` 为泛型具名类型。
        let mut generic_args: Vec<TypeExpr> = Vec::new();
        if self.at(&TokenKind::Lt) {
            match first.as_str() {
                "切片" => {
                    let inner = self.parse_generic_single("切片")?;
                    let span = join_span(start_span, inner.span);
                    return Some(TypeExpr {
                        path: vec!["切片".to_string()],
                        generic_args: Vec::new(),
                        form: TypeForm::Slice {
                            inner: Box::new(inner),
                            mutable: false,
                        },
                        span,
                    });
                }
                "可变切片" => {
                    let inner = self.parse_generic_single("可变切片")?;
                    let span = join_span(start_span, inner.span);
                    return Some(TypeExpr {
                        path: vec!["可变切片".to_string()],
                        generic_args: Vec::new(),
                        form: TypeForm::Slice {
                            inner: Box::new(inner),
                            mutable: true,
                        },
                        span,
                    });
                }
                _ => {
                    generic_args = self.parse_generic_args();
                }
            }
        }

        let mut path = vec![first];
        let mut end_span = self.last_span;

        while self.at(&TokenKind::ColonColon) {
            self.bump();
            let segment = match self.peek_kind().clone() {
                TokenKind::Ident(name) => {
                    self.bump();
                    name
                }
                TokenKind::Null => {
                    self.bump();
                    "空".to_string()
                }
                _ => {
                    self.error_here(
                        "期望类型路径段（标识符）在 '::' 后",
                        "expected type path segment (identifier) after '::'",
                    );
                    break;
                }
            };
            path.push(segment);
            end_span = self.last_span;
        }

        if self.at(&TokenKind::Lt) {
            generic_args = self.parse_generic_args();
            end_span = self.last_span;
        }

        let span = join_span(start_span, end_span);
        Some(TypeExpr {
            path,
            generic_args,
            form: TypeForm::Named,
            span,
        })
    }

    /// 解析泛型参数声明 `<T, U: 显示 + 比较>`。
    fn parse_generic_params(&mut self) -> Vec<GenericParam> {
        let mut params = Vec::new();
        if !self.eat(&TokenKind::Lt) {
            self.error_here(
                "期望 '<' 开始泛型参数",
                "expected '<' to start generic parameters",
            );
            return params;
        }
        loop {
            if self.eat(&TokenKind::Gt) || self.at_eof() {
                break;
            }
            let start = self.peek().span;
            let name = match self.peek_kind().clone() {
                TokenKind::Ident(name) => {
                    self.bump();
                    name
                }
                _ => {
                    self.error_here(
                        "期望泛型参数名（标识符）",
                        "expected generic parameter name",
                    );
                    while !self.at_eof()
                        && !self.at(&TokenKind::Comma)
                        && !self.at(&TokenKind::Gt)
                        && !self.at(&TokenKind::Shr)
                    {
                        self.bump();
                    }
                    if self.eat(&TokenKind::Comma) {
                        continue;
                    }
                    if self.at(&TokenKind::Gt) {
                        self.bump();
                    }
                    break;
                }
            };
            let mut bounds = Vec::new();
            if self.eat(&TokenKind::Colon) {
                loop {
                    match self.peek_kind().clone() {
                        TokenKind::Ident(bound) => {
                            self.bump();
                            bounds.push(bound);
                        }
                        _ => {
                            self.error_here(
                                "期望内建接口约束名（显示/比较/哈希/默认/复制/克隆/析构）",
                                "expected a built-in interface bound name",
                            );
                            break;
                        }
                    }
                    if !self.eat(&TokenKind::Plus) {
                        break;
                    }
                }
            }
            let span = join_span(start, self.last_span);
            params.push(GenericParam { name, bounds, span });
            if self.eat(&TokenKind::Comma) {
                continue;
            }
            if self.eat(&TokenKind::Gt) {
                break;
            }
            if self.at(&TokenKind::Shr) {
                self.red_gt_recover();
                break;
            }
            self.error_here(
                "期望 ',' 或 '>' 分隔/结束泛型参数",
                "expected ',' or '>' in generic parameters",
            );
            while !self.at_eof() && !self.at(&TokenKind::Comma) && !self.at(&TokenKind::Gt) {
                self.bump();
            }
            if self.eat(&TokenKind::Comma) {
                continue;
            }
            self.eat(&TokenKind::Gt);
            break;
        }
        params
    }

    /// 解析泛型实参列表 `<T, U>`。
    fn parse_generic_args(&mut self) -> Vec<TypeExpr> {
        let mut args = Vec::new();
        if !self.eat(&TokenKind::Lt) {
            self.error_here(
                "期望 '<' 开始泛型实参",
                "expected '<' to start generic arguments",
            );
            return args;
        }
        loop {
            if self.at(&TokenKind::Gt) || self.at_eof() {
                break;
            }
            match self.parse_type() {
                Some(ty) => args.push(ty),
                None => break,
            }
            if self.eat(&TokenKind::Comma) {
                continue;
            }
            if self.eat(&TokenKind::Gt) {
                break;
            }
            if self.at(&TokenKind::Shr) {
                self.red_gt_recover();
                break;
            }
            self.error_here(
                "期望 ',' 或 '>' 分隔/结束泛型实参",
                "expected ',' or '>' in generic arguments",
            );
            while !self.at_eof() && !self.at(&TokenKind::Gt) && !self.at(&TokenKind::Comma) {
                self.bump();
            }
            if self.eat(&TokenKind::Comma) {
                continue;
            }
            if self.eat(&TokenKind::Gt) {
                break;
            }
            break;
        }
        args
    }

    fn parse_ref_inner(&mut self) -> Option<TypeExpr> {
        if self.eat(&TokenKind::Lt) {
            let inner = self.parse_type()?;
            if !self.eat(&TokenKind::Gt) {
                self.red_gt_recover();
            }
            Some(inner)
        } else {
            self.parse_type()
        }
    }

    fn parse_generic_single(&mut self, _name: &str) -> Option<TypeExpr> {
        if !self.eat(&TokenKind::Lt) {
            self.error_here(
                "期望 '<' 开始泛型参数",
                "expected '<' to start generic arguments",
            );
            return None;
        }
        let inner = self.parse_type()?;
        if !self.eat(&TokenKind::Gt) {
            self.red_gt_recover();
        }
        Some(inner)
    }

    fn red_gt_recover(&mut self) {
        // 词法器把 `>>` 作为单一 Token；闭合嵌套泛型时需要拆分为两个 '>'。
        if self.at(&TokenKind::Shr) {
            self.bump();
            // 通过插入一个 Gt Token 模拟已消费一半。
            let span = self.last_span;
            self.tokens
                .insert(self.pos, Token::new(TokenKind::Gt, span));
        } else {
            self.error_here(
                "期望 '>' 结束泛型参数",
                "expected '>' to close generic arguments",
            );
        }
    }

    fn skip_angle_brackets(&mut self) {
        let mut depth: i32 = 0;
        while !self.at_eof() {
            match self.peek_kind().clone() {
                TokenKind::Lt => {
                    depth += 1;
                    self.bump();
                }
                TokenKind::Gt => {
                    depth -= 1;
                    self.bump();
                    if depth <= 0 {
                        break;
                    }
                }
                TokenKind::Shl => {
                    depth += 2;
                    self.bump();
                }
                TokenKind::Shr => {
                    depth -= 2;
                    self.bump();
                    if depth <= 0 {
                        break;
                    }
                }
                TokenKind::Semi | TokenKind::LBrace | TokenKind::RBrace => break,
                _ => {
                    self.bump();
                }
            }
        }
    }

    // ------------------------------------------------------------------
    // 结构体、枚举、实现、常量、静态、模块、使用、接口
    // ------------------------------------------------------------------

    fn parse_struct(&mut self, attrs: Vec<Attribute>, is_pub: bool) -> Option<StructDecl> {
        let kw = self.bump(); // 结构体
        let start = kw.span;
        let name = match self.peek_kind().clone() {
            TokenKind::Ident(name) => {
                self.bump();
                name
            }
            _ => {
                self.error_here(
                    "期望结构体名（标识符）在 '结构体'/'struct' 后",
                    "expected struct name (identifier) after '结构体'/'struct'",
                );
                self.recover_top_level();
                return None;
            }
        };
        let generics = if self.at(&TokenKind::Lt) {
            self.parse_generic_params()
        } else {
            Vec::new()
        };
        if !self.eat(&TokenKind::LBrace) {
            self.error_here(
                "期望 '{' 开始结构体字段列表",
                "expected '{' to start struct fields",
            );
            self.recover_top_level();
            return None;
        }
        let fields = self.parse_field_decls();
        let span = join_span(start, self.last_span);
        Some(StructDecl {
            name,
            generics,
            fields,
            is_pub,
            attrs,
            span,
        })
    }

    fn parse_field_decls(&mut self) -> Vec<FieldDecl> {
        let mut fields = Vec::new();
        loop {
            if self.eat(&TokenKind::RBrace) || self.at_eof() {
                break;
            }
            if self.eat(&TokenKind::Comma) || self.eat(&TokenKind::Semi) {
                continue;
            }
            let attrs = self.parse_attributes();
            let before = self.pos;
            let is_pub = self.eat(&TokenKind::Pub);
            let name_span = self.peek().span;
            let name = match self.peek_kind().clone() {
                TokenKind::Ident(name) => {
                    self.bump();
                    name
                }
                _ => {
                    self.error_here("期望字段名（标识符）", "expected field name (identifier)");
                    self.skip_field_recover();
                    if self.pos == before {
                        self.bump();
                    }
                    continue;
                }
            };
            if !self.eat(&TokenKind::Colon) {
                self.error_here(
                    "期望 ':' 在字段名后（格式：字段: 类型）",
                    "expected ':' after field name (format: field: type)",
                );
                self.skip_field_recover();
                continue;
            }
            let Some(ty) = self.parse_type() else {
                self.skip_field_recover();
                continue;
            };
            let span = join_span(name_span, ty.span);
            fields.push(FieldDecl {
                name,
                ty,
                is_pub,
                attrs,
                span,
            });
            if !self.eat(&TokenKind::Comma)
                && !self.eat(&TokenKind::Semi)
                && !self.at(&TokenKind::RBrace)
                && !self.at_eof()
            {
                self.error_here(
                    "期望 ',' 或 '}' 分隔结构体字段",
                    "expected ',' or '}' between struct fields",
                );
                self.skip_field_recover();
            }
        }
        fields
    }

    fn skip_field_recover(&mut self) {
        while !self.at_eof()
            && !self.at(&TokenKind::Comma)
            && !self.at(&TokenKind::Semi)
            && !self.at(&TokenKind::RBrace)
        {
            self.bump();
        }
        self.eat(&TokenKind::Comma);
        self.eat(&TokenKind::Semi);
    }

    fn parse_enum(&mut self, attrs: Vec<Attribute>, is_pub: bool) -> Option<EnumDecl> {
        let kw = self.bump(); // 枚举
        let start = kw.span;
        let name = match self.peek_kind().clone() {
            TokenKind::Ident(name) => {
                self.bump();
                name
            }
            _ => {
                self.error_here(
                    "期望枚举名（标识符）在 '枚举'/'enum' 后",
                    "expected enum name (identifier) after '枚举'/'enum'",
                );
                self.recover_top_level();
                return None;
            }
        };
        let generics = if self.at(&TokenKind::Lt) {
            self.parse_generic_params()
        } else {
            Vec::new()
        };
        if !self.eat(&TokenKind::LBrace) {
            self.error_here(
                "期望 '{' 开始枚举变体列表",
                "expected '{' to start enum variants",
            );
            self.recover_top_level();
            return None;
        }
        let mut variants = Vec::new();
        loop {
            if self.eat(&TokenKind::RBrace) || self.at_eof() {
                break;
            }
            if self.eat(&TokenKind::Comma) {
                continue;
            }
            let vstart = self.peek().span;
            let vname = match self.peek_kind().clone() {
                TokenKind::Ident(name) => {
                    self.bump();
                    name
                }
                _ => {
                    self.error_here(
                        "期望枚举变体名（标识符）",
                        "expected enum variant name (identifier)",
                    );
                    self.skip_field_recover();
                    continue;
                }
            };
            let (fields, is_tuple) = if self.eat(&TokenKind::LParen) {
                let mut fields = Vec::new();
                let mut index = 0usize;
                loop {
                    if self.eat(&TokenKind::RParen) || self.at_eof() {
                        break;
                    }
                    let fspan = self.peek().span;
                    let Some(ty) = self.parse_type() else {
                        self.skip_to_rparen();
                        break;
                    };
                    fields.push(FieldDecl {
                        name: index.to_string(),
                        ty,
                        is_pub: true,
                        attrs: Vec::new(),
                        span: fspan,
                    });
                    index += 1;
                    if !self.eat(&TokenKind::Comma) {
                        if !self.eat(&TokenKind::RParen) {
                            self.error_here(
                                "期望 ',' 或 ')' 分隔元组变体字段",
                                "expected ',' or ')' between tuple variant fields",
                            );
                            self.skip_to_rparen();
                        }
                        break;
                    }
                }
                (fields, true)
            } else if self.eat(&TokenKind::LBrace) {
                (self.parse_field_decls(), false)
            } else {
                (Vec::new(), false)
            };
            let vspan = join_span(vstart, self.last_span);
            variants.push(VariantDecl {
                name: vname,
                fields,
                is_tuple,
                span: vspan,
            });
            if !self.eat(&TokenKind::Comma) && !self.at(&TokenKind::RBrace) && !self.at_eof() {
                self.error_here(
                    "期望 ',' 或 '}' 分隔枚举变体",
                    "expected ',' or '}' between enum variants",
                );
                self.skip_field_recover();
            }
        }
        let span = join_span(start, self.last_span);
        Some(EnumDecl {
            name,
            generics,
            variants,
            is_pub,
            attrs,
            span,
        })
    }

    fn skip_to_rparen(&mut self) {
        while !self.at_eof() && !self.at(&TokenKind::RParen) {
            self.bump();
        }
        self.eat(&TokenKind::RParen);
    }

    fn parse_impl(&mut self, attrs: Vec<Attribute>, is_pub: bool) -> Option<ImplDecl> {
        let kw = self.bump(); // 实现
        let start = kw.span;

        let generics = if self.at(&TokenKind::Lt) {
            self.parse_generic_params()
        } else {
            Vec::new()
        };

        // 识别 `实现 复制 对于 类型 { ... }` / `实现 克隆 对于 T` / `实现 析构 对于 T`
        let trait_name = if matches!(self.peek_kind(), TokenKind::Ident(_))
            && matches!(self.peek_n(1).kind, TokenKind::For)
        {
            let name = match self.bump().kind {
                TokenKind::Ident(name) => name,
                _ => unreachable!(),
            };
            self.bump(); // 对于
            Some(name)
        } else {
            None
        };

        let Some(target) = self.parse_type() else {
            self.recover_top_level();
            return None;
        };

        if !self.eat(&TokenKind::LBrace) {
            self.error_here("期望 '{' 开始实现块", "expected '{' to start impl block");
            self.recover_top_level();
            return None;
        }

        let mut funcs = Vec::new();
        while !self.at_eof() && !self.at(&TokenKind::RBrace) {
            let before = self.pos;
            if self.at(&TokenKind::Semi) {
                self.bump();
                continue;
            }
            let prefix = self.parse_item_prefix();
            if self.at(&TokenKind::Func) {
                if let Some(func) = self.parse_func_with(prefix.attrs, prefix.is_pub) {
                    funcs.push(func);
                }
            } else {
                let span = self.peek().span;
                self.error_at(
                    span,
                    "实现块内只支持函数/方法声明",
                    "only function/method declarations are allowed inside impl blocks",
                );
                self.recover_to_impl_boundary();
            }
            if self.pos == before {
                self.bump();
            }
        }
        if !self.eat(&TokenKind::RBrace) {
            self.error_here("期望 '}' 结束实现块", "expected '}' to close impl block");
        }
        let span = join_span(start, self.last_span);
        Some(ImplDecl {
            generics,
            trait_name,
            target,
            funcs,
            is_pub,
            attrs,
            span,
        })
    }

    fn recover_to_impl_boundary(&mut self) {
        let mut depth = 0usize;
        while !self.at_eof() {
            match self.peek_kind() {
                TokenKind::LBrace => {
                    depth += 1;
                    self.bump();
                }
                TokenKind::RBrace => {
                    if depth == 0 {
                        break;
                    }
                    depth -= 1;
                    self.bump();
                }
                TokenKind::Func if depth == 0 => break,
                _ => {
                    self.bump();
                }
            }
        }
    }

    fn parse_const_decl(&mut self, attrs: Vec<Attribute>, is_pub: bool) -> Option<ConstDecl> {
        let kw = self.bump(); // 常量
        let start = kw.span;
        let name = match self.peek_kind().clone() {
            TokenKind::Ident(name) => {
                self.bump();
                name
            }
            _ => {
                self.error_here(
                    "期望常量名（标识符）在 '常量'/'const' 后",
                    "expected constant name (identifier) after '常量'/'const'",
                );
                self.recover_top_level();
                return None;
            }
        };
        if !self.eat(&TokenKind::Colon) {
            self.error_here(
                "常量声明必须带类型标注（缺少 ':' 和类型）",
                "const declaration requires a type annotation (missing ':' and type)",
            );
            self.recover_top_level();
            return None;
        }
        let Some(ty) = self.parse_type() else {
            self.recover_top_level();
            return None;
        };
        if !self.eat(&TokenKind::Eq) {
            self.error_here(
                "期望 '=' 在常量定义中（格式：常量 名字 : 类型 = 表达式;）",
                "expected '=' in const declaration (format: const name : type = expr;)",
            );
            self.recover_top_level();
            return None;
        }
        let Some(init) = self.parse_expr() else {
            self.recover_top_level();
            return None;
        };
        if !self.eat(&TokenKind::Semi) {
            self.error_here(
                "期望 ';' 结束常量声明",
                "expected ';' to end const declaration",
            );
            self.sync_statement();
        }
        let span = join_span(start, self.last_span);
        Some(ConstDecl {
            name,
            ty,
            init: init.expr,
            is_pub,
            attrs,
            span,
        })
    }

    fn parse_static_decl(&mut self, attrs: Vec<Attribute>, is_pub: bool) -> Option<StaticDecl> {
        let kw = self.bump(); // 静态
        let start = kw.span;
        let mutable = self.eat(&TokenKind::Mut);
        let name = match self.peek_kind().clone() {
            TokenKind::Ident(name) => {
                self.bump();
                name
            }
            _ => {
                self.error_here(
                    "期望静态项名（标识符）在 '静态'/'static' 后",
                    "expected static item name (identifier) after '静态'/'static'",
                );
                self.recover_top_level();
                return None;
            }
        };
        if !self.eat(&TokenKind::Colon) {
            self.error_here(
                "静态项必须带类型标注（缺少 ':' 和类型）",
                "static items require a type annotation (missing ':' and type)",
            );
            self.recover_top_level();
            return None;
        }
        let Some(ty) = self.parse_type() else {
            self.recover_top_level();
            return None;
        };
        if !self.eat(&TokenKind::Eq) {
            self.error_here(
                "期望 '=' 在静态定义中（格式：静态 名字 : 类型 = 常量表达式;）",
                "expected '=' in static definition (format: static name : type = const-expr;)",
            );
            self.recover_top_level();
            return None;
        }
        let Some(init) = self.parse_expr() else {
            self.recover_top_level();
            return None;
        };
        if !self.eat(&TokenKind::Semi) {
            self.error_here(
                "期望 ';' 结束静态声明",
                "expected ';' to end static declaration",
            );
            self.sync_statement();
        }
        let span = join_span(start, self.last_span);
        Some(StaticDecl {
            name,
            ty,
            init: init.expr,
            mutable,
            is_pub,
            attrs,
            span,
        })
    }

    fn parse_mod_decl(&mut self) -> Option<ModDecl> {
        let kw = self.bump(); // 模块 / mod
        let start = kw.span;
        let name = match self.peek_kind().clone() {
            TokenKind::Ident(name) => {
                self.bump();
                name
            }
            _ => {
                self.error_here(
                    "期望模块名（标识符）在 '模块'/'mod' 后",
                    "expected module name (identifier) after '模块'/'mod'",
                );
                self.recover_top_level();
                return None;
            }
        };
        let mut items = Vec::new();
        if self.eat(&TokenKind::Semi) {
            // 外部文件模块声明：M2 核心库自动按文件加载，这里作为声明接受。
        } else if self.eat(&TokenKind::LBrace) {
            while !self.at_eof() && !self.at(&TokenKind::RBrace) {
                let before = self.pos;
                self.parse_top_item(&mut items);
                if self.pos == before {
                    self.bump();
                }
            }
            if !self.eat(&TokenKind::RBrace) {
                self.error_here(
                    "期望 '}' 结束内联模块",
                    "expected '}' to close inline module",
                );
            }
        } else {
            self.error_here(
                "期望 ';' 或 '{' 在模块名后",
                "expected ';' or '{' after module name",
            );
            self.recover_top_level();
        }
        let span = join_span(start, self.last_span);
        Some(ModDecl { name, items, span })
    }

    fn parse_use_decl(&mut self) -> Option<UseDecl> {
        let kw = self.bump(); // 使用
        let start = kw.span;
        let mut path = Vec::new();
        loop {
            match self.peek_kind().clone() {
                TokenKind::Ident(seg) => {
                    self.bump();
                    path.push(seg);
                }
                _ => {
                    self.error_here(
                        "期望路径段（标识符）在 '使用'/'use' 后",
                        "expected path segment (identifier) after '使用'/'use'",
                    );
                    break;
                }
            }
            if !self.eat(&TokenKind::ColonColon) {
                break;
            }
        }
        if !self.eat(&TokenKind::Semi) {
            self.error_here(
                "期望 ';' 结束 使用 声明",
                "expected ';' to end use declaration",
            );
            self.sync_statement();
        } else {
            self.bump_back_semi_span();
        }
        if path.is_empty() {
            self.recover_top_level();
            return None;
        }
        let span = join_span(start, self.last_span);
        Some(UseDecl { path, span })
    }

    fn bump_back_semi_span(&mut self) {
        // 占位：消耗分号后 last_span 已含分号，无需额外操作。
    }

    fn parse_trait_decl(&mut self) -> Option<TraitDecl> {
        let kw = self.bump(); // 接口 / trait
        let start = kw.span;
        let name = match self.peek_kind().clone() {
            TokenKind::Ident(name) => {
                self.bump();
                name
            }
            _ => {
                self.error_here(
                    "期望接口名（标识符）在 '接口'/'trait' 后",
                    "expected trait name (identifier) after '接口'/'trait'",
                );
                self.recover_top_level();
                return None;
            }
        };
        // 跳过接口体（保持结构平衡），类型检查阶段给出 `Mx 支持` 诊断。
        if self.at(&TokenKind::Lt) {
            self.skip_angle_brackets();
        }
        if self.eat(&TokenKind::LBrace) {
            let mut depth = 1usize;
            while !self.at_eof() && depth > 0 {
                match self.peek_kind() {
                    TokenKind::LBrace => {
                        depth += 1;
                        self.bump();
                    }
                    TokenKind::RBrace => {
                        depth -= 1;
                        self.bump();
                    }
                    _ => {
                        self.bump();
                    }
                }
            }
        } else {
            self.eat(&TokenKind::Semi);
        }
        let span = join_span(start, self.last_span);
        Some(TraitDecl { name, span })
    }

    // ------------------------------------------------------------------
    // 块、语句与声明
    // ------------------------------------------------------------------

    /// 解析块：`{ 语句* 尾表达式? }`。
    fn parse_block(&mut self) -> Block {
        let open = self.bump(); // {
        let start = open.span;

        let mut stmts = Vec::new();
        let mut tail = None;
        let mut closed = false;

        loop {
            if self.at(&TokenKind::RBrace) {
                self.bump();
                closed = true;
                break;
            }
            if self.at_eof() {
                break;
            }
            if self.eat(&TokenKind::Semi) {
                continue;
            }

            // 兼容 `可变 定义 x = ...` 与 `定义 可变 x = ...` 两种写法。
            let prefix_mutable =
                if self.at(&TokenKind::Mut) && matches!(self.peek_n(1).kind, TokenKind::Let) {
                    self.bump();
                    true
                } else {
                    false
                };

            if self.at(&TokenKind::Let) {
                if let Some(stmt) = self.parse_let_stmt(prefix_mutable) {
                    stmts.push(stmt);
                }
                continue;
            }
            if self.at(&TokenKind::Const) {
                if let Some(stmt) = self.parse_const_stmt() {
                    stmts.push(stmt);
                }
                continue;
            }
            if self.at(&TokenKind::Static) {
                self.error_here(
                    "局部静态项需 M7 支持（请使用 定义 或 常量）",
                    "local static items require M7 support (use 定义/let or 常量/const instead)",
                );
                self.sync_statement();
                continue;
            }

            let before = self.pos;
            let expr = match self.parse_expr() {
                Some(expr) => expr,
                None => {
                    if self.pos == before {
                        self.bump();
                    }
                    self.sync_statement();
                    continue;
                }
            };

            // 赋值语句：`x = e;`、`x.f += e;`、`*p = e;`
            if let Some(assign_op) = assignment_op(self.peek_kind()) {
                self.bump();
                let Some(value) = self.parse_expr() else {
                    self.sync_statement();
                    continue;
                };
                let semi = if self.eat(&TokenKind::Semi) {
                    self.last_span
                } else {
                    self.error_here(
                        "期望 ';' 结束赋值语句",
                        "expected ';' to end assignment statement",
                    );
                    value.span
                };
                let span = join_span(expr.span, semi);
                stmts.push(Stmt::Assign {
                    target: expr.expr,
                    op: assign_op,
                    value: value.expr,
                    span,
                });
                continue;
            }

            if self.eat(&TokenKind::Semi) {
                stmts.push(Stmt::Expr(expr.expr));
            } else if self.at(&TokenKind::RBrace) {
                tail = Some(Box::new(expr.expr));
            } else if self.at_eof() {
                tail = Some(Box::new(expr.expr));
                break;
            } else {
                self.error_here(
                    "期望 ';' 结束表达式语句",
                    "expected ';' to end expression statement",
                );
                stmts.push(Stmt::Expr(expr.expr));
                if !self.can_start_stmt() {
                    self.sync_statement();
                }
            }
        }

        if !closed {
            self.error_here("期望 '}' 结束块", "expected '}' to close block");
        }

        let span = join_span(start, self.last_span);
        Block { stmts, tail, span }
    }

    /// `[可变] 定义 [可变] 名字 [ : 类型 ] = 表达式 ;`
    fn parse_let_stmt(&mut self, prefix_mutable: bool) -> Option<Stmt> {
        let kw = self.bump(); // 定义 / let
        let start = kw.span;
        let mutable = prefix_mutable || self.eat(&TokenKind::Mut);

        let name = match self.peek_kind().clone() {
            TokenKind::Ident(name) => {
                self.bump();
                name
            }
            _ => {
                self.error_here(
                    "期望变量名（标识符）在 '定义'/'let' 后",
                    "expected variable name (identifier) after '定义'/'let'",
                );
                self.sync_statement();
                return None;
            }
        };

        let ty = if self.eat(&TokenKind::Colon) {
            match self.parse_type() {
                Some(ty) => Some(ty),
                None => {
                    self.sync_statement();
                    return None;
                }
            }
        } else {
            None
        };

        if !self.eat(&TokenKind::Eq) {
            self.error_here(
                "期望 '=' 在变量定义中（格式：定义 名字 [ : 类型 ] = 表达式;）",
                "expected '=' in let declaration (format: let name [ : type ] = expr;)",
            );
            self.sync_statement();
            return None;
        }

        let Some(init) = self.parse_expr() else {
            self.sync_statement();
            return None;
        };

        let semi_span = if self.eat(&TokenKind::Semi) {
            Some(self.last_span)
        } else {
            self.error_here("期望 ';' 结束定义语句", "expected ';' to end let statement");
            None
        };

        if semi_span.is_none()
            && !self.at(&TokenKind::RBrace)
            && !self.at_eof()
            && !self.can_start_stmt()
        {
            self.sync_statement();
        }

        let end = semi_span.unwrap_or(init.span);
        let span = join_span(start, end);
        Some(Stmt::Let {
            name,
            mutable,
            ty,
            init: init.expr,
            span,
        })
    }

    /// `常量 名字 : 类型 = 表达式 ;`（类型标注必填）
    fn parse_const_stmt(&mut self) -> Option<Stmt> {
        let kw = self.bump(); // 常量 / const
        let start = kw.span;

        let name = match self.peek_kind().clone() {
            TokenKind::Ident(name) => {
                self.bump();
                name
            }
            _ => {
                self.error_here(
                    "期望常量名（标识符）在 '常量'/'const' 后",
                    "expected constant name (identifier) after '常量'/'const'",
                );
                self.sync_statement();
                return None;
            }
        };

        if !self.eat(&TokenKind::Colon) {
            self.error_here(
                "常量声明必须带类型标注（缺少 ':' 和类型）",
                "const declaration requires a type annotation (missing ':' and type)",
            );
            self.sync_statement();
            return None;
        }

        let Some(ty) = self.parse_type() else {
            self.sync_statement();
            return None;
        };

        if !self.eat(&TokenKind::Eq) {
            self.error_here(
                "期望 '=' 在常量定义中（格式：常量 名字 : 类型 = 表达式;）",
                "expected '=' in const declaration (format: const name : type = expr;)",
            );
            self.sync_statement();
            return None;
        }

        let Some(init) = self.parse_expr() else {
            self.sync_statement();
            return None;
        };

        let semi_span = if self.eat(&TokenKind::Semi) {
            Some(self.last_span)
        } else {
            self.error_here(
                "期望 ';' 结束常量定义语句",
                "expected ';' to end const statement",
            );
            None
        };

        if semi_span.is_none()
            && !self.at(&TokenKind::RBrace)
            && !self.at_eof()
            && !self.can_start_stmt()
        {
            self.sync_statement();
        }

        let end = semi_span.unwrap_or(init.span);
        let span = join_span(start, end);
        Some(Stmt::Const {
            name,
            ty,
            init: init.expr,
            span,
        })
    }

    // ------------------------------------------------------------------
    // 表达式：优先级爬升 + 前缀一元 + 后缀
    // ------------------------------------------------------------------

    fn parse_expr(&mut self) -> Option<PExpr> {
        self.parse_binary(1)
    }

    fn parse_expr_no_struct(&mut self) -> Option<PExpr> {
        let saved = self.no_struct_lit;
        self.no_struct_lit = true;
        let result = self.parse_expr();
        self.no_struct_lit = saved;
        result
    }

    fn parse_binary(&mut self, min_prec: u8) -> Option<PExpr> {
        let mut lhs = self.parse_unary()?;

        while let Some((op, prec)) = binary_op(self.peek_kind()) {
            if prec < min_prec {
                break;
            }
            self.bump();

            let rhs = self.parse_binary(prec + 1)?;
            let PExpr {
                expr: lhs_expr,
                span: lhs_span,
            } = lhs;
            let PExpr {
                expr: rhs_expr,
                span: rhs_span,
            } = rhs;
            let span = join_span(lhs_span, rhs_span);
            lhs = PExpr {
                expr: Expr::Binary {
                    op,
                    lhs: Box::new(lhs_expr),
                    rhs: Box::new(rhs_expr),
                    span,
                },
                span,
            };
        }

        Some(lhs)
    }

    fn parse_unary(&mut self) -> Option<PExpr> {
        let op = match self.peek_kind() {
            TokenKind::Minus => Some((UnaryOp::Neg, false)),
            TokenKind::Not => Some((UnaryOp::Not, false)),
            TokenKind::Amp => Some((UnaryOp::Ref, true)),
            TokenKind::Star => Some((UnaryOp::Deref, false)),
            _ => None,
        };

        if let Some((mut op, is_amp)) = op {
            let op_token = self.bump();
            if is_amp && self.eat(&TokenKind::Mut) {
                op = UnaryOp::MutRef;
            }
            let operand = self.parse_unary()?;
            let span = join_span(op_token.span, operand.span);
            Some(PExpr {
                expr: Expr::Unary {
                    op,
                    expr: Box::new(operand.expr),
                    span,
                },
                span,
            })
        } else {
            self.parse_postfix()
        }
    }

    fn parse_postfix(&mut self) -> Option<PExpr> {
        let mut current = self.parse_primary()?;

        loop {
            if self.at(&TokenKind::LParen) {
                self.bump();
                let args = self.parse_arg_list();
                let end_span = if self.eat(&TokenKind::RParen) {
                    self.last_span
                } else {
                    self.error_here(
                        "期望 ')' 结束调用参数列表",
                        "expected ')' to close call argument list",
                    );
                    self.last_span
                };
                let span = join_span(current.span, end_span);
                let PExpr { expr: callee, .. } = current;
                current = PExpr {
                    expr: Expr::Call {
                        callee: Box::new(callee),
                        args,
                        span,
                    },
                    span,
                };
            } else if self.at(&TokenKind::Dot) {
                self.bump();
                match self.peek_kind().clone() {
                    TokenKind::Ident(name) => {
                        self.bump();
                        if self.at(&TokenKind::LParen) {
                            self.bump();
                            let args = self.parse_arg_list();
                            let end_span = if self.eat(&TokenKind::RParen) {
                                self.last_span
                            } else {
                                self.error_here(
                                    "期望 ')' 结束方法调用参数列表",
                                    "expected ')' to close method call argument list",
                                );
                                self.last_span
                            };
                            let span = join_span(current.span, end_span);
                            let PExpr { expr: receiver, .. } = current;
                            current = PExpr {
                                expr: Expr::MethodCall {
                                    receiver: Box::new(receiver),
                                    method: name,
                                    args,
                                    span,
                                },
                                span,
                            };
                        } else {
                            let span = join_span(current.span, self.last_span);
                            let PExpr { expr: base, .. } = current;
                            current = PExpr {
                                expr: Expr::Field {
                                    base: Box::new(base),
                                    field: name,
                                    span,
                                },
                                span,
                            };
                        }
                    }
                    TokenKind::IntLit(index) => {
                        self.bump();
                        if index < 0 {
                            self.error_at(
                                self.last_span,
                                "元组字段下标不能为负",
                                "tuple field index cannot be negative",
                            );
                        }
                        let span = join_span(current.span, self.last_span);
                        let PExpr { expr: base, .. } = current;
                        current = PExpr {
                            expr: Expr::TupleIndex {
                                base: Box::new(base),
                                index: index.max(0) as u32,
                                span,
                            },
                            span,
                        };
                    }
                    other => {
                        let span = self.peek().span;
                        self.error_at(
                            span,
                            format!("期望字段名或元组下标在 '.' 后，发现 {:?}", other),
                            "expected field name or tuple index after '.'",
                        );
                        self.bump();
                    }
                }
            } else if self.at(&TokenKind::Question) {
                let span = self.peek().span;
                self.bump();
                self.error_at(
                    span,
                    "`?` 运算符与 `结果` 泛型化需 Mx 支持（M2 不支持错误传播）",
                    "the `?` operator and generic `结果` require Mx support (error propagation is not supported in M2)",
                );
            } else {
                break;
            }
        }

        Some(current)
    }

    fn parse_primary(&mut self) -> Option<PExpr> {
        let token = self.peek().clone();
        let span = token.span;

        match token.kind {
            TokenKind::IntLit(value) => {
                self.bump();
                Some(PExpr {
                    expr: Expr::IntLit(value),
                    span,
                })
            }
            TokenKind::FloatLit(value) => {
                self.bump();
                Some(PExpr {
                    expr: Expr::FloatLit(value),
                    span,
                })
            }
            TokenKind::StringLit(value) => {
                self.bump();
                Some(PExpr {
                    expr: Expr::StringLit(value),
                    span,
                })
            }
            TokenKind::CharLit(value) => {
                self.bump();
                Some(PExpr {
                    expr: Expr::CharLit(value),
                    span,
                })
            }
            TokenKind::True => {
                self.bump();
                Some(PExpr {
                    expr: Expr::BoolLit(true),
                    span,
                })
            }
            TokenKind::False => {
                self.bump();
                Some(PExpr {
                    expr: Expr::BoolLit(false),
                    span,
                })
            }
            TokenKind::Null => {
                self.bump();
                Some(PExpr {
                    expr: Expr::Null,
                    span,
                })
            }
            TokenKind::SelfKw => {
                self.bump();
                Some(PExpr {
                    expr: Expr::Ident("self".to_string()),
                    span,
                })
            }
            TokenKind::Ident(name) => {
                self.bump();
                if self.at(&TokenKind::Bang) {
                    return self.parse_macro_call(name, span);
                }
                let mut type_args: Option<Vec<TypeExpr>> = None;
                // `名字<实参>::关联` / `名字<实参>(...)`（仅在尖括号后确为路径/调用时消歧）。
                if self.at(&TokenKind::Lt) && self.generic_angle_ahead() {
                    type_args = Some(self.parse_generic_args());
                }
                // 路径：名字::名字... 或 名字::<实参>::名字...
                if self.at(&TokenKind::ColonColon) {
                    let mut segments = vec![name];
                    let mut end_span = span;
                    while self.at(&TokenKind::ColonColon) {
                        end_span = self.last_span;
                        if matches!(self.peek_n(1).kind, TokenKind::Lt) {
                            self.bump(); // ::
                            type_args = Some(self.parse_generic_args());
                            end_span = self.last_span;
                            continue;
                        }
                        self.bump(); // ::
                        match self.peek_kind().clone() {
                            TokenKind::Ident(seg) => {
                                self.bump();
                                end_span = self.last_span;
                                segments.push(seg);
                            }
                            TokenKind::Null => {
                                self.bump();
                                end_span = self.last_span;
                                segments.push("空".to_string());
                            }
                            _ => {
                                self.error_here(
                                    "期望路径段（标识符）在 '::' 后",
                                    "expected path segment (identifier) after '::'",
                                );
                                break;
                            }
                        }
                    }
                    let pspan = join_span(span, end_span);
                    if let Some(type_args) = type_args {
                        if !self.no_struct_lit && self.at(&TokenKind::LBrace) && segments.len() == 1
                        {
                            return self.parse_struct_lit(segments[0].clone(), span);
                        }
                        return Some(PExpr {
                            expr: Expr::Generic {
                                segments,
                                type_args,
                                span: pspan,
                            },
                            span: pspan,
                        });
                    }
                    return Some(PExpr {
                        expr: Expr::Path {
                            segments,
                            span: pspan,
                        },
                        span: pspan,
                    });
                }
                if let Some(type_args) = type_args {
                    if !self.no_struct_lit && self.at(&TokenKind::LBrace) {
                        return self.parse_struct_lit(name, span);
                    }
                    let pspan = join_span(span, self.last_span);
                    return Some(PExpr {
                        expr: Expr::Generic {
                            segments: vec![name],
                            type_args,
                            span: pspan,
                        },
                        span: pspan,
                    });
                }
                // 结构体字面量：仅在允许的上下文（非 if/while/for/match 条件）解析。
                if !self.no_struct_lit && self.at(&TokenKind::LBrace) {
                    return self.parse_struct_lit(name, span);
                }
                Some(PExpr {
                    expr: Expr::Ident(name),
                    span,
                })
            }
            TokenKind::LParen => self.parse_paren_or_tuple(),
            TokenKind::LBrace => {
                let block = self.parse_block();
                let span = block.span;
                Some(PExpr {
                    expr: Expr::Block(block),
                    span,
                })
            }
            TokenKind::If => self.parse_if(),
            TokenKind::While => self.parse_while(),
            TokenKind::For => self.parse_for(),
            TokenKind::Match => self.parse_match(),
            TokenKind::Return => self.parse_return(),
            TokenKind::Break => self.parse_break(),
            TokenKind::Continue => {
                self.bump();
                Some(PExpr {
                    expr: Expr::Continue { span },
                    span,
                })
            }
            TokenKind::Func => {
                self.error_at(
                    span,
                    "闭包/嵌套函数表达式需 Mx 支持（M2 不支持闭包）",
                    "closure/nested function expressions require Mx support (closures are not supported in M2)",
                );
                self.bump();
                None
            }
            TokenKind::Pipe | TokenKind::PipePipe => {
                self.error_at(
                    span,
                    "闭包/匿名函数表达式需 Mx 支持（M2 不支持闭包）",
                    "closure/anonymous function expressions require Mx support (closures are not supported in M2)",
                );
                self.bump();
                None
            }
            other => {
                if let Some((zh, en)) = unsupported_keyword(&other) {
                    self.error_at(
                        span,
                        format!("Mx 支持：关键字 '{}' / '{}' 尚未实现", zh, en),
                        format!(
                            "requires Mx support: keyword '{}' / '{}' is not yet implemented (supported in Mx)",
                            zh, en
                        ),
                    );
                    self.bump();
                } else {
                    self.error_at(span, "期望表达式", "expected expression");
                }
                None
            }
        }
    }

    /// 判断当前位置的 `<...>` 是否构成泛型实参（其后紧跟 `::` 或 `(`）。
    fn generic_angle_ahead(&self) -> bool {
        if !self.at(&TokenKind::Lt) {
            return false;
        }
        let mut depth: i32 = 0;
        let mut index = self.pos;
        while index < self.tokens.len() {
            match &self.tokens[index].kind {
                TokenKind::Lt => depth += 1,
                TokenKind::Gt => {
                    depth -= 1;
                    if depth == 0 {
                        let next = self.tokens.get(index + 1).map(|t| &t.kind);
                        return matches!(next, Some(TokenKind::ColonColon | TokenKind::LParen));
                    }
                    if depth < 0 {
                        return false;
                    }
                }
                TokenKind::Shl => depth += 2,
                TokenKind::Shr => {
                    depth -= 2;
                    if depth <= 0 {
                        let next = self.tokens.get(index + 1).map(|t| &t.kind);
                        return depth == 0
                            && matches!(next, Some(TokenKind::ColonColon | TokenKind::LParen));
                    }
                }
                TokenKind::Comma
                | TokenKind::Colon
                | TokenKind::ColonColon
                | TokenKind::Plus
                | TokenKind::Amp
                | TokenKind::LParen
                | TokenKind::RParen
                | TokenKind::LBracket
                | TokenKind::RBracket
                | TokenKind::Mut
                | TokenKind::Ref
                | TokenKind::Null
                | TokenKind::SelfKw
                | TokenKind::Ident(_) => {}
                _ => return false,
            }
            index += 1;
        }
        false
    }

    fn parse_struct_lit(&mut self, name: String, start_span: Span) -> Option<PExpr> {
        self.bump(); // {
        let mut fields = Vec::new();
        loop {
            if self.at(&TokenKind::RBrace) {
                self.bump();
                break;
            }
            if self.at_eof() {
                break;
            }
            let fspan = self.peek().span;
            let fname = match self.peek_kind().clone() {
                TokenKind::Ident(n) => {
                    self.bump();
                    n
                }
                _ => {
                    self.error_here(
                        "期望字段名（标识符）在结构体字面量中",
                        "expected field name (identifier) in struct literal",
                    );
                    self.skip_struct_lit_field();
                    continue;
                }
            };
            let value = if self.eat(&TokenKind::Colon) {
                match self.parse_expr() {
                    Some(v) => v.expr,
                    None => {
                        self.skip_struct_lit_field();
                        continue;
                    }
                }
            } else {
                // 字段简写：`点 { 横, 纵 }` 等价于 `横: 横`。
                Expr::Ident(fname.clone())
            };
            fields.push(FieldInit {
                name: fname,
                value,
                span: join_span(fspan, self.last_span),
            });
            if !self.eat(&TokenKind::Comma) {
                if !self.eat(&TokenKind::RBrace) {
                    self.error_here(
                        "期望 ',' 或 '}' 分隔结构体字面量字段",
                        "expected ',' or '}' between struct literal fields",
                    );
                    self.skip_struct_lit_field();
                }
                break;
            }
        }
        // 上面的循环中若通过 `}` 退出，已消费；若因 EOF 退出，报错。
        let end_span = self.last_span;
        let span = join_span(start_span, end_span);
        Some(PExpr {
            expr: Expr::StructLit { name, fields, span },
            span,
        })
    }

    fn skip_struct_lit_field(&mut self) {
        while !self.at_eof()
            && !self.at(&TokenKind::Comma)
            && !self.at(&TokenKind::RBrace)
            && !self.at(&TokenKind::Semi)
        {
            self.bump();
        }
        if !self.eat(&TokenKind::Comma) {
            self.eat(&TokenKind::RBrace);
        }
    }

    /// 解析宏调用（当前位于 `!`，前面的标识符及其区间已取得）。
    fn parse_macro_call(&mut self, name: String, start_span: Span) -> Option<PExpr> {
        self.bump(); // !

        if !self.eat(&TokenKind::LParen) {
            self.error_here(
                "宏调用期望 '(' 在 '!' 后",
                "expected '(' after '!' in macro call",
            );
            return None;
        }

        let args = self.parse_arg_list();
        let end_span = if self.eat(&TokenKind::RParen) {
            self.last_span
        } else {
            self.error_here(
                "期望 ')' 结束宏调用参数列表",
                "expected ')' to close macro call argument list",
            );
            self.last_span
        };

        let span = join_span(start_span, end_span);
        Some(PExpr {
            expr: Expr::MacroCall { name, args, span },
            span,
        })
    }

    /// 解析括号表达式、单元组或元组表达式。
    fn parse_paren_or_tuple(&mut self) -> Option<PExpr> {
        let open = self.bump(); // (
        let start = open.span;

        if self.eat(&TokenKind::RParen) {
            let span = join_span(start, self.last_span);
            return Some(PExpr {
                expr: Expr::Tuple {
                    elems: Vec::new(),
                    span,
                },
                span,
            });
        }

        let saved = self.no_struct_lit;
        self.no_struct_lit = false;
        let first = self.parse_expr();
        self.no_struct_lit = saved;
        let Some(first) = first else {
            self.recover_paren();
            return None;
        };

        if self.eat(&TokenKind::Comma) {
            let mut elems = vec![first.expr];
            loop {
                if self.at(&TokenKind::RParen) || self.at_eof() {
                    break;
                }
                match self.parse_expr() {
                    Some(elem) => elems.push(elem.expr),
                    None => break,
                }
                if !self.eat(&TokenKind::Comma) {
                    break;
                }
            }
            let end = if self.eat(&TokenKind::RParen) {
                self.last_span
            } else {
                self.error_here(
                    "期望 ')' 结束元组表达式",
                    "expected ')' to close tuple expression",
                );
                self.last_span
            };
            let span = join_span(start, end);
            return Some(PExpr {
                expr: Expr::Tuple { elems, span },
                span,
            });
        }

        let end = if self.eat(&TokenKind::RParen) {
            self.last_span
        } else {
            self.error_here(
                "期望 ')' 闭合括号表达式",
                "expected ')' to close parenthesized expression",
            );
            self.last_span
        };

        let span = join_span(start, end);
        Some(PExpr {
            expr: Expr::Paren {
                inner: Box::new(first.expr),
                span,
            },
            span,
        })
    }

    fn recover_paren(&mut self) {
        while !self.at_eof()
            && !self.at(&TokenKind::RParen)
            && !self.at(&TokenKind::Semi)
            && !self.at(&TokenKind::RBrace)
        {
            self.bump();
        }
        if self.at(&TokenKind::RParen) {
            self.bump();
        }
    }

    fn parse_arg_list(&mut self) -> Vec<Expr> {
        let mut args = Vec::new();
        let saved = self.no_struct_lit;
        self.no_struct_lit = false;

        loop {
            if self.at(&TokenKind::RParen)
                || self.at(&TokenKind::Semi)
                || self.at(&TokenKind::RBrace)
                || self.at_eof()
            {
                break;
            }

            // 宏命名实参：`名字 = 表达式`。
            if matches!(self.peek_kind(), TokenKind::Ident(_))
                && matches!(self.peek_n(1).kind, TokenKind::Eq)
            {
                let name_span = self.peek().span;
                let name = match self.bump().kind {
                    TokenKind::Ident(name) => name,
                    _ => unreachable!(),
                };
                self.bump(); // =
                match self.parse_expr() {
                    Some(value) => {
                        let span = join_span(name_span, value.span);
                        args.push(Expr::NamedArg {
                            name,
                            value: Box::new(value.expr),
                            span,
                        });
                    }
                    None => {
                        self.recover_args();
                    }
                }
                if self.eat(&TokenKind::Comma) {
                    continue;
                }
                if self.at(&TokenKind::RParen)
                    || self.at(&TokenKind::Semi)
                    || self.at(&TokenKind::RBrace)
                    || self.at_eof()
                {
                    break;
                }
                self.error_here(
                    "期望 ',' 或 ')' 分隔调用参数",
                    "expected ',' or ')' between call arguments",
                );
                self.recover_args();
                if self.eat(&TokenKind::Comma) {
                    continue;
                }
                break;
            }

            match self.parse_expr() {
                Some(arg) => {
                    args.push(arg.expr);
                    if self.eat(&TokenKind::Comma) {
                        continue;
                    }
                    if self.at(&TokenKind::RParen)
                        || self.at(&TokenKind::Semi)
                        || self.at(&TokenKind::RBrace)
                        || self.at_eof()
                    {
                        break;
                    }
                    self.error_here(
                        "期望 ',' 或 ')' 分隔调用参数",
                        "expected ',' or ')' between call arguments",
                    );
                    self.recover_args();
                    if self.eat(&TokenKind::Comma) {
                        continue;
                    }
                    break;
                }
                None => {
                    self.recover_args();
                    if self.eat(&TokenKind::Comma) {
                        continue;
                    }
                    break;
                }
            }
        }
        self.no_struct_lit = saved;
        args
    }

    fn recover_args(&mut self) {
        while !self.at_eof()
            && !self.at(&TokenKind::Comma)
            && !self.at(&TokenKind::RParen)
            && !self.at(&TokenKind::Semi)
            && !self.at(&TokenKind::RBrace)
        {
            self.bump();
        }
    }

    // ------------------------------------------------------------------
    // 控制流表达式
    // ------------------------------------------------------------------

    fn parse_if(&mut self) -> Option<PExpr> {
        let kw = self.bump(); // 如果 / if
        let start = kw.span;

        let cond = self.parse_expr_no_struct()?;

        if !self.at(&TokenKind::LBrace) {
            self.error_here(
                "期望 '{' 开始 '如果'/'if' 分支块",
                "expected '{' to start the '如果'/'if' branch block",
            );
            return None;
        }
        let then_block = self.parse_block();
        let mut end_span = then_block.span;
        let mut else_branch = None;

        if self.eat(&TokenKind::Else) {
            let else_span = self.last_span;
            let next_kind = self.peek_kind().clone();
            if matches!(next_kind, TokenKind::If | TokenKind::LBrace) {
                match self.parse_expr() {
                    Some(branch) => {
                        end_span = branch.span;
                        else_branch = Some(Box::new(branch.expr));
                    }
                    None => {
                        end_span = else_span;
                    }
                }
            } else {
                self.error_here(
                    "期望 '如果'/'if' 或 '{' 在 '否则'/'else' 后",
                    "expected '如果'/'if' or '{' after '否则'/'else'",
                );
                end_span = else_span;
            }
        }

        let span = join_span(start, end_span);
        Some(PExpr {
            expr: Expr::If {
                cond: Box::new(cond.expr),
                then_block,
                else_branch,
                span,
            },
            span,
        })
    }

    fn parse_while(&mut self) -> Option<PExpr> {
        let kw = self.bump(); // 当 / while
        let start = kw.span;

        let cond = self.parse_expr_no_struct()?;

        if !self.at(&TokenKind::LBrace) {
            self.error_here(
                "期望 '{' 开始 '当'/'while' 循环体",
                "expected '{' to start the '当'/'while' loop body",
            );
            return None;
        }

        let body = self.parse_block();
        let span = join_span(start, body.span);
        Some(PExpr {
            expr: Expr::While {
                cond: Box::new(cond.expr),
                body,
                span,
            },
            span,
        })
    }

    fn parse_for(&mut self) -> Option<PExpr> {
        let kw = self.bump(); // 对于 / for
        let start = kw.span;

        let var = match self.peek_kind().clone() {
            TokenKind::Ident(name) => {
                self.bump();
                name
            }
            _ => {
                self.error_here(
                    "期望循环变量名（标识符）在 '对于'/'for' 后",
                    "expected loop variable name (identifier) after '对于'/'for'",
                );
                return None;
            }
        };

        if !self.eat(&TokenKind::In) {
            self.error_here(
                "期望 '在'/'in' 在 '对于'/'for' 循环变量后",
                "expected '在'/'in' after the '对于'/'for' loop variable",
            );
            return None;
        }

        let iter = self.parse_expr_no_struct()?;

        if !self.at(&TokenKind::LBrace) {
            self.error_here(
                "期望 '{' 开始 '对于'/'for' 循环体",
                "expected '{' to start the '对于'/'for' loop body",
            );
            return None;
        }

        let body = self.parse_block();
        let span = join_span(start, body.span);
        Some(PExpr {
            expr: Expr::For {
                var,
                iter: Box::new(iter.expr),
                body,
                span,
            },
            span,
        })
    }

    fn parse_return(&mut self) -> Option<PExpr> {
        let kw = self.bump();
        let start = kw.span;

        let (value, end_span) = if can_start_expr(self.peek_kind()) {
            let value = self.parse_expr()?;
            let end = value.span;
            (Some(Box::new(value.expr)), end)
        } else {
            (None, start)
        };

        let span = join_span(start, end_span);
        Some(PExpr {
            expr: Expr::Return { value, span },
            span,
        })
    }

    fn parse_break(&mut self) -> Option<PExpr> {
        let kw = self.bump();
        let start = kw.span;

        let (value, end_span) = if can_start_expr(self.peek_kind()) {
            let value = self.parse_expr()?;
            let end = value.span;
            (Some(Box::new(value.expr)), end)
        } else {
            (None, start)
        };

        let span = join_span(start, end_span);
        Some(PExpr {
            expr: Expr::Break { value, span },
            span,
        })
    }

    // ------------------------------------------------------------------
    // 匹配与模式
    // ------------------------------------------------------------------

    fn parse_match(&mut self) -> Option<PExpr> {
        let kw = self.bump(); // 匹配
        let start = kw.span;
        let scrutinee = self.parse_expr_no_struct()?;
        if !self.eat(&TokenKind::LBrace) {
            self.error_here(
                "期望 '{' 开始 匹配 分支",
                "expected '{' to start match arms",
            );
            return None;
        }
        let mut arms = Vec::new();
        loop {
            if self.eat(&TokenKind::RBrace) || self.at_eof() {
                break;
            }
            if self.eat(&TokenKind::Comma) {
                continue;
            }
            let arm_start = self.peek().span;
            let Some(pattern) = self.parse_pattern() else {
                self.recover_match_arm();
                continue;
            };
            if !self.eat(&TokenKind::FatArrow) {
                self.error_here(
                    "期望 '=>' 在匹配模式后",
                    "expected '=>' after match pattern",
                );
                self.recover_match_arm();
                continue;
            }
            let Some(body) = self.parse_expr() else {
                self.recover_match_arm();
                continue;
            };
            let body_is_block = matches!(body.expr, Expr::Block(_));
            let arm_span = join_span(arm_start, body.span);
            arms.push(MatchArm {
                pattern,
                body: body.expr,
                span: arm_span,
            });
            if self.eat(&TokenKind::Comma) {
                continue;
            }
            if self.at(&TokenKind::RBrace) {
                self.bump();
                break;
            }
            if self.at_eof() {
                break;
            }
            if body_is_block {
                continue;
            }
            self.error_here(
                "期望 ',' 或 '}' 分隔 匹配 分支",
                "expected ',' or '}' between match arms",
            );
            self.recover_match_arm();
        }
        let span = join_span(start, self.last_span);
        Some(PExpr {
            expr: Expr::Match {
                scrutinee: Box::new(scrutinee.expr),
                arms,
                span,
            },
            span,
        })
    }

    fn recover_match_arm(&mut self) {
        while !self.at_eof()
            && !self.at(&TokenKind::Comma)
            && !self.at(&TokenKind::RBrace)
            && !self.at(&TokenKind::FatArrow)
        {
            self.bump();
        }
        if self.eat(&TokenKind::FatArrow) {
            let _ = self.parse_expr();
        }
        self.eat(&TokenKind::Comma);
    }

    fn parse_pattern(&mut self) -> Option<Pattern> {
        let start = self.peek().span;
        let first = self.parse_pattern_no_or()?;
        if self.at(&TokenKind::Pipe) {
            let mut alts = vec![first];
            while self.eat(&TokenKind::Pipe) {
                alts.push(self.parse_pattern_no_or()?);
            }
            let span = join_span(start, self.last_span);
            Some(Pattern::Or(alts, span))
        } else {
            Some(first)
        }
    }

    fn parse_pattern_no_or(&mut self) -> Option<Pattern> {
        let token = self.peek().clone();
        let span = token.span;
        match token.kind {
            TokenKind::IntLit(value) => {
                self.bump();
                Some(Pattern::Literal(LiteralPattern::Int(value)))
            }
            TokenKind::FloatLit(value) => {
                self.bump();
                Some(Pattern::Literal(LiteralPattern::Float(value)))
            }
            TokenKind::StringLit(value) => {
                self.bump();
                Some(Pattern::Literal(LiteralPattern::String(value)))
            }
            TokenKind::CharLit(value) => {
                self.bump();
                Some(Pattern::Literal(LiteralPattern::Char(value)))
            }
            TokenKind::True => {
                self.bump();
                Some(Pattern::Literal(LiteralPattern::Bool(true)))
            }
            TokenKind::False => {
                self.bump();
                Some(Pattern::Literal(LiteralPattern::Bool(false)))
            }
            TokenKind::Null => {
                self.bump();
                Some(Pattern::Literal(LiteralPattern::Null))
            }
            TokenKind::Minus => {
                self.bump();
                match self.peek_kind().clone() {
                    TokenKind::IntLit(value) => {
                        self.bump();
                        Some(Pattern::Literal(LiteralPattern::Int(value.wrapping_neg())))
                    }
                    TokenKind::FloatLit(value) => {
                        self.bump();
                        Some(Pattern::Literal(LiteralPattern::Float(-value)))
                    }
                    _ => {
                        self.error_here(
                            "期望整数字面量或浮点字面量在模式中的 '-' 后",
                            "expected integer or float literal after '-' in pattern",
                        );
                        None
                    }
                }
            }
            TokenKind::Amp => {
                self.bump();
                let mutable = self.eat(&TokenKind::Mut);
                let inner = self.parse_pattern_no_or()?;
                let span = join_span(span, self.last_span);
                Some(Pattern::Ref {
                    inner: Box::new(inner),
                    mutable,
                    span,
                })
            }
            TokenKind::LParen => {
                self.bump();
                let mut elems = Vec::new();
                if self.eat(&TokenKind::RParen) {
                    let span = join_span(span, self.last_span);
                    return Some(Pattern::Tuple(elems, span));
                }
                loop {
                    elems.push(self.parse_pattern()?);
                    if !self.eat(&TokenKind::Comma) {
                        break;
                    }
                    if self.at(&TokenKind::RParen) {
                        break;
                    }
                }
                if !self.eat(&TokenKind::RParen) {
                    self.error_here(
                        "期望 ')' 结束元组模式",
                        "expected ')' to close tuple pattern",
                    );
                }
                let span = join_span(span, self.last_span);
                Some(Pattern::Tuple(elems, span))
            }
            TokenKind::Ident(name) => {
                self.bump();
                if name == "_" && !self.at(&TokenKind::ColonColon) {
                    return Some(Pattern::Wild);
                }
                if self.at(&TokenKind::ColonColon) {
                    let mut segments = vec![name];
                    while self.eat(&TokenKind::ColonColon) {
                        match self.peek_kind().clone() {
                            TokenKind::Ident(seg) => {
                                self.bump();
                                segments.push(seg);
                            }
                            _ => {
                                self.error_here(
                                    "期望路径段（标识符）在 '::' 后",
                                    "expected path segment (identifier) after '::'",
                                );
                                break;
                            }
                        }
                    }
                    let fields = if self.eat(&TokenKind::LParen) {
                        let mut pats = Vec::new();
                        if !self.at(&TokenKind::RParen) {
                            loop {
                                pats.push(self.parse_pattern()?);
                                if !self.eat(&TokenKind::Comma) || self.at(&TokenKind::RParen) {
                                    break;
                                }
                            }
                        }
                        if !self.eat(&TokenKind::RParen) {
                            self.error_here(
                                "期望 ')' 结束变体模式载荷",
                                "expected ')' to close variant pattern payload",
                            );
                        }
                        PatternFields::Tuple(pats)
                    } else if self.eat(&TokenKind::LBrace) {
                        let named = self.parse_pattern_fields()?;
                        PatternFields::Struct(named)
                    } else {
                        PatternFields::Unit
                    };
                    let pspan = join_span(span, self.last_span);
                    Some(Pattern::Variant {
                        segments,
                        fields,
                        span: pspan,
                    })
                } else if self.at(&TokenKind::LBrace) {
                    self.bump();
                    let fields = self.parse_pattern_fields()?;
                    let pspan = join_span(span, self.last_span);
                    Some(Pattern::Struct {
                        name,
                        fields,
                        span: pspan,
                    })
                } else {
                    Some(Pattern::Ident(name))
                }
            }
            other => {
                if let Some((zh, en)) = unsupported_keyword(&other) {
                    self.error_at(
                        span,
                        format!("Mx 支持：模式中的关键字 '{}' / '{}' 尚未实现", zh, en),
                        format!(
                            "requires Mx support: keyword '{}' / '{}' in pattern is not yet implemented (supported in Mx)",
                            zh, en
                        ),
                    );
                    self.bump();
                } else {
                    self.error_at(span, "期望模式", "expected pattern");
                }
                None
            }
        }
    }

    fn parse_pattern_fields(&mut self) -> Option<Vec<(String, Pattern)>> {
        let mut fields = Vec::new();
        loop {
            if self.eat(&TokenKind::RBrace) || self.at_eof() {
                break;
            }
            let fname = match self.peek_kind().clone() {
                TokenKind::Ident(name) => {
                    self.bump();
                    name
                }
                _ => {
                    self.error_here(
                        "期望字段名（标识符）在结构模式中",
                        "expected field name (identifier) in struct pattern",
                    );
                    self.skip_pattern_fields_recover();
                    break;
                }
            };
            let pat = if self.eat(&TokenKind::Colon) {
                self.parse_pattern()?
            } else {
                // 字段简写：`点 { 横, 纵 }` 等价于 `横: 横, 纵: 纵`
                Pattern::Ident(fname.clone())
            };
            fields.push((fname, pat));
            if !self.eat(&TokenKind::Comma) {
                if !self.eat(&TokenKind::RBrace) {
                    self.error_here(
                        "期望 ',' 或 '}' 分隔结构模式字段",
                        "expected ',' or '}' between struct pattern fields",
                    );
                    self.skip_pattern_fields_recover();
                }
                break;
            }
        }
        Some(fields)
    }

    fn skip_pattern_fields_recover(&mut self) {
        while !self.at_eof()
            && !self.at(&TokenKind::Comma)
            && !self.at(&TokenKind::RBrace)
            && !self.at(&TokenKind::FatArrow)
        {
            self.bump();
        }
        if !self.eat(&TokenKind::Comma) {
            self.eat(&TokenKind::RBrace);
        }
    }

    // ------------------------------------------------------------------
    // 错误恢复辅助
    // ------------------------------------------------------------------

    fn can_start_stmt(&self) -> bool {
        matches!(
            self.peek_kind(),
            TokenKind::Let | TokenKind::Const | TokenKind::Mut
        ) || can_start_expr(self.peek_kind())
    }

    fn at_any(&self, stops: &[TokenKind]) -> bool {
        stops.iter().any(|stop| self.at(stop))
    }

    fn recover_top_level(&mut self) {
        let mut depth = 0usize;
        while !self.at_eof() {
            match self.peek_kind() {
                TokenKind::LBrace => {
                    depth += 1;
                    self.bump();
                }
                TokenKind::RBrace => {
                    if depth == 0 {
                        break;
                    }
                    depth -= 1;
                    self.bump();
                    if depth == 0 {
                        // 结束一个顶层项后停下，避免吞掉后续合法项。
                        break;
                    }
                }
                TokenKind::Func | TokenKind::Struct | TokenKind::Enum | TokenKind::Impl
                    if depth == 0 =>
                {
                    break;
                }
                TokenKind::Semi if depth == 0 => {
                    self.bump();
                    break;
                }
                _ => {
                    self.bump();
                }
            }
        }
    }

    fn recover_in_list(&mut self, stops: &[TokenKind]) {
        while !self.at_eof()
            && !self.at_any(stops)
            && !self.at(&TokenKind::Comma)
            && !self.at(&TokenKind::RBrace)
        {
            self.bump();
        }
    }

    fn sync_statement(&mut self) {
        let mut brace_depth: usize = 0;
        while !self.at_eof() {
            let kind = self.peek_kind().clone();
            match kind {
                TokenKind::LBrace => {
                    brace_depth += 1;
                    self.bump();
                }
                TokenKind::RBrace => {
                    if brace_depth == 0 {
                        break;
                    }
                    brace_depth -= 1;
                    self.bump();
                }
                TokenKind::Semi if brace_depth == 0 => {
                    self.bump();
                    break;
                }
                _ => {
                    self.bump();
                }
            }
        }
    }
}

// ----------------------------------------------------------------------
// 自由辅助函数
// ----------------------------------------------------------------------

fn join_span(start: Span, end: Span) -> Span {
    Span::new(
        start.file_id,
        start.start,
        end.end,
        start.start_line,
        start.start_col,
        end.end_line,
        end.end_col,
    )
}

fn assignment_op(kind: &TokenKind) -> Option<AssignOp> {
    Some(match kind {
        TokenKind::Eq => AssignOp::Assign,
        TokenKind::PlusEq => AssignOp::Add,
        TokenKind::MinusEq => AssignOp::Sub,
        TokenKind::StarEq => AssignOp::Mul,
        TokenKind::SlashEq => AssignOp::Div,
        TokenKind::PercentEq => AssignOp::Rem,
        _ => return None,
    })
}

fn binary_op(kind: &TokenKind) -> Option<(BinaryOp, u8)> {
    Some(match kind {
        TokenKind::Or | TokenKind::PipePipe => (BinaryOp::Or, 1),
        TokenKind::And | TokenKind::AmpAmp => (BinaryOp::And, 2),
        TokenKind::EqEq => (BinaryOp::Eq, 3),
        TokenKind::Ne => (BinaryOp::Ne, 3),
        TokenKind::Lt => (BinaryOp::Lt, 3),
        TokenKind::Gt => (BinaryOp::Gt, 3),
        TokenKind::Le => (BinaryOp::Le, 3),
        TokenKind::Ge => (BinaryOp::Ge, 3),
        TokenKind::Pipe => (BinaryOp::BitOr, 4),
        TokenKind::Caret => (BinaryOp::BitXor, 5),
        TokenKind::Amp => (BinaryOp::BitAnd, 6),
        TokenKind::Shl => (BinaryOp::Shl, 7),
        TokenKind::Shr => (BinaryOp::Shr, 7),
        TokenKind::ShlPercent => (BinaryOp::ShlPercent, 7),
        TokenKind::Plus => (BinaryOp::Add, 8),
        TokenKind::Minus => (BinaryOp::Sub, 8),
        TokenKind::PlusPercent => (BinaryOp::AddPercent, 8),
        TokenKind::PlusPipe => (BinaryOp::AddPipe, 8),
        TokenKind::MinusPercent => (BinaryOp::SubPercent, 8),
        TokenKind::MinusPipe => (BinaryOp::SubPipe, 8),
        TokenKind::Star => (BinaryOp::Mul, 9),
        TokenKind::Slash => (BinaryOp::Div, 9),
        TokenKind::Percent => (BinaryOp::Rem, 9),
        TokenKind::StarPercent => (BinaryOp::MulPercent, 9),
        TokenKind::StarPipe => (BinaryOp::MulPipe, 9),
        _ => return None,
    })
}

fn can_start_expr(kind: &TokenKind) -> bool {
    match kind {
        TokenKind::IntLit(_)
        | TokenKind::FloatLit(_)
        | TokenKind::StringLit(_)
        | TokenKind::CharLit(_)
        | TokenKind::Ident(_)
        | TokenKind::True
        | TokenKind::False
        | TokenKind::Null
        | TokenKind::LParen
        | TokenKind::LBrace
        | TokenKind::Minus
        | TokenKind::Not
        | TokenKind::Amp
        | TokenKind::Star
        | TokenKind::If
        | TokenKind::While
        | TokenKind::For
        | TokenKind::Match
        | TokenKind::Return
        | TokenKind::Break
        | TokenKind::Continue
        | TokenKind::Func
        | TokenKind::Pipe
        | TokenKind::PipePipe => true,
        other => unsupported_keyword(other).is_some(),
    }
}

/// 中英文关键字词表（条件谓词与属性名可用关键字标识符）。
fn keyword_word(kind: &TokenKind) -> Option<(&'static str, &'static str)> {
    Some(match kind {
        TokenKind::And => ("并且", "and"),
        TokenKind::Or => ("或者", "or"),
        TokenKind::Not => ("非", "not"),
        TokenKind::True => ("真", "true"),
        TokenKind::False => ("假", "false"),
        TokenKind::Null => ("空", "null"),
        TokenKind::Ref => ("引用", "ref"),
        TokenKind::Mut => ("可变", "mut"),
        TokenKind::PanicHandler => ("恐慌处理器", "panic_handler"),
        _ => return None,
    })
}

/// M2 尚未支持的关键字（用于清晰报错）。
fn unsupported_keyword(kind: &TokenKind) -> Option<(&'static str, &'static str)> {
    Some(match kind {
        TokenKind::Trait => ("接口", "trait"),
        TokenKind::Unsafe => ("不安全", "unsafe"),
        TokenKind::Move => ("移动", "move"),
        TokenKind::Macro => ("宏", "macro"),
        TokenKind::PanicHandler => ("恐慌处理器", "panic_handler"),
        TokenKind::Type => ("类型", "type"),
        TokenKind::Extern => ("外部", "extern"),
        _ => return None,
    })
}
