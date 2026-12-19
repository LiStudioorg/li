// 多文件模块加载：解析文件模块、解析导入关系、合并声明并生成依赖哈希。
#pragma once

#include "ast.hpp"
#include "common.hpp"
#include <cstdint>
#include <string>
#include <vector>

namespace li {

struct ProjectLoadResult {
    bool ok = false;
    ModuleAst module;
    uint64_t depHash = 0;
    std::vector<std::string> dependencyPaths;
};

// 从主文件内容出发递归加载全部导入的文件模块，并返回合并后的模块 AST。
// 源文件会注册到诊断引擎，以支持多文件行列与源码片段输出。
ProjectLoadResult loadProject(const std::string& mainPath, const SourceFile& mainSource,
                              DiagEngine& diag);

} // namespace li
