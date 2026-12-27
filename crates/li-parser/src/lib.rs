//! 语法分析器：递归下降 + 普拉特表达式解析，产出 AST。

use li_ast::*;
use li_lexer::{Tok, Token};

#[derive(Debug, Clone)]
pub struct ParseError {
    pub line: u32,
    pub col: u32,
    pub msg: String,
}

impl std::fmt::Display for ParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "语法错误 {}:{}: {}", self.line, self.col, self.msg)
    }
}

pub struct Parser {
    toks: Vec<Token>,
    pos: usize,
    /// 为 true 时允许 `Name { ... }` 结构体字面量（在 if/while 条件中关闭，避免与块冲突）
    allow_struct_lit: bool,
}

impl Parser {
    pub fn new(toks: Vec<Token>) -> Parser {
        Parser { toks, pos: 0, allow_struct_lit: true }
    }

    fn cur(&self) -> &Token {
        &self.toks[self.pos.min(self.toks.len() - 1)]
    }

    fn peek(&self, off: usize) -> &Tok {
        let idx = (self.pos + off).min(self.toks.len() - 1);
        &self.toks[idx].tok
    }

    fn bump(&mut self) -> Token {
        let t = self.cur().clone();
        if self.pos < self.toks.len() - 1 {
            self.pos += 1;
        }
        t
    }

    fn err<T>(&self, msg: impl Into<String>) -> Result<T, ParseError> {
        let t = self.cur();
        Err(ParseError { line: t.line, col: t.col, msg: msg.into() })
    }

    fn expect(&mut self, want: Tok, what: &str) -> Result<Token, ParseError> {
        if self.cur().tok == want {
            Ok(self.bump())
        } else {
            self.err(format!("期望 {}，实际遇到 {:?}", what, self.cur().tok))
        }
    }

    fn expect_ident(&mut self) -> Result<(String, u32), ParseError> {
        let t = self.cur().clone();
        match t.tok {
            Tok::Ident(s) => {
                self.bump();
                Ok((s, t.line))
            }
            _ => Err(ParseError {
                line: t.line,
                col: t.col,
                msg: format!("期望标识符，实际遇到 {:?}", t.tok),
            }),
        }
    }

    fn eat(&mut self, t: &Tok) -> bool {
        if &self.cur().tok == t {
            self.bump();
            true
        } else {
            false
        }
    }

    /// 解析整个源文件
    pub fn parse_program(&mut self) -> Result<Program, ParseError> {
        let mut items = Vec::new();
        while self.cur().tok != Tok::Eof {
            let attrs = self.parse_attrs()?;
            let mut is_pub = false;
            if self.cur().tok == Tok::Pub {
                self.bump();
                is_pub = true;
            }
            let mut is_unsafe = false;
            if self.cur().tok == Tok::Unsafe && self.peek(1) == &Tok::Fn {
                self.bump();
                is_unsafe = true;
            }
            let item = match self.cur().tok.clone() {
                Tok::Fn => Item::Fn(self.parse_fn(attrs, is_pub, is_unsafe)?),
                Tok::Struct => {
                    if !attrs.is_empty() {
                        return self.err("结构体不支持属性");
                    }
                    Item::Struct(self.parse_struct(is_pub)?)
                }
                Tok::Use => {
                    if is_pub {
                        return self.err("use 声明不支持 pub");
                    }
                    Item::Use(self.parse_use()?)
                }
                Tok::Mod => {
                    if is_pub {
                        return self.err("mod 声明不支持 pub");
                    }
                    Item::Mod(self.parse_mod()?)
                }
                Tok::Const => {
                    if !attrs.is_empty() {
                        return self.err("常量声明不支持属性");
                    }
                    if is_unsafe {
                        return self.err("常量声明不支持 unsafe");
                    }
                    Item::Const(self.parse_const(is_pub)?)
                }
                Tok::Enum => {
                    if !attrs.is_empty() {
                        return self.err("枚举声明不支持属性");
                    }
                    if is_unsafe {
                        return self.err("枚举声明不支持 unsafe");
                    }
                    Item::Enum(self.parse_enum(is_pub)?)
                }
                Tok::Impl => {
                    if !attrs.is_empty() {
                        return self.err("impl 块不支持属性");
                    }
                    if is_pub {
                        return self.err("impl 块不支持 pub");
                    }
                    if is_unsafe {
                        return self.err("impl 块不支持 unsafe");
                    }
                    Item::Impl(self.parse_impl()?)
                }
                other => {
                    return self.err(format!("顶层只允许 fn/struct/enum/impl/use/mod/const，实际遇到 {:?}", other))
                }
            };
            items.push(item);
        }
        Ok(Program { items })
    }

    fn parse_attrs(&mut self) -> Result<Vec<Attr>, ParseError> {
        let mut attrs = Vec::new();
        while self.cur().tok == Tok::Hash {
            self.bump();
            self.expect(Tok::LBracket, "`[`")?;
            let (name, _) = self.expect_ident()?;
            let mut args = Vec::new();
            if self.eat(&Tok::LParen) {
                while self.cur().tok != Tok::RParen {
                    let (k, _) = self.expect_ident()?;
                    self.expect(Tok::Eq, "`=`")?;
                    let v = match self.bump().tok {
                        Tok::Str(s) => s,
                        Tok::Ident(s) => s,
                        other => return self.err(format!("属性参数期望字符串，实际 {:?}", other)),
                    };
                    args.push((k, v));
                    if !self.eat(&Tok::Comma) {
                        break;
                    }
                }
                self.expect(Tok::RParen, "`)`")?;
            }
            self.expect(Tok::RBracket, "`]`")?;
            attrs.push(Attr { name, args });
        }
        Ok(attrs)
    }

    fn parse_fn(&mut self, attrs: Vec<Attr>, is_pub: bool, is_unsafe: bool) -> Result<FnDecl, ParseError> {
        let kw = self.expect(Tok::Fn, "`fn`")?;
        let (name, _) = self.expect_ident()?;
        self.expect(Tok::LParen, "`(`")?;
        // 方法接收者：self / &self / &mut self（M2 最小子集）
        let mut self_kind: Option<SelfKind> = None;
        let cur_is_self = matches!(&self.cur().tok, Tok::Ident(s) if s == "self");
        let next_is_self = matches!(self.peek(1), Tok::Ident(s) if s == "self");
        if self.cur().tok == Tok::Amp && self.peek(1) == &Tok::Mut && matches!(self.peek(2), Tok::Ident(s) if s == "self") {
            self.bump();
            self.bump();
            self.bump();
            self_kind = Some(SelfKind::RefMut);
            self.eat(&Tok::Comma);
        } else if self.cur().tok == Tok::Amp && next_is_self {
            self.bump();
            self.bump();
            self_kind = Some(SelfKind::Ref);
            self.eat(&Tok::Comma);
        } else if cur_is_self && matches!(self.peek(1), Tok::Comma | Tok::RParen) {
            self.bump();
            self_kind = Some(SelfKind::Value);
            self.eat(&Tok::Comma);
        }
        let mut params = Vec::new();
        while self.cur().tok != Tok::RParen {
            if matches!(&self.cur().tok, Tok::Ident(s) if s == "self") {
                return self.err("self 参数只能写作 self、&self 或 &mut self，且必须位于参数表首位");
            }
            let (pname, _) = self.expect_ident()?;
            self.expect(Tok::Colon, "`:`")?;
            let ty = self.parse_type()?;
            params.push(Param { name: pname, ty });
            if !self.eat(&Tok::Comma) {
                break;
            }
        }
        self.expect(Tok::RParen, "`)`")?;
        let ret = if self.eat(&Tok::Arrow) { Some(self.parse_type()?) } else { None };
        let old = self.allow_struct_lit;
        self.allow_struct_lit = true;
        let body = self.parse_block()?;
        self.allow_struct_lit = old;
        Ok(FnDecl { name, self_kind, params, ret, body, attrs, is_pub, is_unsafe, line: kw.line })
    }

    /// 解析常量项：`const 名称 [: 类型] = 表达式;`（M2）
    fn parse_const(&mut self, is_pub: bool) -> Result<ConstDecl, ParseError> {
        let kw = self.expect(Tok::Const, "`const`")?;
        let (name, _) = self.expect_ident()?;
        let ty = if self.eat(&Tok::Colon) { Some(self.parse_type()?) } else { None };
        self.expect(Tok::Eq, "`=`")?;
        let old = self.allow_struct_lit;
        self.allow_struct_lit = false;
        let expr = self.parse_expr(0)?;
        self.allow_struct_lit = old;
        self.eat(&Tok::Semi);
        Ok(ConstDecl { name, ty, expr, is_pub, line: kw.line })
    }

    /// 解析枚举项：`enum 名称 { 变体, 变体(负载类型, ...), ... }`（M2）
    fn parse_enum(&mut self, is_pub: bool) -> Result<EnumDecl, ParseError> {
        let kw = self.expect(Tok::Enum, "`enum`")?;
        let (name, _) = self.expect_ident()?;
        self.expect(Tok::LBrace, "`{`")?;
        let mut variants = Vec::new();
        while self.cur().tok != Tok::RBrace {
            let (vname, vline) = self.expect_ident()?;
            let mut payload = Vec::new();
            if self.eat(&Tok::LParen) {
                while self.cur().tok != Tok::RParen {
                    payload.push(self.parse_type()?);
                    if !self.eat(&Tok::Comma) {
                        break;
                    }
                }
                self.expect(Tok::RParen, "`)`")?;
            }
            variants.push(EnumVariant { name: vname, payload, line: vline });
            if !self.eat(&Tok::Comma) {
                break;
            }
        }
        self.expect(Tok::RBrace, "`}`")?;
        Ok(EnumDecl { name, variants, is_pub, line: kw.line })
    }

    /// 解析 `impl 类型 { fn 方法(&self, ...) ... fn 关联函数(...) ... }`（M2）
    fn parse_impl(&mut self) -> Result<ImplDecl, ParseError> {
        let kw = self.expect(Tok::Impl, "`impl`")?;
        let mut target = vec![self.expect_ident()?.0];
        while self.eat(&Tok::ColonColon) {
            target.push(self.expect_ident()?.0);
        }
        self.expect(Tok::LBrace, "`{`")?;
        let mut fns = Vec::new();
        while self.cur().tok != Tok::RBrace {
            if self.cur().tok == Tok::Eof {
                return self.err("impl 块未闭合，缺少 `}`");
            }
            let attrs = self.parse_attrs()?;
            let mut is_pub = false;
            if self.eat(&Tok::Pub) {
                is_pub = true;
            }
            let mut is_unsafe = false;
            if self.cur().tok == Tok::Unsafe && self.peek(1) == &Tok::Fn {
                self.bump();
                is_unsafe = true;
            }
            if self.cur().tok != Tok::Fn {
                return self.err(format!("impl 块内只允许定义方法或关联函数（fn），实际遇到 {:?}", self.cur().tok));
            }
            fns.push(self.parse_fn(attrs, is_pub, is_unsafe)?);
        }
        self.expect(Tok::RBrace, "`}`")?;
        Ok(ImplDecl { target, fns, line: kw.line })
    }

    fn parse_struct(&mut self, is_pub: bool) -> Result<StructDecl, ParseError> {
        let kw = self.expect(Tok::Struct, "`struct`")?;
        let (name, _) = self.expect_ident()?;
        self.expect(Tok::LBrace, "`{`")?;
        let mut fields = Vec::new();
        while self.cur().tok != Tok::RBrace {
            let (fname, _) = self.expect_ident()?;
            self.expect(Tok::Colon, "`:`")?;
            let ty = self.parse_type()?;
            fields.push((fname, ty));
            if !self.eat(&Tok::Comma) {
                break;
            }
        }
        self.expect(Tok::RBrace, "`}`")?;
        Ok(StructDecl { name, fields, is_pub, line: kw.line })
    }

    fn parse_use(&mut self) -> Result<UseDecl, ParseError> {
        let kw = self.expect(Tok::Use, "`use`")?;
        let mut path = vec![self.expect_ident()?.0];
        while self.eat(&Tok::ColonColon) {
            path.push(self.expect_ident()?.0);
        }
        self.expect(Tok::Semi, "`;`")?;
        Ok(UseDecl { path, line: kw.line })
    }

    fn parse_mod(&mut self) -> Result<ModDecl, ParseError> {
        let kw = self.expect(Tok::Mod, "`mod`")?;
        let (name, _) = self.expect_ident()?;
        self.expect(Tok::Semi, "`;`")?;
        Ok(ModDecl { name, line: kw.line })
    }

    fn parse_type(&mut self) -> Result<TypeExpr, ParseError> {
        if self.eat(&Tok::Amp) {
            if self.eat(&Tok::Mut) {
                let inner = self.parse_type()?;
                return Ok(TypeExpr::RefMut(Box::new(inner)));
            }
            let inner = self.parse_type()?;
            return Ok(TypeExpr::Ref(Box::new(inner)));
        }
        if self.eat(&Tok::LBracket) {
            let inner = self.parse_type()?;
            self.expect(Tok::RBracket, "`]`")?;
            return Ok(TypeExpr::Array(Box::new(inner)));
        }
        if self.eat(&Tok::LParen) {
            self.expect(Tok::RParen, "`)`（单元类型）")?;
            return Ok(TypeExpr::Unit);
        }
        let mut path = vec![self.expect_ident()?.0];
        while self.eat(&Tok::ColonColon) {
            path.push(self.expect_ident()?.0);
        }
        Ok(TypeExpr::Named(path))
    }

    fn parse_block(&mut self) -> Result<Block, ParseError> {
        let open = self.expect(Tok::LBrace, "`{`")?;
        let mut stmts = Vec::new();
        let mut tail: Option<Box<Expr>> = None;
        while self.cur().tok != Tok::RBrace {
            if self.cur().tok == Tok::Eof {
                return self.err("代码块未闭合，缺少 `}`");
            }
            if self.cur().tok == Tok::Let {
                stmts.push(self.parse_let()?);
                continue;
            }
            if self.cur().tok == Tok::Semi {
                // 允许空语句
                self.bump();
                continue;
            }
            if self.cur().tok == Tok::For {
                stmts.push(self.parse_for()?);
                continue;
            }
            // 解析表达式或赋值语句
            let e = self.parse_expr(0)?;
            let assign_op = match self.cur().tok {
                Tok::Eq => Some(AssignOp::Set),
                Tok::PlusEq => Some(AssignOp::Add),
                Tok::MinusEq => Some(AssignOp::Sub),
                Tok::StarEq => Some(AssignOp::Mul),
                Tok::SlashEq => Some(AssignOp::Div),
                Tok::PercentEq => Some(AssignOp::Rem),
                _ => None,
            };
            if let Some(op) = assign_op {
                let line = self.cur().line;
                self.bump();
                let value = self.parse_expr(0)?;
                self.expect(Tok::Semi, "`;`")?;
                stmts.push(Stmt::Assign { target: e, op, value, line });
                continue;
            }
            if self.eat(&Tok::Semi) {
                stmts.push(Stmt::ExprStmt(e));
            } else if self.cur().tok == Tok::RBrace {
                tail = Some(Box::new(e));
                break;
            } else if is_block_like_stmt(&e) {
                // 控制流语句（if/while/loop/unsafe/return/break/continue）可省略结尾分号
                stmts.push(Stmt::ExprStmt(e));
            } else {
                return self.err(format!(
                    "语句缺少分号 `;`，实际遇到 {:?}",
                    self.cur().tok
                ));
            }
        }
        self.expect(Tok::RBrace, "`}`")?;
        Ok(Block { stmts, tail, line: open.line })
    }

    /// 解析 `for 变量 in 可迭代对象 { 循环体 }`（可迭代对象为数组表达式或 `a..b` 区间）
    fn parse_for(&mut self) -> Result<Stmt, ParseError> {
        let kw = self.expect(Tok::For, "`for`")?;
        let (var, _) = self.expect_ident()?;
        self.expect(Tok::In, "`in`")?;
        // 迭代对象后跟循环体 `{`，解析时可迭代对象内不允许结构体字面量，避免把 `{` 误当作结构体体
        let old_allow = self.allow_struct_lit;
        self.allow_struct_lit = false;
        let start = self.parse_expr(0)?;
        let iterable = if self.eat(&Tok::DotDot) {
            let end = self.parse_expr(0)?;
            Expr::new(ExprKind::Range(Box::new(start), Box::new(end)), kw.line)
        } else {
            start
        };
        self.allow_struct_lit = old_allow;
        let body = self.parse_block()?;
        let _ = self.eat(&Tok::Semi);
        Ok(Stmt::For { var, iterable, body, line: kw.line })
    }

    fn parse_let(&mut self) -> Result<Stmt, ParseError> {
        let kw = self.expect(Tok::Let, "`let`")?;
        let mutable = self.eat(&Tok::Mut);
        let (name, _) = self.expect_ident()?;
        let ty = if self.eat(&Tok::Colon) { Some(self.parse_type()?) } else { None };
        self.expect(Tok::Eq, "`=`")?;
        let init = self.parse_expr(0)?;
        self.expect(Tok::Semi, "`;`")?;
        Ok(Stmt::Let { name, mutable, ty, init, line: kw.line })
    }

    fn bin_bp(t: &Tok) -> Option<(u8, u8, BinOp)> {
        // (左绑定力, 右绑定力, 运算符)
        Some(match t {
            Tok::OrOr => (1, 2, BinOp::Or),
            Tok::AndAnd => (3, 4, BinOp::And),
            Tok::EqEq => (5, 6, BinOp::Eq),
            Tok::Ne => (5, 6, BinOp::Ne),
            Tok::Lt => (5, 6, BinOp::Lt),
            Tok::Le => (5, 6, BinOp::Le),
            Tok::Gt => (5, 6, BinOp::Gt),
            Tok::Ge => (5, 6, BinOp::Ge),
            Tok::Pipe => (7, 8, BinOp::BitOr),
            Tok::Caret => (9, 10, BinOp::BitXor),
            Tok::Amp => (11, 12, BinOp::BitAnd),
            Tok::Shl => (13, 14, BinOp::Shl),
            Tok::Shr => (13, 14, BinOp::Shr),
            Tok::Plus => (15, 16, BinOp::Add),
            Tok::Minus => (15, 16, BinOp::Sub),
            Tok::Star => (17, 18, BinOp::Mul),
            Tok::Slash => (17, 18, BinOp::Div),
            Tok::Percent => (17, 18, BinOp::Rem),
            _ => return None,
        })
    }

    fn parse_expr(&mut self, min_bp: u8) -> Result<Expr, ParseError> {
        let mut lhs = self.parse_unary()?;
        loop {
            // 类型转换 `as`
            if self.cur().tok == Tok::As {
                let line = self.cur().line;
                self.bump();
                let ty = self.parse_type()?;
                lhs = Expr::new(ExprKind::Cast(Box::new(lhs), ty), line);
                continue;
            }
            let (l_bp, r_bp, op) = match Self::bin_bp(&self.cur().tok) {
                Some(x) => x,
                None => break,
            };
            if l_bp < min_bp {
                break;
            }
            let line = self.cur().line;
            self.bump();
            let rhs = self.parse_expr(r_bp)?;
            lhs = Expr::new(ExprKind::Binary(op, Box::new(lhs), Box::new(rhs)), line);
        }
        Ok(lhs)
    }

    fn parse_unary(&mut self) -> Result<Expr, ParseError> {
        let t = self.cur().clone();
        match t.tok {
            Tok::Minus => {
                self.bump();
                let e = self.parse_unary()?;
                Ok(Expr::new(ExprKind::Unary(UnOp::Neg, Box::new(e)), t.line))
            }
            Tok::Bang => {
                self.bump();
                let e = self.parse_unary()?;
                Ok(Expr::new(ExprKind::Unary(UnOp::Not, Box::new(e)), t.line))
            }
            Tok::Amp => {
                self.bump();
                if self.eat(&Tok::Mut) {
                    let e = self.parse_unary()?;
                    return Ok(Expr::new(ExprKind::RefMut(Box::new(e)), t.line));
                }
                let e = self.parse_unary()?;
                Ok(Expr::new(ExprKind::Ref(Box::new(e)), t.line))
            }
            Tok::Star => {
                self.bump();
                let e = self.parse_unary()?;
                Ok(Expr::new(ExprKind::Deref(Box::new(e)), t.line))
            }
            _ => self.parse_postfix(),
        }
    }

    fn parse_call_args(&mut self) -> Result<Vec<Expr>, ParseError> {
        let old = self.allow_struct_lit;
        self.allow_struct_lit = true;
        self.expect(Tok::LParen, "`(`")?;
        let mut args = Vec::new();
        while self.cur().tok != Tok::RParen {
            args.push(self.parse_expr(0)?);
            if !self.eat(&Tok::Comma) {
                break;
            }
        }
        self.expect(Tok::RParen, "`)`")?;
        self.allow_struct_lit = old;
        Ok(args)
    }

    fn parse_postfix(&mut self) -> Result<Expr, ParseError> {
        let mut e = self.parse_primary()?;
        loop {
            match self.cur().tok.clone() {
                Tok::LParen => {
                    // 只有标识符或路径可以直接调用
                    let line = self.cur().line;
                    let callee = match &e.kind {
                        ExprKind::Ident(s) => vec![s.clone()],
                        ExprKind::Path(p) => p.clone(),
                        _ => return self.err("只能直接调用具名函数或方法"),
                    };
                    let args = self.parse_call_args()?;
                    e = Expr::new(ExprKind::Call { callee, args }, line);
                }
                Tok::LBracket => {
                    let line = self.cur().line;
                    self.bump();
                    let idx = self.parse_expr(0)?;
                    self.expect(Tok::RBracket, "`]`")?;
                    e = Expr::new(ExprKind::Index(Box::new(e), Box::new(idx)), line);
                }
                Tok::Dot => {
                    let line = self.cur().line;
                    self.bump();
                    let (name, _) = self.expect_ident()?;
                    if self.cur().tok == Tok::LParen {
                        let args = self.parse_call_args()?;
                        e = Expr::new(
                            ExprKind::MethodCall { recv: Box::new(e), name, args },
                            line,
                        );
                    } else {
                        e = Expr::new(ExprKind::Field(Box::new(e), name), line);
                    }
                }
                _ => break,
            }
        }
        Ok(e)
    }

    fn parse_primary(&mut self) -> Result<Expr, ParseError> {
        let t = self.cur().clone();
        match t.tok {
            Tok::Int(v) => {
                self.bump();
                Ok(Expr::new(ExprKind::Int(v), t.line))
            }
            Tok::Float(v, raw) => {
                self.bump();
                Ok(Expr::new(ExprKind::Float(v, raw.clone()), t.line))
            }
            Tok::Str(s) => {
                self.bump();
                Ok(Expr::new(ExprKind::Str(s), t.line))
            }
            Tok::True => {
                self.bump();
                Ok(Expr::new(ExprKind::Bool(true), t.line))
            }
            Tok::False => {
                self.bump();
                Ok(Expr::new(ExprKind::Bool(false), t.line))
            }
            Tok::LParen => {
                self.bump();
                if self.eat(&Tok::RParen) {
                    // 单元值字面量 `()`
                    return Ok(Expr::new(ExprKind::Block(Block { stmts: vec![], tail: None, line: t.line }), t.line));
                }
                let e = self.parse_expr(0)?;
                self.expect(Tok::RParen, "`)`")?;
                Ok(e)
            }
            Tok::LBracket => {
                self.bump();
                let old = self.allow_struct_lit;
                self.allow_struct_lit = true;
                let mut items = Vec::new();
                while self.cur().tok != Tok::RBracket {
                    items.push(self.parse_expr(0)?);
                    if !self.eat(&Tok::Comma) {
                        break;
                    }
                }
                self.expect(Tok::RBracket, "`]`")?;
                self.allow_struct_lit = old;
                Ok(Expr::new(ExprKind::ArrayLit(items), t.line))
            }
            Tok::LBrace => {
                let b = self.parse_block()?;
                Ok(Expr::new(ExprKind::Block(b), t.line))
            }
            Tok::If => self.parse_if(),
            Tok::Match => self.parse_match(),
            Tok::While => {
                self.bump();
                let old = self.allow_struct_lit;
                self.allow_struct_lit = false;
                let cond = self.parse_expr(0)?;
                self.allow_struct_lit = old;
                let body = self.parse_block()?;
                Ok(Expr::new(ExprKind::While { cond: Box::new(cond), body }, t.line))
            }
            Tok::Loop => {
                self.bump();
                let body = self.parse_block()?;
                Ok(Expr::new(ExprKind::Loop { body }, t.line))
            }
            Tok::Break => {
                self.bump();
                Ok(Expr::new(ExprKind::Break, t.line))
            }
            Tok::Continue => {
                self.bump();
                Ok(Expr::new(ExprKind::Continue, t.line))
            }
            Tok::Return => {
                self.bump();
                let val = match self.cur().tok {
                    Tok::Semi | Tok::RBrace | Tok::RParen | Tok::Comma | Tok::Eof => None,
                    _ => Some(Box::new(self.parse_expr(0)?)),
                };
                Ok(Expr::new(ExprKind::Return(val), t.line))
            }
            Tok::Unsafe => {
                self.bump();
                self.expect(Tok::LParen, "`(`（unsafe 必须声明 reason 与 invariant）")?;
                let mut id = None;
                let mut reason = None;
                let mut invariant = None;
                while self.cur().tok != Tok::RParen {
                    let (k, _) = self.expect_ident()?;
                    self.expect(Tok::Eq, "`=`")?;
                    let v = match self.bump().tok {
                        Tok::Str(s) => s,
                        other => return self.err(format!("unsafe 字段 {} 期望字符串，实际 {:?}", k, other)),
                    };
                    match k.as_str() {
                        "id" => id = Some(v),
                        "reason" => reason = Some(v),
                        "invariant" => invariant = Some(v),
                        other => return self.err(format!("unsafe 不支持字段 `{}`（允许 id/reason/invariant）", other)),
                    }
                    if !self.eat(&Tok::Comma) {
                        break;
                    }
                }
                self.expect(Tok::RParen, "`)`")?;
                let old = self.allow_struct_lit;
                self.allow_struct_lit = true;
                let body = self.parse_block()?;
                self.allow_struct_lit = old;
                Ok(Expr::new(ExprKind::Unsafe { id, reason, invariant, body }, t.line))
            }
            Tok::Ident(_) => {
                // 标识符或路径
                let (first, _) = self.expect_ident()?;
                let mut path = vec![first];
                while self.cur().tok == Tok::ColonColon {
                    self.bump();
                    path.push(self.expect_ident()?.0);
                }
                // 结构体字面量：路径末段首字母大写 + 后接 `{`
                let last = path.last().unwrap();
                let looks_like_struct =
                    last.chars().next().map(|c| c.is_ascii_uppercase() || c == '_' && false).unwrap_or(false);
                if self.cur().tok == Tok::LBrace && self.allow_struct_lit && looks_like_struct {
                    let line = t.line;
                    self.bump();
                    let old = self.allow_struct_lit;
                    self.allow_struct_lit = true;
                    let mut fields = Vec::new();
                    while self.cur().tok != Tok::RBrace {
                        let (fname, _) = self.expect_ident()?;
                        if self.eat(&Tok::Colon) {
                            let val = self.parse_expr(0)?;
                            fields.push((fname, val));
                        } else {
                            // 字段简写：`Point { x, y }`
                            fields.push((fname.clone(), Expr::new(ExprKind::Ident(fname), line)));
                        }
                        if !self.eat(&Tok::Comma) {
                            break;
                        }
                    }
                    self.expect(Tok::RBrace, "`}`")?;
                    self.allow_struct_lit = old;
                    return Ok(Expr::new(ExprKind::StructLit { path, fields }, line));
                }
                if path.len() == 1 {
                    Ok(Expr::new(ExprKind::Ident(path.remove(0)), t.line))
                } else {
                    Ok(Expr::new(ExprKind::Path(path), t.line))
                }
            }
            other => self.err(format!("表达式中出现意外记号 {:?}", other)),
        }
    }

    /// 解析 `match 表达式 { 模式 [| 模式] => 结果, ... }`（M2）
    fn parse_match(&mut self) -> Result<Expr, ParseError> {
        let kw = self.expect(Tok::Match, "`match`")?;
        let old = self.allow_struct_lit;
        self.allow_struct_lit = false;
        let scrutinee = self.parse_expr(0)?;
        self.allow_struct_lit = old;
        self.expect(Tok::LBrace, "`{`")?;
        let mut arms = Vec::new();
        while self.cur().tok != Tok::RBrace {
            if self.cur().tok == Tok::Eof {
                return self.err("match 缺少 `}`");
            }
            let line = self.cur().line;
            let mut pats = vec![self.parse_pattern()?];
            while self.eat(&Tok::Pipe) {
                pats.push(self.parse_pattern()?);
            }
            self.expect(Tok::FatArrow, "`=>`")?;
            let old_body = self.allow_struct_lit;
            self.allow_struct_lit = true;
            let body = self.parse_expr(0)?;
            self.allow_struct_lit = old_body;
            self.eat(&Tok::Comma);
            arms.push(MatchArm { pats, body, line });
        }
        self.expect(Tok::RBrace, "`}`")?;
        Ok(Expr::new(ExprKind::Match { scrutinee: Box::new(scrutinee), arms }, kw.line))
    }

    fn parse_pattern(&mut self) -> Result<Pattern, ParseError> {
        let t = self.cur().clone();
        match t.tok {
            Tok::Int(v) => {
                self.bump();
                Ok(Pattern::Lit(PatLit::Int(v)))
            }
            Tok::Minus => {
                self.bump();
                match self.cur().tok {
                    Tok::Int(v) => {
                        self.bump();
                        Ok(Pattern::Lit(PatLit::Int(v.wrapping_neg())))
                    }
                    _ => self.err("模式中的负号后必须是整数字面量"),
                }
            }
            Tok::True => {
                self.bump();
                Ok(Pattern::Lit(PatLit::Bool(true)))
            }
            Tok::False => {
                self.bump();
                Ok(Pattern::Lit(PatLit::Bool(false)))
            }
            Tok::Str(s) => {
                self.bump();
                Ok(Pattern::Lit(PatLit::Str(s)))
            }
            Tok::Ident(_) => {
                let (first, _) = self.expect_ident()?;
                if first == "_" {
                    return Ok(Pattern::Wildcard);
                }
                let mut path = vec![first];
                while self.eat(&Tok::ColonColon) {
                    path.push(self.expect_ident()?.0);
                }
                if path.len() == 1 {
                    return Ok(Pattern::Binding(path.remove(0)));
                }
                let mut subs = Vec::new();
                if self.eat(&Tok::LParen) {
                    while self.cur().tok != Tok::RParen {
                        subs.push(self.parse_pattern()?);
                        if !self.eat(&Tok::Comma) {
                            break;
                        }
                    }
                    self.expect(Tok::RParen, "`)`")?;
                }
                Ok(Pattern::Variant { path, subs })
            }
            other => self.err(format!("模式中出现意外记号 {:?}", other)),
        }
    }

    fn parse_if(&mut self) -> Result<Expr, ParseError> {
        let kw = self.expect(Tok::If, "`if`")?;
        let old = self.allow_struct_lit;
        self.allow_struct_lit = false;
        let cond = self.parse_expr(0)?;
        self.allow_struct_lit = old;
        let then_branch = self.parse_block()?;
        let else_branch = if self.eat(&Tok::Else) {
            if self.cur().tok == Tok::If {
                Some(Box::new(self.parse_if()?))
            } else {
                Some(Box::new(Expr::new(ExprKind::Block(self.parse_block()?), self.cur().line)))
            }
        } else {
            None
        };
        Ok(Expr::new(ExprKind::If { cond: Box::new(cond), then_branch, else_branch }, kw.line))
    }
}

fn is_block_like_stmt(e: &Expr) -> bool {
    matches!(
        e.kind,
        ExprKind::If { .. }
            | ExprKind::Match { .. }
            | ExprKind::While { .. }
            | ExprKind::Loop { .. }
            | ExprKind::Unsafe { .. }
            | ExprKind::Block(_)
            | ExprKind::Return(_)
            | ExprKind::Break
            | ExprKind::Continue
    )
}

/// 便捷入口
pub fn parse(toks: Vec<Token>) -> Result<Program, ParseError> {
    Parser::new(toks).parse_program()
}