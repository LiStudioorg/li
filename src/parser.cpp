// 语法分析实现
#include "parser.hpp"
#include <cstdlib>

namespace li {

Parser::Parser(std::vector<Token> tokens, DiagEngine& diag)
    : toks_(std::move(tokens)), diag_(diag) {
    if (toks_.empty() || toks_.back().kind != TK::End) {
        Token endTok;
        endTok.kind = TK::End;
        if (!toks_.empty()) endTok.loc = toks_.back().loc;
        toks_.push_back(endTok);
    }
}

const Token& Parser::peek(size_t n) const {
    size_t idx = pos_ + n;
    if (idx >= toks_.size()) return toks_.back();
    return toks_[idx];
}

const Token& Parser::advance() {
    const Token& t = peek();
    if (pos_ + 1 < toks_.size()) ++pos_;
    return t;
}

bool Parser::at(TK k) const { return peek().kind == k; }

bool Parser::atIdent(const char* text) const {
    return peek().kind == TK::Ident && peek().text == text;
}

bool Parser::match(TK k) {
    if (!at(k)) return false;
    advance();
    return true;
}

std::string Parser::describe(const Token& t) const {
    if (!t.text.empty()) return "'" + t.text + "'";
    switch (t.kind) {
        case TK::End: return "文件结尾";
        case TK::Ident: return "标识符";
        case TK::Int: return "整数字面量";
        case TK::Float: return "浮点字面量";
        case TK::String: return "字符串";
        case TK::Char: return "字符";
        case TK::LParen: return "'('";
        case TK::RParen: return "')'";
        case TK::LBrace: return "'{'";
        case TK::RBrace: return "'}'";
        case TK::LBracket: return "'['";
        case TK::RBracket: return "']'";
        case TK::Comma: return "','";
        case TK::Semi: return "';'";
        case TK::Colon: return "':'";
        case TK::Dot: return "'.'";
        case TK::DotDot: return "'..'";
        case TK::Arrow: return "'->'";
        case TK::FatArrow: return "'=>'";
        case TK::Eq: return "'='";
        case TK::Pipe: return "'|'";
        case TK::PipePipe: return "'||'";
        default: return "符号";
    }
}

Token Parser::expect(TK k, const std::string& what) {
    if (at(k)) return advance();
    Token bad = peek();
    diag_.error("李E2001", bad.loc,
                "期望 " + what + "，但遇到 " + describe(bad),
                "请检查此处是否缺少 " + what);
    Token fake;
    fake.kind = k;
    fake.loc = bad.loc;
    return fake;
}

// ------------------------- 顶层声明 -------------------------

void Parser::parseTopLevel(ModuleAst& m) {
    while (!isEnd()) {
        if (match(TK::Semi)) continue;
        SourceLoc loc = here();
        if (at(TK::KwPub)) {
            advance();
            if (at(TK::KwFn)) { m.decls.push_back(parseFnDecl(false, false, true)); continue; }
            if (at(TK::KwStruct)) { m.decls.push_back(parseStructDecl(true)); continue; }
            if (at(TK::KwEnum)) { m.decls.push_back(parseEnumDecl(true)); continue; }
            if (at(TK::KwTrait)) { m.decls.push_back(parseTraitDecl(true)); continue; }
            if (at(TK::KwImport)) { m.decls.push_back(parseImportDecl(true)); continue; }
            diag_.error("李E2002", loc, "'公开' 之后期望 定义/结构/枚举/特征/导入");
            continue;
        }
        if (at(TK::KwCratePub)) {
            advance();
            if (at(TK::KwFn)) { m.decls.push_back(parseFnDecl(false, false, true)); continue; }
            if (at(TK::KwStruct)) { m.decls.push_back(parseStructDecl(true)); continue; }
            if (at(TK::KwEnum)) { m.decls.push_back(parseEnumDecl(true)); continue; }
            diag_.error("李E2002", loc, "'包内公开' 之后期望声明");
            continue;
        }
        if (at(TK::KwUnsafe) && peek(1).kind != TK::LBrace) {
            advance();
            if (at(TK::KwFn)) { m.decls.push_back(parseFnDecl(true, false, false)); continue; }
            diag_.error("李E2002", loc, "'不安全' 之后期望 '定义' 或代码块");
            continue;
        }
        if (at(TK::KwConst) && peek(1).kind == TK::KwFn) {
            advance();
            m.decls.push_back(parseFnDecl(false, true, false));
            continue;
        }
        if (at(TK::KwFn)) { m.decls.push_back(parseFnDecl(false, false, false)); continue; }
        if (at(TK::KwStruct)) { m.decls.push_back(parseStructDecl(false)); continue; }
        if (at(TK::KwEnum)) { m.decls.push_back(parseEnumDecl(false)); continue; }
        if (at(TK::KwTrait)) { m.decls.push_back(parseTraitDecl(false)); continue; }
        if (at(TK::KwImpl)) { m.decls.push_back(parseImplDecl()); continue; }
        if (at(TK::KwImport)) { m.decls.push_back(parseImportDecl(false)); continue; }
        if (at(TK::KwMod)) {
            // 内联模块：模块 名称 { 声明... }；展开为带前缀的内部声明集合
            advance();
            std::string modName;
            if (at(TK::Ident)) modName = advance().text;
            else diag_.error("李E2010", loc, "模块 之后期望名称");
            expect(TK::LBrace, "'{'");
            ModuleAst inner;
            while (!isEnd() && !at(TK::RBrace)) {
                if (match(TK::Semi)) continue;
                SourceLoc iloc = here();
                if (at(TK::KwPub)) {
                    advance();
                    if (at(TK::KwFn)) { inner.decls.push_back(parseFnDecl(false, false, true)); continue; }
                    if (at(TK::KwStruct)) { inner.decls.push_back(parseStructDecl(true)); continue; }
                    if (at(TK::KwEnum)) { inner.decls.push_back(parseEnumDecl(true)); continue; }
                    if (at(TK::KwTrait)) { inner.decls.push_back(parseTraitDecl(true)); continue; }
                    diag_.error("李E2002", iloc, "'公开' 之后期望声明");
                    continue;
                }
                if (at(TK::KwFn)) { inner.decls.push_back(parseFnDecl(false, false, false)); continue; }
                if (at(TK::KwStruct)) { inner.decls.push_back(parseStructDecl(false)); continue; }
                if (at(TK::KwEnum)) { inner.decls.push_back(parseEnumDecl(false)); continue; }
                if (at(TK::KwTrait)) { inner.decls.push_back(parseTraitDecl(false)); continue; }
                if (at(TK::KwImpl)) { inner.decls.push_back(parseImplDecl()); continue; }
                if (at(TK::KwImport)) { inner.decls.push_back(parseImportDecl(false)); continue; }
                StmtPtr st = parseStmt();
                if (st) inner.topStmts.push_back(std::move(st));
            }
            expect(TK::RBrace, "'}'");
            if (!modName.empty()) {
                std::string prefix = "内联模块" + modName + "_";
                InlineModuleMeta meta;
                meta.name = modName;
                auto record = [&](const std::string& n, bool pub) {
                    if (n.empty()) return;
                    std::string mangled = prefix + n;
                    meta.symbols[n] = mangled;
                    if (pub) meta.exports[n] = mangled;
                };
                for (auto& d : inner.decls) {
                    switch (d.kind) {
                        case DeclKind::Fn: if (d.fn) record(d.fn->name, d.fn->isPub); break;
                        case DeclKind::Struct: if (d.structDecl) record(d.structDecl->name, d.structDecl->isPub); break;
                        case DeclKind::Enum: if (d.enumDecl) record(d.enumDecl->name, d.enumDecl->isPub); break;
                        case DeclKind::Trait: if (d.traitDecl) record(d.traitDecl->name, d.traitDecl->isPub); break;
                        default: break;
                    }
                    d.inlineOwner = modName;
                    m.decls.push_back(std::move(d));
                }
                for (auto& st : inner.topStmts) {
                    st->inlineOwner = modName;
                    m.topStmts.push_back(std::move(st));
                }
                m.inlineModules.push_back(std::move(meta));
            }
            continue;
        }
        if (atIdent("从")) {
            // 从 路径 导入 { 名称, ... } / 名称 为 别名 / *
            advance();
            ImportDecl imp;
            imp.loc = loc;
            if (at(TK::Ident)) imp.path.push_back(advance().text);
            while (match(TK::Dot)) {
                if (at(TK::Ident)) imp.path.push_back(advance().text);
            }
            expect(TK::KwImport, "'导入'");
            if (match(TK::Star)) {
                imp.glob = true;
            } else if (match(TK::LBrace)) {
                while (!isEnd() && !at(TK::RBrace)) {
                    if (at(TK::Ident)) {
                        std::string n = advance().text;
                        if (match(TK::KwAs)) {
                            if (at(TK::Ident)) {
                                std::string alias = advance().text;
                                imp.names.push_back(n + ":" + alias);
                                continue;
                            }
                        }
                        imp.names.push_back(n);
                    } else if (!match(TK::Comma)) {
                        advance();
                    }
                    match(TK::Comma);
                }
                expect(TK::RBrace, "'}'");
            } else if (at(TK::Ident)) {
                std::string n = advance().text;
                if (match(TK::KwAs)) {
                    if (at(TK::Ident)) n += ":" + advance().text;
                }
                imp.names.push_back(n);
            } else {
                diag_.error("李E2003", here(), "'导入' 之后期望 名称、花括号分组 或 '*'");
            }
            Decl d;
            d.kind = DeclKind::Import;
            d.loc = loc;
            d.importDecl = std::make_shared<ImportDecl>(std::move(imp));
            m.decls.push_back(std::move(d));
            continue;
        }
        size_t before = pos_;
        StmtPtr st = parseStmt();
        if (st) m.topStmts.push_back(std::move(st));
        if (pos_ == before) advance();
    }
}

std::vector<std::string> Parser::parseGenericParams() {
    std::vector<std::string> names;
    if (!match(TK::Lt)) return names;
    while (!isEnd() && !at(TK::Gt) && !at(TK::Shr)) {
        if (at(TK::KwConst)) {
            // 常量泛型形如 <T, 常量 N: 无符号整数>
            advance();
            if (at(TK::Ident)) names.push_back(advance().text);
        } else if (at(TK::Ident)) {
            names.push_back(advance().text);
        } else {
            advance();
            if (!match(TK::Comma)) break;
            continue;
        }
        // 约束：: 边界1 + 边界2 或 满足
        if (match(TK::Colon) || atIdent("满足")) {
            if (!at(TK::Colon)) advance();
            int guard = 0;
            while (!isEnd() && !at(TK::Comma) && !at(TK::Gt) && !at(TK::Shr) && guard++ < 64) {
                advance();
            }
        }
        if (!match(TK::Comma)) break;
    }
    closeAngle();
    return names;
}

void Parser::skipWhereClause() {
    if (!at(TK::KwWhere)) return;
    advance();
    // 跳过约束直到函数体 '{' 或返回类型已结束的位置
    // where 子句位于返回类型之后，直到下一个 '{' 之前结束
    int angle = 0;
    while (!isEnd()) {
        if (at(TK::Lt)) { ++angle; advance(); continue; }
        if (at(TK::Gt)) { if (angle > 0) --angle; advance(); continue; }
        if (at(TK::LBrace) && angle == 0) break;
        if (at(TK::Semi)) break;
        advance();
    }
}

void Parser::skipTraitMemberItem() {
    // 跳过关联类型 / 关联常量，例如：类型 项   常量 最小: 自身
    if (at(TK::KwType)) {
        advance();
        if (at(TK::Ident)) advance();
        if (match(TK::Colon) || match(TK::Eq)) {
            if (!at(TK::KwFn) && !at(TK::KwConst) && !at(TK::KwType) && !at(TK::RBrace))
                parseType();
        }
        match(TK::Semi);
        return;
    }
    if (at(TK::KwConst)) {
        advance();
        if (at(TK::Ident)) advance();
        if (match(TK::Colon)) parseType();
        match(TK::Semi);
        return;
    }
}

Decl Parser::parseFnDecl(bool isUnsafe, bool isConst, bool isPub) {
    SourceLoc loc = here();
    expect(TK::KwFn, "'定义'");
    auto fn = std::make_shared<FnDecl>();
    fn->loc = loc;
    fn->isUnsafe = isUnsafe;
    fn->isConst = isConst;
    fn->isPub = isPub;
    if (at(TK::Ident)) {
        fn->nameLoc = here();
        fn->name = advance().text;
    } else if (at(TK::KwSelf)) {
        fn->nameLoc = here();
        fn->name = advance().text;
    } else {
        diag_.error("李E2004", here(), "定义 之后期望函数名");
    }
    fn->generics = parseGenericParams();
    expect(TK::LParen, "'('");
    while (!isEnd() && !at(TK::RParen)) {
        Param p;
        p.loc = here();
        if (at(TK::Ident)) p.name = advance().text;
        else if (at(TK::KwSelf)) { advance(); p.name = "自身"; }
        else { diag_.error("李E2004", here(), "期望参数名"); advance(); continue; }
        if (match(TK::Colon)) p.type = parseType();
        fn->params.push_back(std::move(p));
        if (!match(TK::Comma)) break;
    }
    expect(TK::RParen, "')'");
    if (match(TK::Arrow)) fn->retType = parseType();
    skipWhereClause();
    if (at(TK::LBrace)) {
        fn->body = parseBlock();
    } else if (!at(TK::Semi) && !at(TK::KwFn) && !at(TK::RBrace) && !isEnd()) {
        // 特征中省略方法体的声明
        match(TK::Semi);
    }
    Decl d;
    d.kind = DeclKind::Fn;
    d.loc = loc;
    d.fn = fn;
    return d;
}

Decl Parser::parseStructDecl(bool isPub) {
    SourceLoc loc = here();
    expect(TK::KwStruct, "'结构'");
    auto st = std::make_shared<StructDecl>();
    st->loc = loc;
    st->isPub = isPub;
    if (at(TK::Ident)) st->name = advance().text;
    else diag_.error("李E2007", here(), "结构 之后期望名称");
    st->generics = parseGenericParams();
    expect(TK::LBrace, "'{'");
    while (!isEnd() && !at(TK::RBrace)) {
        if (match(TK::Semi) || match(TK::Comma)) continue;
        StructField f;
        f.loc = here();
        if (at(TK::Ident)) f.name = advance().text;
        else { diag_.error("李E2007", here(), "期望字段名"); advance(); continue; }
        expect(TK::Colon, "':'");
        f.type = parseType();
        st->fields.push_back(std::move(f));
        match(TK::Comma);
    }
    expect(TK::RBrace, "'}'");
    Decl d;
    d.kind = DeclKind::Struct;
    d.loc = loc;
    d.structDecl = st;
    return d;
}

Decl Parser::parseEnumDecl(bool isPub) {
    SourceLoc loc = here();
    expect(TK::KwEnum, "'枚举'");
    auto en = std::make_shared<EnumDecl>();
    en->loc = loc;
    en->isPub = isPub;
    if (at(TK::Ident)) en->name = advance().text;
    else diag_.error("李E2008", here(), "枚举 之后期望名称");
    en->generics = parseGenericParams();
    expect(TK::LBrace, "'{'");
    while (!isEnd() && !at(TK::RBrace)) {
        if (match(TK::Comma) || match(TK::Semi)) continue;
        EnumVariantDecl v;
        v.loc = here();
        if (at(TK::Ident)) v.name = advance().text;
        else { diag_.error("李E2008", here(), "期望枚举变体名"); advance(); continue; }
        if (match(TK::LParen)) {
            while (!isEnd() && !at(TK::RParen)) {
                v.fields.push_back(parseType());
                if (!match(TK::Comma)) break;
            }
            expect(TK::RParen, "')'");
        }
        en->variants.push_back(std::move(v));
        match(TK::Comma);
    }
    expect(TK::RBrace, "'}'");
    Decl d;
    d.kind = DeclKind::Enum;
    d.loc = loc;
    d.enumDecl = en;
    return d;
}

Decl Parser::parseTraitDecl(bool isPub) {
    SourceLoc loc = here();
    expect(TK::KwTrait, "'特征'");
    auto tr = std::make_shared<TraitDecl>();
    tr->loc = loc;
    tr->isPub = isPub;
    if (at(TK::Ident)) tr->name = advance().text;
    else diag_.error("李E2009", here(), "特征 之后期望名称");
    parseGenericParams();
    // 可选继承：特征 A: B + C
    if (match(TK::Colon)) {
        while (!isEnd() && !at(TK::LBrace)) advance();
    }
    expect(TK::LBrace, "'{'");
    while (!isEnd() && !at(TK::RBrace)) {
        if (match(TK::Semi) || match(TK::Comma)) continue;
        if (at(TK::KwType) || at(TK::KwConst)) { skipTraitMemberItem(); continue; }
        if (at(TK::KwFn)) {
            Decl md = parseFnDecl(false, false, false);
            if (md.fn) tr->methods.push_back(std::move(*md.fn));
            continue;
        }
        advance();
    }
    expect(TK::RBrace, "'}'");
    Decl d;
    d.kind = DeclKind::Trait;
    d.loc = loc;
    d.traitDecl = tr;
    return d;
}

Decl Parser::parseImplDecl() {
    SourceLoc loc = here();
    expect(TK::KwImpl, "'实现'");
    auto im = std::make_shared<ImplDecl>();
    im->loc = loc;
    std::string first;
    if (at(TK::Ident)) first = advance().text;
    else if (at(TK::KwSelf)) first = advance().text;
    else diag_.error("李E2009", here(), "'实现' 之后期望类型或特征名");
    // 解析实现块上的泛型参数，例如 实现 盒<T> { ... }
    im->generics = parseGenericParams();
    if (match(TK::KwAs)) {
        im->traitName = first;
        if (at(TK::Ident)) im->typeName = advance().text;
        else if (at(TK::KwSelf)) im->typeName = advance().text;
        else diag_.error("李E2009", here(), "'为' 之后期望类型名");
    } else {
        im->typeName = first;
    }
    expect(TK::LBrace, "'{'");
    while (!isEnd() && !at(TK::RBrace)) {
        if (match(TK::Semi) || match(TK::Comma)) continue;
        if (at(TK::KwType) || at(TK::KwConst)) { skipTraitMemberItem(); continue; }
        if (at(TK::KwFn)) {
            Decl md = parseFnDecl(false, false, false);
            if (md.fn) im->methods.emplace_back(std::move(*md.fn));
            continue;
        }
        advance();
    }
    expect(TK::RBrace, "'}'");
    Decl d;
    d.kind = DeclKind::Impl;
    d.loc = loc;
    d.implDecl = im;
    return d;
}

Decl Parser::parseImportDecl(bool reexport) {
    SourceLoc loc = here();
    expect(TK::KwImport, "'导入'");
    auto imp = std::make_shared<ImportDecl>();
    imp->loc = loc;
    imp->reexport = reexport;
    if (at(TK::Ident)) imp->path.push_back(advance().text);
    while (match(TK::Dot)) {
        if (at(TK::Ident)) imp->path.push_back(advance().text);
    }
    if (match(TK::Star)) {
        imp->glob = true;
    } else if (match(TK::LBrace)) {
        while (!isEnd() && !at(TK::RBrace)) {
            if (at(TK::Ident)) {
                std::string n = advance().text;
                if (match(TK::KwAs)) {
                    if (at(TK::Ident)) n += ":" + advance().text;
                }
                imp->names.push_back(n);
            } else if (!match(TK::Comma)) {
                advance();
            }
            match(TK::Comma);
        }
        expect(TK::RBrace, "'}'");
    } else if (match(TK::KwAs)) {
        if (at(TK::Ident)) imp->alias = advance().text;
    }
    match(TK::Semi);
    Decl d;
    d.kind = DeclKind::Import;
    d.loc = loc;
    d.importDecl = imp;
    return d;
}

ModuleAst Parser::parseModule() {
    ModuleAst m;
    parseTopLevel(m);
    return m;
}

// ------------------------- 语句与块 -------------------------

std::unique_ptr<BlockExpr> Parser::parseBlock() {
    SourceLoc loc = here();
    expect(TK::LBrace, "'{'");
    auto blk = std::make_unique<BlockExpr>(loc);
    while (!isEnd() && !at(TK::RBrace)) {
        if (match(TK::Semi) || match(TK::Comma)) continue;
        size_t before = pos_;
        StmtPtr st = parseStmt();
        if (!st) { if (pos_ == before) advance(); continue; }
        blk->stmts.push_back(std::move(st));
        if (pos_ == before) advance();
    }
    expect(TK::RBrace, "'}'");
    // 块末尾的表达式作为尾表达式返回；赋值语句不产生值
    if (!blk->stmts.empty() && blk->stmts.back()->kind == Stmt::Kind::Expr) {
        auto* es = static_cast<ExprStmt*>(blk->stmts.back().get());
        if (es->expr && es->expr->kind != Expr::Kind::Assign) {
            blk->tail = std::move(es->expr);
            blk->stmts.pop_back();
        }
    }
    return blk;
}

std::unique_ptr<BlockExpr> Parser::parseBlockAsExpr() {
    return parseBlock();
}

StmtPtr Parser::parseStmt() {
    SourceLoc loc = here();
    if (at(TK::KwUnsafe) && peek(1).kind == TK::LBrace) {
        // 不安全块：当前核心按普通块执行，不关闭边界检查（见文档中的实现边界）
        advance();
        ExprPtr blk = parseBlockAsExpr();
        return std::make_unique<ExprStmt>(loc, std::move(blk));
    }
    if (at(TK::KwLet) || at(TK::KwConst)) {
        bool isConst = false;
        if (at(TK::KwConst)) { isConst = true; advance(); }
        else advance(); // let
        auto st = std::make_unique<LetStmt>(loc);
        st->isConst = isConst;
        for (int i = 0; i < 4; ++i) {
            if (match(TK::KwMut)) { st->mutable_ = true; continue; }
            if (match(TK::KwConst)) { st->isConst = true; continue; }
            if (atIdent("遮蔽")) { advance(); st->isShadow = true; continue; }
            break;
        }
        if (at(TK::Ident)) st->name = advance().text;
        else if (at(TK::KwSelf)) { st->name = advance().text; }
        else diag_.error("李E2004", here(), "变量声明期望变量名");
        if (match(TK::Colon)) st->type = parseType();
        if (match(TK::Eq)) st->init = parseExpr();
        // 若类型注解为 可变函数 / 消费函数，同步闭包类别
        if (st->init && st->init->kind == Expr::Kind::Closure && st->type) {
            auto* cl = static_cast<ClosureExpr*>(st->init.get());
            if (st->type->name == "可变函数") cl->closureKind = ClosureKind::FnMut;
            else if (st->type->name == "消费函数") cl->closureKind = ClosureKind::FnOnce;
        }
        match(TK::Semi);
        return st;
    }
    if (at(TK::KwReturn)) {
        advance();
        auto st = std::make_unique<ReturnStmt>(loc, nullptr);
        if (!at(TK::RBrace) && !at(TK::Semi) && !isEnd()) {
            st->value = parseExpr();
        }
        match(TK::Semi);
        return st;
    }
    if (at(TK::KwWhile)) {
        advance();
        auto st = std::make_unique<WhileStmt>(loc);
        bool saved = allowStructLit_;
        allowStructLit_ = false;
        st->cond = parseExpr();
        allowStructLit_ = saved;
        st->body = parseBlock();
        return st;
    }
    if (at(TK::KwLoop)) {
        advance();
        auto st = std::make_unique<LoopStmt>(loc);
        st->body = parseBlock();
        return st;
    }
    if (at(TK::KwFor)) {
        advance();
        auto st = std::make_unique<ForStmt>(loc);
        if (at(TK::Ident)) { st->varLoc = here(); st->varName = advance().text; }
        else diag_.error("李E2004", here(), "'对' 之后期望循环变量名");
        expect(TK::KwIn, "'在'");
        bool saved = allowStructLit_;
        allowStructLit_ = false;
        st->iterable = parseExpr();
        allowStructLit_ = saved;
        st->body = parseBlock();
        return st;
    }
    if (at(TK::KwBreak)) { advance(); match(TK::Semi); return std::make_unique<BreakStmt>(loc); }
    if (at(TK::KwContinue)) { advance(); match(TK::Semi); return std::make_unique<ContinueStmt>(loc); }

    ExprPtr e = parseExpr();
    match(TK::Semi);
    if (!e) return nullptr;
    return std::make_unique<ExprStmt>(loc, std::move(e));
}

// ------------------------- 表达式 -------------------------

ExprPtr Parser::parseExpressionOnly() {
    return parseExpr();
}

ExprPtr Parser::parseExpr() {
    return parseAssign();
}

bool Parser::assignOpOf(const Token& t, AssignOp& op) {
    switch (t.kind) {
        case TK::Eq: op = AssignOp::Assign; return true;
        case TK::PlusEq: op = AssignOp::Add; return true;
        case TK::MinusEq: op = AssignOp::Sub; return true;
        case TK::StarEq: op = AssignOp::Mul; return true;
        case TK::SlashEq: op = AssignOp::Div; return true;
        case TK::PercentEq: op = AssignOp::Mod; return true;
        case TK::AmpEq: op = AssignOp::BitAnd; return true;
        case TK::PipeEq: op = AssignOp::BitOr; return true;
        case TK::CaretEq: op = AssignOp::BitXor; return true;
        case TK::ShlEq: op = AssignOp::Shl; return true;
        case TK::ShrEq: op = AssignOp::Shr; return true;
        default: return false;
    }
}

ExprPtr Parser::parseAssign() {
    ExprPtr left = parseBinary(0);
    AssignOp op;
    if (assignOpOf(peek(), op)) {
        SourceLoc loc = peek().loc;
        advance();
        ExprPtr value = parseAssign();
        return std::make_unique<AssignExpr>(loc, op, std::move(left), std::move(value));
    }
    return left;
}

int Parser::binaryPrec(const Token& t, BinOp& op) {
    switch (t.kind) {
        case TK::KwOr: case TK::PipePipe: op = BinOp::Or; return 1;
        case TK::KwAnd: case TK::AndAnd: op = BinOp::And; return 2;
        case TK::EqEq: op = BinOp::Eq; return 3;
        case TK::NotEq: op = BinOp::Ne; return 3;
        case TK::Lt: op = BinOp::Lt; return 3;
        case TK::Le: op = BinOp::Le; return 3;
        case TK::Gt: op = BinOp::Gt; return 3;
        case TK::Ge: op = BinOp::Ge; return 3;
        case TK::Pipe: op = BinOp::BitOr; return 4;
        case TK::Caret: op = BinOp::BitXor; return 5;
        case TK::Amp: op = BinOp::BitAnd; return 6;
        case TK::Shl: op = BinOp::Shl; return 7;
        case TK::Shr: op = BinOp::Shr; return 7;
        case TK::Plus: op = BinOp::Add; return 8;
        case TK::Minus: op = BinOp::Sub; return 8;
        case TK::Star: op = BinOp::Mul; return 9;
        case TK::Slash: op = BinOp::Div; return 9;
        case TK::Percent: op = BinOp::Mod; return 9;
        default: return -1;
    }
}

ExprPtr Parser::parseBinary(int minPrec) {
    ExprPtr left = parseCast();
    for (;;) {
        BinOp op;
        int prec = binaryPrec(peek(), op);
        if (prec < 0 || prec < minPrec) break;
        SourceLoc loc = peek().loc;
        advance();
        ExprPtr right = parseBinary(prec + 1);
        left = std::make_unique<BinaryExpr>(loc, op, std::move(left), std::move(right));
    }
    return left;
}

ExprPtr Parser::parseUnary() {
    SourceLoc loc = here();
    TK k = peek().kind;
    if (k == TK::Minus || k == TK::Bang || k == TK::Tilde) {
        advance();
        ExprPtr operand = parseUnary();
        UnaryOp op = UnaryOp::Neg;
        if (k == TK::Bang) op = UnaryOp::Not;
        else if (k == TK::Tilde) op = UnaryOp::BitNot;
        return std::make_unique<UnaryExpr>(loc, op, std::move(operand));
    }
    return parsePostfix();
}

bool Parser::parseCastKeyword(CastKind& kind, SourceLoc& loc) {
    loc = peek().loc;
    if (at(TK::KwAs)) { advance(); kind = CastKind::Convert; return true; }
    if (peek().kind == TK::Ident) {
        const std::string& s = peek().text;
        if (s == "转为") { advance(); kind = CastKind::Convert; return true; }
        if (s == "扩展为") { advance(); kind = CastKind::Extend; return true; }
        if (s == "截断为") { advance(); kind = CastKind::Truncate; return true; }
        if (s == "检查转为") { advance(); kind = CastKind::Check; return true; }
        if (s == "尝试转换") { advance(); kind = CastKind::Try; return true; }
    }
    return false;
}

ExprPtr Parser::parseCast() {
    // 优先级：后缀 > 一元 > 转换 > 乘除，符合规格第 1/2/3 层定义
    ExprPtr e = parseUnary();
    for (;;) {
        CastKind kind;
        SourceLoc loc;
        if (!parseCastKeyword(kind, loc)) break;
        TypePtr t = parseType();
        e = std::make_unique<CastExpr>(loc, kind, std::move(e), std::move(t));
    }
    return e;
}

std::vector<ExprPtr> Parser::parseArgList() {
    std::vector<ExprPtr> args;
    expect(TK::LParen, "'('");
    while (!isEnd() && !at(TK::RParen)) {
        args.push_back(parseExpr());
        if (!match(TK::Comma)) break;
    }
    expect(TK::RParen, "')'");
    return args;
}

bool Parser::looksLikeStructLit() const {
    // 调用时类型名 Ident 已被消费：peek(0) 为 '{'，peek(1) 为字段名或 '}'
    const Token& lbrace = peek(0);
    if (lbrace.kind != TK::LBrace) return false;
    const Token& after = peek(1);
    if (after.kind == TK::RBrace) return true;
    if (after.kind == TK::Ident && peek(2).kind == TK::Colon) return true;
    return false;
}

void Parser::parseStructLitFields(StructLitExpr& node) {
    expect(TK::LBrace, "'{'");
    while (!isEnd() && !at(TK::RBrace)) {
        if (match(TK::Comma)) continue;
        if (!at(TK::Ident)) {
            diag_.error("李E2011", here(), "结构体字面量期望字段名");
            advance();
            continue;
        }
        Token nameTok = advance();
        expect(TK::Colon, "':'");
        ExprPtr val = parseExpr();
        node.fieldNames.push_back({nameTok.text, nameTok.loc});
        node.fieldValues.push_back(std::move(val));
        match(TK::Comma);
    }
    expect(TK::RBrace, "'}'");
}

ExprPtr Parser::parsePostfix() {
    ExprPtr e = parsePrimary();
    for (;;) {
        SourceLoc loc = here();
        if (at(TK::LParen)) {
            auto call = std::make_unique<CallExpr>(loc);
            call->callee = std::move(e);
            call->args = parseArgList();
            e = std::move(call);
            continue;
        }
        if (match(TK::Dot)) {
            if (!at(TK::Ident) && !at(TK::KwSelf) && !at(TK::KwType)) {
                diag_.error("李E2001", here(), "'.' 之后期望字段或方法名");
                break;
            }
            Token nameTok = advance();
            // 模块限定结构体字面量：别名.结构 { ... }
            if (allowStructLit_ && e->kind == Expr::Kind::Ident && looksLikeStructLit()) {
                auto sl = std::make_unique<StructLitExpr>(loc);
                sl->moduleAlias = static_cast<IdentExpr*>(e.get())->name;
                sl->typeName = nameTok.text;
                sl->typeLoc = nameTok.loc;
                parseStructLitFields(*sl);
                e = std::move(sl);
                continue;
            }
            if (at(TK::LParen)) {
                auto mc = std::make_unique<MethodCallExpr>(loc);
                mc->receiver = std::move(e);
                mc->method = nameTok.text;
                mc->methodLoc = nameTok.loc;
                mc->args = parseArgList();
                e = std::move(mc);
            } else {
                auto fe = std::make_unique<FieldExpr>(loc);
                fe->object = std::move(e);
                fe->field = nameTok.text;
                fe->fieldLoc = nameTok.loc;
                e = std::move(fe);
            }
            continue;
        }
        if (match(TK::LBracket)) {
            auto ix = std::make_unique<IndexExpr>(loc);
            ix->object = std::move(e);
            if (match(TK::DotDot)) {
                ix->isRange = true;
                if (!at(TK::RBracket)) ix->end = parseExpr();
            } else {
                ExprPtr first = parseExpr();
                if (match(TK::DotDot)) {
                    ix->isRange = true;
                    ix->start = std::move(first);
                    if (!at(TK::RBracket)) ix->end = parseExpr();
                } else {
                    ix->index = std::move(first);
                }
            }
            expect(TK::RBracket, "']'");
            e = std::move(ix);
            continue;
        }
        if (at(TK::Question)) {
            advance();
            e = std::make_unique<TryExpr>(loc, std::move(e));
            continue;
        }
        break;
    }
    return e;
}

ExprPtr Parser::parseClosure() {
    SourceLoc loc = here();
    auto cl = std::make_unique<ClosureExpr>(loc);
    if (match(TK::PipePipe)) {
        // 无参数闭包
    } else {
        expect(TK::Pipe, "'|'");
        while (!isEnd() && !at(TK::Pipe)) {
            Param p;
            p.loc = here();
            if (at(TK::Ident)) p.name = advance().text;
            else { diag_.error("李E2004", here(), "闭包参数期望名称"); advance(); continue; }
            if (match(TK::Colon)) p.type = parseType();
            cl->params.push_back(std::move(p));
            if (!match(TK::Comma)) break;
        }
        expect(TK::Pipe, "'|'");
    }
    if (match(TK::Arrow)) cl->retType = parseType();
    if (at(TK::LBrace)) {
        cl->body = parseBlock();
    } else {
        cl->body = parseExpr();
    }
    return cl;
}

ExprPtr Parser::parseIf() {
    SourceLoc loc = here();
    expect(TK::KwIf, "'如果'");
    auto node = std::make_unique<IfExpr>(loc);
    bool saved = allowStructLit_;
    allowStructLit_ = false;
    node->cond = parseExpr();
    allowStructLit_ = saved;
    node->thenBranch = parseBlock();
    if (match(TK::KwElse)) {
        if (at(TK::KwIf)) node->elseBranch = parseIf();
        else node->elseBranch = parseBlock();
    }
    return node;
}

PatPtr Parser::parsePattern() {
    return parseOrPattern();
}

PatPtr Parser::parseOrPattern() {
    PatPtr first = parseBindPattern();
    std::vector<PatPtr> subs;
    while (match(TK::Pipe)) {
        subs.push_back(parseBindPattern());
    }
    if (subs.empty()) return first;
    auto node = std::make_unique<Pattern>();
    node->kind = Pattern::Kind::Or;
    node->loc = first ? first->loc : here();
    node->sub.push_back(std::move(first));
    for (auto& s : subs) node->sub.push_back(std::move(s));
    return node;
}

PatPtr Parser::parseBindPattern() {
    if (at(TK::Ident) && peek(1).kind == TK::At) {
        SourceLoc loc = here();
        std::string name = advance().text;
        advance(); // @
        auto node = std::make_unique<Pattern>();
        node->kind = Pattern::Kind::Binding;
        node->loc = loc;
        node->name = name;
        node->inner = parseBindPattern();
        return node;
    }
    return parsePrimaryPattern();
}

PatPtr Parser::parsePrimaryPattern() {
    SourceLoc loc = here();
    if (at(TK::Underscore)) {
        advance();
        auto p = std::make_unique<Pattern>();
        p->kind = Pattern::Kind::Wildcard;
        p->loc = loc;
        return p;
    }
    if (at(TK::Int) || at(TK::Float) || at(TK::Char) || at(TK::String) ||
        at(TK::KwTrue) || at(TK::KwFalse) || at(TK::Minus)) {
        auto p = std::make_unique<Pattern>();
        p->kind = Pattern::Kind::Literal;
        p->loc = loc;
        if (at(TK::Minus)) {
            advance();
            Token n = advance();
            auto inner = std::make_unique<UnaryExpr>(loc, UnaryOp::Neg,
                std::make_unique<IntLitExpr>(n.loc, n.intVal));
            p->literal = std::move(inner);
        } else {
            Token t = advance();
            if (t.kind == TK::Int) p->literal = std::make_unique<IntLitExpr>(t.loc, t.intVal);
            else if (t.kind == TK::Float) p->literal = std::make_unique<FloatLitExpr>(t.loc, t.floatVal);
            else if (t.kind == TK::Char) p->literal = std::make_unique<CharLitExpr>(t.loc, t.charVal);
            else if (t.kind == TK::String) p->literal = std::make_unique<TextLitExpr>(t.loc, t.strVal);
            else if (t.kind == TK::KwTrue) p->literal = std::make_unique<BoolLitExpr>(t.loc, true);
            else p->literal = std::make_unique<BoolLitExpr>(t.loc, false);
        }
        return p;
    }
    if (at(TK::Ident)) {
        Token nameTok = advance();
        // 模块限定枚举模式：别名.枚举.变体
        if (at(TK::Dot) && peek(1).kind == TK::Ident && peek(2).kind == TK::Dot &&
            peek(3).kind == TK::Ident) {
            advance();
            std::string enumName = advance().text;
            advance();
            auto p = std::make_unique<Pattern>();
            p->kind = Pattern::Kind::Variant;
            p->loc = loc;
            p->moduleAlias = nameTok.text;
            p->enumName = enumName;
            p->name = advance().text;
            if (match(TK::LParen)) {
                while (!isEnd() && !at(TK::RParen)) {
                    p->sub.push_back(parsePattern());
                    if (!match(TK::Comma)) break;
                }
                expect(TK::RParen, "')'");
            }
            return p;
        }
        if (nameTok.text == "无" && !at(TK::LParen)) {
            auto p = std::make_unique<Pattern>();
            p->kind = Pattern::Kind::Variant;
            p->loc = loc;
            p->enumName = "选项";
            p->name = "无";
            return p;
        }
        if (at(TK::LParen)) {
            auto p = std::make_unique<Pattern>();
            p->kind = Pattern::Kind::Variant;
            p->loc = loc;
            p->name = nameTok.text;
            advance();
            while (!isEnd() && !at(TK::RParen)) {
                p->sub.push_back(parsePattern());
                if (!match(TK::Comma)) break;
            }
            expect(TK::RParen, "')'");
            return p;
        }
        // 模块限定枚举模式：别名.枚举.变体(...)
        if (at(TK::Dot) && peek(1).kind == TK::Ident && peek(2).kind == TK::Dot &&
            peek(3).kind == TK::Ident) {
            advance();
            std::string enumName = advance().text;
            advance();
            auto p = std::make_unique<Pattern>();
            p->kind = Pattern::Kind::Variant;
            p->loc = loc;
            p->moduleAlias = nameTok.text;
            p->enumName = enumName;
            p->name = advance().text;
            if (match(TK::LParen)) {
                while (!isEnd() && !at(TK::RParen)) {
                    p->sub.push_back(parsePattern());
                    if (!match(TK::Comma)) break;
                }
                expect(TK::RParen, "')'");
            }
            return p;
        }
        // 模块限定结构模式：别名.结构 { 字段... }
        if (at(TK::Dot) && peek(1).kind == TK::Ident && peek(2).kind == TK::LBrace) {
            advance();
            Token structTok = advance();
            auto p = std::make_unique<Pattern>();
            p->kind = Pattern::Kind::Struct;
            p->loc = loc;
            p->moduleAlias = nameTok.text;
            p->name = structTok.text;
            advance(); // '{'
            while (!isEnd() && !at(TK::RBrace)) {
                if (match(TK::Comma)) continue;
                if (match(TK::DotDot)) { p->hasRest = true; match(TK::Comma); continue; }
                if (at(TK::Ident)) {
                    Token fn = advance();
                    expect(TK::Colon, "':'");
                    p->fields.push_back({fn.text, parsePattern()});
                } else {
                    advance();
                }
                match(TK::Comma);
            }
            expect(TK::RBrace, "'}'");
            return p;
        }
        if (at(TK::Dot)) {
            advance();
            auto p = std::make_unique<Pattern>();
            p->kind = Pattern::Kind::Variant;
            p->loc = loc;
            p->enumName = nameTok.text;
            if (at(TK::Ident)) p->name = advance().text;
            else diag_.error("李E2001", here(), "'.' 之后期望枚举变体名");
            if (match(TK::LParen)) {
                while (!isEnd() && !at(TK::RParen)) {
                    p->sub.push_back(parsePattern());
                    if (!match(TK::Comma)) break;
                }
                expect(TK::RParen, "')'");
            }
            return p;
        }
        if (at(TK::LBrace)) {
            auto p = std::make_unique<Pattern>();
            p->kind = Pattern::Kind::Struct;
            p->loc = loc;
            p->name = nameTok.text;
            advance();
            while (!isEnd() && !at(TK::RBrace)) {
                if (match(TK::Comma)) continue;
                if (match(TK::DotDot)) { p->hasRest = true; match(TK::Comma); continue; }
                if (at(TK::Ident)) {
                    Token fn = advance();
                    expect(TK::Colon, "':'");
                    p->fields.push_back({fn.text, parsePattern()});
                } else {
                    advance();
                }
                match(TK::Comma);
            }
            expect(TK::RBrace, "'}'");
            return p;
        }
        auto p = std::make_unique<Pattern>();
        p->kind = Pattern::Kind::Binding;
        p->loc = loc;
        p->name = nameTok.text;
        return p;
    }
    diag_.error("李E2012", loc, "期望模式，但遇到 " + describe(peek()));
    auto p = std::make_unique<Pattern>();
    p->kind = Pattern::Kind::Wildcard;
    p->loc = loc;
    if (!at(TK::RBrace) && !at(TK::FatArrow) && !isEnd()) advance();
    return p;
}

ExprPtr Parser::parseMatch() {
    SourceLoc loc = here();
    expect(TK::KwMatch, "'匹配'");
    auto node = std::make_unique<MatchExpr>(loc);
    bool saved = allowStructLit_;
    allowStructLit_ = false;
    node->scrutinee = parseExpr();
    allowStructLit_ = saved;
    expect(TK::LBrace, "'{'");
    while (!isEnd() && !at(TK::RBrace)) {
        if (match(TK::Comma) || match(TK::Semi)) continue;
        MatchArm arm;
        arm.loc = here();
        arm.pattern = parsePattern();
        if (match(TK::KwIf)) {
            bool saved2 = allowStructLit_;
            allowStructLit_ = false;
            arm.guard = parseExpr();
            allowStructLit_ = saved2;
        }
        expect(TK::FatArrow, "'=>'");
        if (at(TK::LBrace)) arm.body = parseBlock();
        else arm.body = parseExpr();
        node->arms.push_back(std::move(arm));
        match(TK::Comma);
        match(TK::Semi);
    }
    expect(TK::RBrace, "'}'");
    return node;
}

void Parser::validateFormatSpec(const std::string& spec, SourceLoc loc) {
    // 逐个检查 "键" 或 "键=值" 项，白名单之外的键在编译期报错
    size_t i = 0;
    auto trim = [](const std::string& s) {
        size_t a = 0, b = s.size();
        while (a < b && (s[a] == ' ' || s[a] == '\t')) ++a;
        while (b > a && (s[b - 1] == ' ' || s[b - 1] == '\t')) --b;
        return s.substr(a, b - a);
    };
    while (i <= spec.size()) {
        size_t comma = spec.find(',', i);
        std::string item = trim(spec.substr(i, comma == std::string::npos ? std::string::npos : comma - i));
        if (!item.empty()) {
            size_t eq = item.find('=');
            std::string key = trim(eq == std::string::npos ? item : item.substr(0, eq));
            std::string val = eq == std::string::npos ? "" : trim(item.substr(eq + 1));
            bool ok = true;
            if (key == "宽度" || key == "精度") {
                ok = !val.empty();
                for (char c : val) if (c < '0' || c > '9') ok = false;
            } else if (key == "对齐") {
                ok = (val == "左" || val == "右" || val == "中");
            } else if (key == "进制") {
                ok = (val == "二" || val == "二进制" || val == "八" || val == "八进制" ||
                      val == "十" || val == "十进制" || val == "十六" || val == "十六进制");
            } else if (key == "填充") {
                ok = !val.empty() && utf8Length(val) == 1;
            } else if (key == "符号") {
                ok = (val == "+" || val == "-" || val == "加号" || val == "默认");
            } else if (key == "零填充") {
                ok = val.empty() || val == "真" || val == "假" || val == "true" || val == "false";
            } else if (key == "调试") {
                ok = val.empty() || val == "真" || val == "假" || val == "true" || val == "false";
            } else {
                diag_.error("李E2005", loc, "未知的格式说明符 '" + key + "'",
                            "允许的说明符：宽度、精度、对齐、进制、填充、符号、零填充、调试");
                ok = false;
            }
            if (!ok && key == "对齐") {
                diag_.error("李E2005", loc, "对齐方式 '" + val + "' 无效，可选：左、右、中");
            } else if (!ok && key == "进制") {
                diag_.error("李E2005", loc, "进制 '" + val + "' 无效，可选：二、八、十、十六进制");
            } else if (!ok && key == "宽度") {
                diag_.error("李E2005", loc, "宽度 '" + val + "' 必须是非负整数");
            } else if (!ok && key == "精度") {
                diag_.error("李E2005", loc, "精度 '" + val + "' 必须是非负整数");
            } else if (!ok && (key == "填充" || key == "符号" || key == "零填充" || key == "调试")) {
                diag_.error("李E2005", loc, "格式说明符 '" + key + "' 的值 '" + val + "' 无效");
            }
        }
        if (comma == std::string::npos) break;
        i = comma + 1;
    }
}

ExprPtr Parser::parseSubExpression(const std::string& src, SourceLoc base) {
    Lexer lx(src, diag_);
    auto toks = lx.scanAll();
    // 插值内的子表达式沿用外层字符串位置，保证诊断行号指向真实源码行
    for (auto& tk : toks) tk.loc = base;
    Parser sub(std::move(toks), diag_);
    return sub.parseExpressionOnly();
}

ExprPtr Parser::parseFormatString(const Token& tok) {
    auto node = std::make_unique<FormatStrExpr>(tok.loc);
    const std::string& raw = tok.strVal;
    std::string literal;
    auto flushLiteral = [&]() {
        if (literal.empty()) return;
        FormatPart part;
        part.isExpr = false;
        part.text = literal;
        part.loc = tok.loc;
        node->parts.push_back(std::move(part));
        literal.clear();
    };
    size_t i = 0;
    bool hasExpr = false;
    while (i < raw.size()) {
        char c = raw[i];
        if (c == '\x01') { literal.push_back('{'); ++i; continue; }
        if (c == '\x02') { literal.push_back('}'); ++i; continue; }
        if (c == '{') {
            if (i + 1 < raw.size() && raw[i + 1] == '{') { literal.push_back('{'); i += 2; continue; }
            // 查找匹配的 '}'：跳过字符串字面量与嵌套的花括号/圆括号/方括号
            size_t j = i + 1;
            int depth = 1;
            char quote = 0;
            bool escaped = false;
            size_t close = std::string::npos;
            size_t topColon = std::string::npos;
            for (; j < raw.size(); ++j) {
                char ch = raw[j];
                if (quote != 0) {
                    if (escaped) { escaped = false; continue; }
                    if (ch == '\\') { escaped = true; continue; }
                    if (ch == quote) quote = 0;
                    continue;
                }
                if (ch == '"' || ch == '\'') { quote = ch; continue; }
                if (ch == '{' || ch == '(' || ch == '[') { ++depth; continue; }
                if (ch == ')' || ch == ']') { --depth; continue; }
                if (ch == '}') {
                    --depth;
                    if (depth == 0) { close = j; break; }
                    continue;
                }
                if (ch == ':' && depth == 1 && topColon == std::string::npos) topColon = j;
            }
            if (close == std::string::npos) {
                diag_.error("李E2006", tok.loc, "格式字符串中的 '{' 缺少匹配的 '}'");
                break;
            }
            flushLiteral();
            std::string content = raw.substr(i + 1, close - i - 1);
            std::string exprSrc = content;
            std::string spec;
            size_t colon = std::string::npos;
            if (topColon != std::string::npos) {
                colon = topColon - (i + 1);
            }
            if (colon != std::string::npos) {
                exprSrc = content.substr(0, colon);
                spec = content.substr(colon + 1);
                size_t a = 0, b = spec.size();
                while (a < b && (spec[a] == ' ' || spec[a] == '\t')) ++a;
                while (b > a && (spec[b - 1] == ' ' || spec[b - 1] == '\t')) --b;
                spec = spec.substr(a, b - a);
                validateFormatSpec(spec, tok.loc);
            }
            FormatPart part;
            part.isExpr = true;
            part.loc = tok.loc;
            part.spec = spec;
            part.expr = parseSubExpression(exprSrc, tok.loc);
            node->parts.push_back(std::move(part));
            hasExpr = true;
            i = close + 1;
            continue;
        }
        if (c == '}') {
            if (i + 1 < raw.size() && raw[i + 1] == '}') { literal.push_back('}'); i += 2; continue; }
            diag_.error("李E2006", tok.loc, "格式字符串中出现未转义的 '}'",
                        "字面花括号请写为 '}}'");
            ++i;
            continue;
        }
        literal.push_back(c);
        ++i;
    }
    flushLiteral();
    if (!hasExpr) {
        // 纯文本直接降级为文本字面量
        std::string text;
        for (const auto& p : node->parts) if (!p.isExpr) text += p.text;
        return std::make_unique<TextLitExpr>(tok.loc, text);
    }
    // 合并相邻文本片段可选；此处保持原样
    return node;
}

ExprPtr Parser::parsePrimary() {
    SourceLoc loc = here();
    const Token& t = peek();
    switch (t.kind) {
        case TK::Int: { Token tk = advance(); return std::make_unique<IntLitExpr>(loc, tk.intVal); }
        case TK::Float: { Token tk = advance(); return std::make_unique<FloatLitExpr>(loc, tk.floatVal); }
        case TK::KwTrue: advance(); return std::make_unique<BoolLitExpr>(loc, true);
        case TK::KwFalse: advance(); return std::make_unique<BoolLitExpr>(loc, false);
        case TK::Char: { Token tk = advance(); return std::make_unique<CharLitExpr>(loc, tk.charVal); }
        case TK::String: { Token tk = advance(); return parseFormatString(tk); }
        case TK::KwSelf: advance(); return std::make_unique<IdentExpr>(loc, "自身");
        case TK::Ident: {
            Token tk = advance();
            if (tk.text == "无" || tk.text == "none" || tk.text == "None") {
                return std::make_unique<NoneLitExpr>(loc);
            }
            if (allowStructLit_ && looksLikeStructLit()) {
                auto node = std::make_unique<StructLitExpr>(loc);
                node->typeName = tk.text;
                node->typeLoc = tk.loc;
                parseStructLitFields(*node);
                return node;
            }
            return std::make_unique<IdentExpr>(loc, tk.text);
        }
        case TK::LParen: {
            advance();
            if (match(TK::RParen)) {
                // 单元字面量以空块表示
                return std::make_unique<BlockExpr>(loc);
            }
            ExprPtr inner = parseExpr();
            expect(TK::RParen, "')'");
            return inner;
        }
        case TK::LBracket: {
            advance();
            auto node = std::make_unique<ListLitExpr>(loc);
            while (!isEnd() && !at(TK::RBracket)) {
                node->elements.push_back(parseExpr());
                if (!match(TK::Comma)) break;
            }
            expect(TK::RBracket, "']'");
            return node;
        }
        case TK::LBrace:
            return parseBlock();
        case TK::KwIf:
            return parseIf();
        case TK::KwMatch:
            return parseMatch();
        case TK::Pipe:
        case TK::PipePipe:
            return parseClosure();
        case TK::KwUnsafe: {
            advance();
            if (at(TK::LBrace)) return parseBlock();
            diag_.error("李E2002", here(), "'不安全' 期望代码块 '{'");
            return std::make_unique<BlockExpr>(loc);
        }
        default: break;
    }
    diag_.error("李E2001", loc, "期望表达式，但遇到 " + describe(t));
    // 错误恢复：至少前进一步，避免在孤立标点处死循环
    if (!isEnd() && !at(TK::RBrace) && !at(TK::RParen) && !at(TK::RBracket)) {
        advance();
    }
    return std::make_unique<IntLitExpr>(loc, 0);
}

// ------------------------- 类型 -------------------------

bool Parser::closeAngle() {
    if (at(TK::Gt)) { advance(); return true; }
    if (at(TK::Shr)) {
        // 将 '>>' 拆成两个 '>' 逐个消费，正确处理嵌套泛型
        toks_[pos_].kind = TK::Gt;
        return true;
    }
    return false;
}

std::vector<TypePtr> Parser::parseTypeArgs() {
    std::vector<TypePtr> args;
    if (!match(TK::Lt)) return args;
    while (!isEnd() && !at(TK::Gt) && !at(TK::Shr)) {
        args.push_back(parseType());
        if (!match(TK::Comma)) break;
    }
    if (!closeAngle()) {
        diag_.error("李E2001", here(), "期望 '>' 结束泛型参数");
    }
    return args;
}

TypePtr Parser::parseType() {
    SourceLoc loc = here();
    // 类型前缀修饰：借用 / 不可变 / 可变 / &
    for (int i = 0; i < 4; ++i) {
        if (at(TK::Amp)) { advance(); continue; }
        if (at(TK::KwMut)) { advance(); continue; }
        if (atIdent("借用") || atIdent("不可变")) { advance(); continue; }
        break;
    }
    if (at(TK::LBracket)) {
        advance();
        auto node = std::make_unique<TypeNode>();
        node->kind = TypeNode::Kind::Array;
        node->loc = loc;
        node->args.push_back(parseType());
        expect(TK::Semi, "';'");
        // 数组长度：整数字面量或常量表达式原文
        std::string lenText;
        if (at(TK::Int)) {
            Token n = advance();
            node->arraySize = n.intVal;
            lenText = n.text;
        } else {
            while (!isEnd() && !at(TK::RBracket)) {
                if (!lenText.empty() && lenText.back() != '(' && lenText.back() != '.')
                    lenText += " ";
                lenText += peek().text;
                advance();
            }
        }
        node->arraySizeText = lenText;
        expect(TK::RBracket, "']'");
        return node;
    }
    if (at(TK::LParen)) {
        advance();
        expect(TK::RParen, "')'");
        auto node = std::make_unique<TypeNode>();
        node->kind = TypeNode::Kind::Named;
        node->name = "无";
        node->loc = loc;
        return node;
    }
    if (at(TK::KwSelf)) {
        advance();
        auto node = std::make_unique<TypeNode>();
        node->kind = TypeNode::Kind::Named;
        node->name = "自身";
        node->loc = loc;
        return node;
    }
    if (!at(TK::Ident)) {
        diag_.error("李E2001", loc, "期望类型，但遇到 " + describe(peek()));
        auto node = std::make_unique<TypeNode>();
        node->name = "未知";
        node->loc = loc;
        return node;
    }
    Token nameTok = advance();
    auto node = std::make_unique<TypeNode>();
    node->loc = loc;
    if (nameTok.text == "函数" || nameTok.text == "可变函数" || nameTok.text == "消费函数") {
        node->kind = TypeNode::Kind::Function;
        node->name = nameTok.text;
        expect(TK::LParen, "'('");
        while (!isEnd() && !at(TK::RParen)) {
            node->args.push_back(parseType());
            if (!match(TK::Comma)) break;
        }
        expect(TK::RParen, "')'");
        if (match(TK::Arrow)) node->ret = parseType();
        return node;
    }
    if (nameTok.text == "动态") {
        node->kind = TypeNode::Kind::Dynamic;
        if (at(TK::Ident)) node->name = advance().text;
        else if (at(TK::KwSelf)) { advance(); node->name = "自身"; }
        return node;
    }
    // 支持路径限定类型 模块.类型
    std::string fullName = nameTok.text;
    while (at(TK::Dot) && peek(1).kind == TK::Ident) {
        advance();
        fullName += "." + advance().text;
    }
    node->kind = TypeNode::Kind::Named;
    node->name = fullName;
    if (at(TK::Lt)) {
        node->args = parseTypeArgs();
        // 若嵌套解析把 '>>' 拆分后刚好消耗完，无需额外处理
    }
    return node;
}

} // namespace li
