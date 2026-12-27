//! AST 规范转储（M3.2 差分口径）：把种子语法分析器产出的 `ast::Program` 转成与
//! `compiler/li-front/src/parser.li` 逐字节一致的通用树文本。
//!
//! 通用树模型：每个节点一行 `缩进 + tag + 若干 " k=v" 属性`，随后按顺序输出子节点。
//! - 缩进：每层 2 个空格；
//! - 属性值转义：`\\`、`\"`、`\n`、`\t`、`\r`、`\0` 与 `<0x20` 的 `\xNN`（与 `escape_token_text` 同族）；
//! - 浮点字面量输出 `Float v=<源码原始文本>`（保留合法十进制/指数写法，供 li 发射器按原始数值降级）。

use li_ast::*;

/// 通用树节点
pub struct Node {
    pub tag: String,
    pub attrs: Vec<(String, String)>,
    pub kids: Vec<Node>,
}

fn n(tag: &str) -> Node {
    Node { tag: tag.to_string(), attrs: Vec::new(), kids: Vec::new() }
}

fn kv(mut node: Node, k: &str, v: impl Into<String>) -> Node {
    node.attrs.push((k.to_string(), v.into()));
    node
}

fn b01(v: bool) -> String {
    if v { "1".to_string() } else { "0".to_string() }
}

/// 属性/名称文本转义（与 li 前端 `dump_esc` 一致）
pub fn dump_esc(s: &str) -> String {
    let mut out = String::new();
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            '\0' => out.push_str("\\0"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\x{:02x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

/// 类型表达式 → 规范文本
pub fn type_text(t: &TypeExpr) -> String {
    match t {
        TypeExpr::Named(p) => p.join("::"),
        TypeExpr::Array(inner) => format!("[{}]", type_text(inner)),
        TypeExpr::Ref(inner) => format!("&{}", type_text(inner)),
        TypeExpr::RefMut(inner) => format!("&mut {}", type_text(inner)),
        TypeExpr::Unit => "()".to_string(),
    }
}

fn self_text(k: Option<SelfKind>) -> &'static str {
    match k {
        None => "none",
        Some(SelfKind::Value) => "value",
        Some(SelfKind::Ref) => "ref",
        Some(SelfKind::RefMut) => "refmut",
    }
}

fn binop_text(op: BinOp) -> &'static str {
    match op {
        BinOp::Add => "add",
        BinOp::Sub => "sub",
        BinOp::Mul => "mul",
        BinOp::Div => "div",
        BinOp::Rem => "rem",
        BinOp::Eq => "eq",
        BinOp::Ne => "ne",
        BinOp::Lt => "lt",
        BinOp::Le => "le",
        BinOp::Gt => "gt",
        BinOp::Ge => "ge",
        BinOp::And => "and",
        BinOp::Or => "or",
        BinOp::BitAnd => "bitand",
        BinOp::BitOr => "bitor",
        BinOp::BitXor => "bitxor",
        BinOp::Shl => "shl",
        BinOp::Shr => "shr",
    }
}

fn assignop_text(op: AssignOp) -> &'static str {
    match op {
        AssignOp::Set => "set",
        AssignOp::Add => "add",
        AssignOp::Sub => "sub",
        AssignOp::Mul => "mul",
        AssignOp::Div => "div",
        AssignOp::Rem => "rem",
    }
}

fn unop_text(op: UnOp) -> &'static str {
    match op {
        UnOp::Neg => "neg",
        UnOp::Not => "not",
    }
}

/// 程序 → 通用树
pub fn program_node(p: &Program) -> Node {
    let mut root = n("Program");
    for it in &p.items {
        root.kids.push(item_node(it));
    }
    root
}

fn item_node(it: &Item) -> Node {
    match it {
        Item::Fn(f) => fn_node(f),
        Item::Struct(s) => {
            let mut x = kv(kv(kv(kv(n("Struct"), "line", s.line.to_string()), "name", dump_esc(&s.name)), "pub", b01(s.is_pub)), "nfields", s.fields.len().to_string());
            for (fname, fty) in &s.fields {
                x.kids.push(kv(kv(n("Field"), "name", dump_esc(fname)), "ty", type_text(fty)));
            }
            x
        }
        Item::Use(u) => {
            let mut x = kv(n("Use"), "line", u.line.to_string());
            x = kv(x, "path", dump_esc(&u.path.join("::")));
            x
        }
        Item::Mod(m) => kv(kv(n("Mod"), "line", m.line.to_string()), "name", dump_esc(&m.name)),
        Item::Const(c) => {
            let mut x = kv(kv(kv(kv(kv(n("Const"), "line", c.line.to_string()), "name", dump_esc(&c.name)), "pub", b01(c.is_pub)), "has_ty", b01(c.ty.is_some())), "ty", c.ty.as_ref().map(type_text).unwrap_or_default());
            x.kids.push(expr_node(&c.expr));
            x
        }
        Item::Enum(e) => {
            let mut x = kv(kv(kv(kv(n("Enum"), "line", e.line.to_string()), "name", dump_esc(&e.name)), "pub", b01(e.is_pub)), "nvariants", e.variants.len().to_string());
            for v in &e.variants {
                let mut vn = kv(kv(kv(n("Variant"), "line", v.line.to_string()), "name", dump_esc(&v.name)), "npayload", v.payload.len().to_string());
                for pty in &v.payload {
                    vn.kids.push(kv(n("PayloadTy"), "ty", type_text(pty)));
                }
                x.kids.push(vn);
            }
            x
        }
        Item::Impl(im) => {
            let mut x = kv(kv(kv(n("Impl"), "line", im.line.to_string()), "target", dump_esc(&im.target.join("::"))), "nfns", im.fns.len().to_string());
            for f in &im.fns {
                x.kids.push(fn_node(f));
            }
            x
        }
    }
}

fn fn_node(f: &FnDecl) -> Node {
    let mut x = n("Fn");
    x = kv(x, "line", f.line.to_string());
    x = kv(x, "name", dump_esc(&f.name));
    x = kv(x, "pub", b01(f.is_pub));
    x = kv(x, "unsafe", b01(f.is_unsafe));
    x = kv(x, "self", self_text(f.self_kind));
    x = kv(x, "nattrs", f.attrs.len().to_string());
    for a in &f.attrs {
        let mut an = kv(kv(n("Attr"), "name", dump_esc(&a.name)), "nargs", a.args.len().to_string());
        for (k, v) in &a.args {
            an.kids.push(kv(kv(n("AttrArg"), "k", dump_esc(k)), "v", dump_esc(v)));
        }
        x.kids.push(an);
    }
    x = kv(x, "nparams", f.params.len().to_string());
    for p in &f.params {
        x.kids.push(kv(kv(n("Param"), "name", dump_esc(&p.name)), "ty", type_text(&p.ty)));
    }
    x = kv(x, "has_ret", b01(f.ret.is_some()));
    if let Some(r) = &f.ret {
        x.kids.push(kv(n("Ret"), "ty", type_text(r)));
    }
    x.kids.push(block_node(&f.body));
    x
}

fn block_node(b: &Block) -> Node {
    let mut x = kv(kv(n("Block"), "line", b.line.to_string()), "nstmts", b.stmts.len().to_string());
    for s in &b.stmts {
        x.kids.push(stmt_node(s));
    }
    if let Some(t) = &b.tail {
        let mut tn = n("Tail");
        tn.kids.push(expr_node(t));
        x.kids.push(tn);
    } else {
        x.kids.push(n("NoTail"));
    }
    x
}

fn stmt_node(s: &Stmt) -> Node {
    match s {
        Stmt::Let { name, mutable, ty, init, line } => {
            let mut x = kv(kv(kv(kv(kv(n("Let"), "line", line.to_string()), "name", dump_esc(name)), "mut", b01(*mutable)), "has_ty", b01(ty.is_some())), "ty", ty.as_ref().map(type_text).unwrap_or_default());
            x.kids.push(expr_node(init));
            x
        }
        Stmt::Assign { target, op, value, line } => {
            let mut x = kv(kv(n("Assign"), "line", line.to_string()), "op", assignop_text(*op));
            x.kids.push(expr_node(target));
            x.kids.push(expr_node(value));
            x
        }
        Stmt::For { var, iterable, body, line } => {
            let mut x = kv(kv(n("For"), "line", line.to_string()), "var", dump_esc(var));
            x.kids.push(expr_node(iterable));
            x.kids.push(block_node(body));
            x
        }
        Stmt::ExprStmt(e) => {
            let mut x = n("ExprStmt");
            x.kids.push(expr_node(e));
            x
        }
    }
}

fn pat_node(p: &Pattern) -> Node {
    match p {
        Pattern::Wildcard => n("PatWildcard"),
        Pattern::Binding(name) => kv(n("PatBinding"), "name", dump_esc(name)),
        Pattern::Lit(l) => match l {
            PatLit::Int(v) => kv(kv(n("PatLit"), "kind", "int"), "v", v.to_string()),
            PatLit::Bool(b) => kv(kv(n("PatLit"), "kind", "bool"), "v", b01(*b)),
            PatLit::Str(s) => kv(kv(n("PatLit"), "kind", "str"), "v", dump_esc(s)),
        },
        Pattern::Variant { path, subs } => {
            let mut x = kv(kv(n("PatVariant"), "path", dump_esc(&path.join("::"))), "nsubs", subs.len().to_string());
            for sp in subs {
                x.kids.push(pat_node(sp));
            }
            x
        }
    }
}

fn expr_node(e: &Expr) -> Node {
    let line = e.line.to_string();
    match &e.kind {
        ExprKind::Int(v) => kv(kv(n("Int"), "line", line), "v", v.to_string()),
        ExprKind::Float(_, raw) => kv(kv(n("Float"), "line", line), "v", dump_esc(raw)),
        ExprKind::Str(s) => kv(kv(n("Str"), "line", line), "v", dump_esc(s)),
        ExprKind::Bool(b) => kv(kv(n("Bool"), "line", line), "v", b01(*b)),
        ExprKind::Ident(name) => kv(kv(n("Ident"), "line", line), "name", dump_esc(name)),
        ExprKind::Path(p) => kv(kv(n("Path"), "line", line), "path", dump_esc(&p.join("::"))),
        ExprKind::Unary(op, sub) => {
            let mut x = kv(kv(n("Unary"), "line", line), "op", unop_text(*op));
            x.kids.push(expr_node(sub));
            x
        }
        ExprKind::Binary(op, l, r) => {
            let mut x = kv(kv(n("Binary"), "line", line), "op", binop_text(*op));
            x.kids.push(expr_node(l));
            x.kids.push(expr_node(r));
            x
        }
        ExprKind::Cast(sub, ty) => {
            let mut x = kv(kv(n("Cast"), "line", line), "ty", type_text(ty));
            x.kids.push(expr_node(sub));
            x
        }
        ExprKind::Call { callee, args } => {
            let mut x = kv(kv(kv(n("Call"), "line", line), "callee", dump_esc(&callee.join("::"))), "nargs", args.len().to_string());
            for a in args {
                x.kids.push(expr_node(a));
            }
            x
        }
        ExprKind::MethodCall { recv, name, args } => {
            let mut x = kv(kv(kv(n("MethodCall"), "line", line), "name", dump_esc(name)), "nargs", args.len().to_string());
            x.kids.push(expr_node(recv));
            for a in args {
                x.kids.push(expr_node(a));
            }
            x
        }
        ExprKind::Index(base, idx) => {
            let mut x = kv(n("Index"), "line", line);
            x.kids.push(expr_node(base));
            x.kids.push(expr_node(idx));
            x
        }
        ExprKind::Field(base, name) => {
            let mut x = kv(kv(n("Field"), "line", line), "name", dump_esc(name));
            x.kids.push(expr_node(base));
            x
        }
        ExprKind::ArrayLit(items) => {
            let mut x = kv(kv(n("ArrayLit"), "line", line), "nitems", items.len().to_string());
            for it in items {
                x.kids.push(expr_node(it));
            }
            x
        }
        ExprKind::StructLit { path, fields } => {
            let mut x = kv(kv(kv(n("StructLit"), "line", line), "path", dump_esc(&path.join("::"))), "nfields", fields.len().to_string());
            for (fname, fv) in fields {
                let mut fn_node_ = kv(n("FieldInit"), "name", dump_esc(fname));
                fn_node_.kids.push(expr_node(fv));
                x.kids.push(fn_node_);
            }
            x
        }
        ExprKind::Block(b) => {
            let mut x = kv(n("BlockExpr"), "line", line);
            x.kids.push(block_node(b));
            x
        }
        ExprKind::If { cond, then_branch, else_branch } => {
            let mut x = kv(kv(n("If"), "line", line), "has_else", b01(else_branch.is_some()));
            x.kids.push(expr_node(cond));
            x.kids.push(block_node(then_branch));
            if let Some(eb) = else_branch {
                x.kids.push(expr_node(eb));
            }
            x
        }
        ExprKind::While { cond, body } => {
            let mut x = kv(n("While"), "line", line);
            x.kids.push(expr_node(cond));
            x.kids.push(block_node(body));
            x
        }
        ExprKind::Loop { body } => {
            let mut x = kv(n("Loop"), "line", line);
            x.kids.push(block_node(body));
            x
        }
        ExprKind::Break => kv(n("Break"), "line", line),
        ExprKind::Continue => kv(n("Continue"), "line", line),
        ExprKind::Return(val) => {
            let mut x = kv(kv(n("Return"), "line", line), "has_val", b01(val.is_some()));
            if let Some(v) = val {
                x.kids.push(expr_node(v));
            }
            x
        }
        ExprKind::Unsafe { id, reason, invariant, body } => {
            let mut x = kv(kv(kv(kv(kv(n("Unsafe"), "line", line), "has_id", b01(id.is_some())), "id", dump_esc(id.as_deref().unwrap_or(""))), "reason", dump_esc(reason.as_deref().unwrap_or(""))), "invariant", dump_esc(invariant.as_deref().unwrap_or("")));
            x.kids.push(block_node(body));
            x
        }
        ExprKind::Ref(sub) => {
            let mut x = kv(n("Ref"), "line", line);
            x.kids.push(expr_node(sub));
            x
        }
        ExprKind::RefMut(sub) => {
            let mut x = kv(n("RefMut"), "line", line);
            x.kids.push(expr_node(sub));
            x
        }
        ExprKind::Deref(sub) => {
            let mut x = kv(n("Deref"), "line", line);
            x.kids.push(expr_node(sub));
            x
        }
        ExprKind::Range(a, b) => {
            let mut x = kv(n("Range"), "line", line);
            x.kids.push(expr_node(a));
            x.kids.push(expr_node(b));
            x
        }
        ExprKind::Match { scrutinee, arms } => {
            let mut x = kv(kv(n("Match"), "line", line), "narms", arms.len().to_string());
            x.kids.push(expr_node(scrutinee));
            for arm in arms {
                let mut an = kv(kv(n("Arm"), "line", arm.line.to_string()), "npats", arm.pats.len().to_string());
                for p in &arm.pats {
                    an.kids.push(pat_node(p));
                }
                let mut bn = n("ArmBody");
                bn.kids.push(expr_node(&arm.body));
                an.kids.push(bn);
                x.kids.push(an);
            }
            x
        }
    }
}

fn render(node: &Node, depth: usize, out: &mut String) {
    for _ in 0..depth {
        out.push_str("  ");
    }
    out.push_str(&node.tag);
    for (k, v) in &node.attrs {
        out.push(' ');
        out.push_str(k);
        out.push('=');
        out.push_str(v);
    }
    out.push('\n');
    for kid in &node.kids {
        render(kid, depth + 1, out);
    }
}

/// 把程序渲染为规范转储文本（与 li 前端 `dump_node` 逐字节一致）
pub fn dump_program(p: &Program) -> String {
    let mut out = String::new();
    render(&program_node(p), 0, &mut out);
    out
}