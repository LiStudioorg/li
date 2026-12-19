// 语义分析与类型检查：符号表、类型推断、可变性检查、模式穷尽性与诊断建议。
#pragma once

#include "ast.hpp"
#include "builtins.hpp"
#include "common.hpp"
#include <memory>
#include <string>
#include <unordered_map>
#include <vector>

namespace li {

// 语义层的简化类型表示
enum class SK {
    Unknown, Unit, Bool, Int, Float, Char, Text,
    List, Map, Option, Result, Box,
    Struct, Enum, Fn, Dynamic
};

struct SType {
    SK kind = SK::Unknown;
    std::string name;             // Struct / Enum 名称
    std::vector<SType> args;      // 泛型实参 / 函数参数类型
    std::shared_ptr<SType> ret;   // 函数返回类型
    bool literalInt = false;      // 整数字面量标记，可推断为浮点
};

SType makeType(SK k);
SType makeNamed(SK k, const std::string& name);
SType optionOf(const SType& inner);
SType resultOf(const SType& ok, const SType& err);
SType listOf(const SType& elem);
std::string typeToString(const SType& t);

class Sema {
public:
    Sema(ModuleAst& module, DiagEngine& diag);
    void analyze();

    // 供其它阶段查询的类型信息
    std::unordered_map<std::string, SType> typeDecls; // 结构/枚举名 -> 类型
    std::unordered_map<std::string, SType> fnSigs;    // 函数名 -> 函数类型

private:
    ModuleAst& mod_;
    DiagEngine& diag_;

    struct VarInfo {
        SType type;
        bool mutable_ = false;
        bool isConst = false;
        bool used = false;
        SourceLoc loc;
    };

    struct FnContext {
        std::string name;
        SType returnType;
        bool sawReturn = false;
        int loopDepth = 0;
    };

    struct Scope {
        std::unordered_map<std::string, VarInfo> vars;
        SourceLoc loc;
    };

    std::vector<Scope> scopes_;
    std::vector<FnContext> fnStack_;

    struct MethodSig {
        SType ret;
        std::vector<SType> params;
    };
    std::unordered_map<std::string, std::unordered_map<std::string, MethodSig>> methods_;

    // 声明指针与结构字段/枚举变体表
    std::unordered_map<std::string, StructDecl*> structDecls_;
    std::unordered_map<std::string, EnumDecl*> enumDecls_;
    std::unordered_map<std::string, TraitDecl*> traitDecls_;
    std::unordered_map<std::string, std::unordered_map<std::string, MethodSig>> traitMethods_;
    std::unordered_map<std::string, FnDecl*> fnDecls_;
    struct MethodDeclEntry {
        FnDecl* fn = nullptr;
        std::string selfType;
        std::vector<std::string> generics;
    };
    std::vector<MethodDeclEntry> methodDecls_;
    std::unordered_map<std::string, std::unordered_map<std::string, SType>> structFields_;
    std::unordered_map<std::string, std::vector<std::string>> enumVariantOrder_;
    std::unordered_map<std::string, std::unordered_map<std::string, std::vector<SType>>> enumVariants_;
    std::vector<std::unordered_map<std::string, bool>> genericScopes_;
    std::unordered_map<std::string, std::string> selfTypeStack_;

    bool isGenericName(const std::string& name) const;
    void pushGenerics(const std::vector<std::string>& names);
    void popGenerics();
    std::vector<std::string> methodNamesFor(const SType& recv) const;
    void collectPatternVariants(const Pattern* p, const std::string& enumName,
                                std::vector<std::string>& covered, bool& catchAll) const;

    // 声明收集
    void collectDecls();
    SType resolveType(const TypeNode* t, bool selfIsUnknown = false,
                      const std::string& selfTypeName = "");
    SType resolveTypeOrUnknown(const TypePtr& t, const std::string& selfTypeName = "");

    // 语句与表达式检查
    SType checkBlock(BlockExpr* blk, bool createScope);
    void checkStmt(Stmt* st);
    SType checkExpr(Expr* e);
    SType checkPattern(Pattern* p, const SType& scrutinee);

    // 作用域辅助
    void pushScope(SourceLoc loc);
    void popScope();
    VarInfo* lookupVar(const std::string& name);
    bool declareVar(const std::string& name, const VarInfo& info, SourceLoc loc);
    void markUsed(const std::string& name);
    std::vector<std::string> visibleNames() const;

    // 类型辅助
    bool assignable(const SType& expected, const SType& actual) const;
    SType unify(const SType& a, const SType& b);
    void expectAssignable(const SType& expected, const SType& actual, SourceLoc loc,
                          const std::string& context);

    // 内置与函数调用检查
    SType checkCall(CallExpr* call);
    SType checkMethodCall(MethodCallExpr* mc);
    SType builtinReturn(const std::string& name, const std::vector<SType>& args,
                        const std::vector<ExprPtr>& argExprs, SourceLoc loc);
    void checkBuiltinArity(Builtin b, const std::vector<SType>& args,
                           const std::vector<ExprPtr>& argExprs, SourceLoc loc);
    SType builtinMethodReturn(const SType& recv, const std::string& method,
                              const std::vector<SType>& args, SourceLoc loc,
                              bool& handled);

    void checkExhaustive(MatchExpr* m, const SType& scrutinee);
    bool isMutatingFreeIdent(Expr* e) const;
    void checkReadWriteConflict(const std::vector<ExprPtr>& args, SourceLoc loc);
    void collectExprReads(const Expr* e, std::vector<std::string>& out) const;
    void collectPatternAssignedReads(const Pattern* p, std::vector<std::string>& out) const;

    void checkFn(FnDecl& fn, const std::string& selfTypeName);
};

} // namespace li
