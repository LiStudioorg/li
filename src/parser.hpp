// 语法分析器：递归下降 + Pratt 表达式分析，支持中文与英文关键字。
#pragma once

#include "ast.hpp"
#include "lexer.hpp"
#include <vector>

namespace li {

class Parser {
public:
    Parser(std::vector<Token> tokens, DiagEngine& diag);
    // 解析整个模块（顶层声明 + 可执行顶层语句）
    ModuleAst parseModule();
    // 解析单个表达式，主要用于字符串插值与测试
    ExprPtr parseExpressionOnly();

private:
    std::vector<Token> toks_;
    size_t pos_ = 0;
    DiagEngine& diag_;
    bool allowStructLit_ = true;

    const Token& peek(size_t n = 0) const;
    const Token& advance();
    bool at(TK k) const;
    bool atIdent(const char* text) const;
    bool match(TK k);
    Token expect(TK k, const std::string& what);
    std::string describe(const Token& t) const;
    bool isEnd() const { return peek().kind == TK::End; }
    SourceLoc here() const { return peek().loc; }

    // 顶层声明
    void parseTopLevel(ModuleAst& m);
    Decl parseFnDecl(bool isUnsafe, bool isConst, bool isPub);
    Decl parseStructDecl(bool isPub);
    Decl parseEnumDecl(bool isPub);
    Decl parseTraitDecl(bool isPub);
    Decl parseImplDecl();
    Decl parseImportDecl(bool reexport);
    std::vector<std::string> parseGenericParams();
    void skipWhereClause();
    void skipTraitMemberItem();

    // 语句与块
    std::unique_ptr<BlockExpr> parseBlock();
    StmtPtr parseStmt();
    std::unique_ptr<BlockExpr> parseBlockAsExpr();

    // 表达式
    ExprPtr parseExpr();
    ExprPtr parseAssign();
    ExprPtr parseBinary(int minPrec);
    ExprPtr parseUnary();
    ExprPtr parseCast();
    ExprPtr parsePostfix();
    ExprPtr parsePrimary();
    ExprPtr parseIf();
    ExprPtr parseMatch();
    ExprPtr parseClosure();
    ExprPtr parseFormatString(const Token& tok);
    bool looksLikeStructLit() const;
    void parseStructLitFields(StructLitExpr& node);
    std::vector<ExprPtr> parseArgList();
    static int binaryPrec(const Token& t, BinOp& op);
    static bool assignOpOf(const Token& t, AssignOp& op);
    bool parseCastKeyword(CastKind& kind, SourceLoc& loc);

    // 类型
    TypePtr parseType();
    bool closeAngle();
    std::vector<TypePtr> parseTypeArgs();

    // 模式
    PatPtr parsePattern();
    PatPtr parseOrPattern();
    PatPtr parseBindPattern();
    PatPtr parsePrimaryPattern();

    // 插值格式说明符校验
    void validateFormatSpec(const std::string& spec, SourceLoc loc);
    ExprPtr parseSubExpression(const std::string& src, SourceLoc base);
};

} // namespace li
