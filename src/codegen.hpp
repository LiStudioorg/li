// 代码生成：AST -> 线性三地址 IR / 寄存器字节码。
#pragma once

#include "ast.hpp"
#include "common.hpp"
#include "program.hpp"
#include <set>
#include <string>
#include <unordered_map>
#include <vector>

namespace li {

class Codegen {
public:
    Codegen(ModuleAst& module, DiagEngine& diag);
    Program generate();

    // 以下成员供 FnBuild 使用
    ModuleAst& mod;
    DiagEngine& diag;
    Program prog;
    std::unordered_map<std::string, int> typeId;
    std::unordered_map<std::string, const StructDecl*> structInfo;
    std::unordered_map<std::string, std::unordered_map<std::string, int>> enumTag;
    std::unordered_map<std::string, int> fnId;
    std::unordered_map<std::string, std::unordered_map<std::string, int>> methodId;

    int addText(const std::string& s);
    int addFunction(const std::string& name, int paramCount);
    int enumTagOf(const std::string& enumName, const std::string& variant) const;
    std::string resolveVariantEnum(const Pattern* p) const;
    void collectCapturedNames(const Expr* e, bool inClosure, std::set<std::string>& out) const;
    void collectCapturedNamesStmt(const Stmt* s, bool inClosure, std::set<std::string>& out) const;

private:
    struct Task {
        int id = -1;
        const FnDecl* fn = nullptr;
        std::string ownerType;
    };
    std::vector<Task> tasks_;
    void collectTypes();
    void registerFunctions();
};

} // namespace li
