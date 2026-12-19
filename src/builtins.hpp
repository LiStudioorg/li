// 内置函数编号与名称映射，编译器、类型检查器与运行时共用。
#pragma once

#include <string>
#include <unordered_map>

namespace li {

enum class Builtin : int {
    Print = 0,
    DebugPrint,
    Terminate,
    Assert,
    ToText,
    ToDebugText,
    ParseInt,
    ParseFloat,
    Abs,
    Sqrt,
    Floor,
    Ceil,
    Max,
    Min,
    Len,
    ReadFile,
    WriteFile,
    Env,
    Args,
    ClockMs,
    RandomInt,
    GcHint,
    GcFull,
    AllocCount,
    TypeName,
    FormatValue,
    Count
};

// 内置函数 ID 编码为负值，避免与用户函数下标冲突
inline int builtinFuncId(Builtin b) { return -(int)b - 1; }
inline bool isBuiltinId(int id) { return id < 0; }
inline Builtin builtinFromId(int id) { return (Builtin)(-id - 1); }

inline const std::unordered_map<std::string, Builtin>& builtinNameTable() {
    static const std::unordered_map<std::string, Builtin> table = {
        {"打印", Builtin::Print}, {"print", Builtin::Print}, {"打印文本", Builtin::Print},
        {"调试打印", Builtin::DebugPrint}, {"debug_print", Builtin::DebugPrint},
        {"终止", Builtin::Terminate}, {"panic", Builtin::Terminate},
        {"断言", Builtin::Assert}, {"assert", Builtin::Assert},
        {"转文本", Builtin::ToText}, {"to_text", Builtin::ToText}, {"str", Builtin::ToText},
        {"转调试文本", Builtin::ToDebugText}, {"debug_text", Builtin::ToDebugText},
        {"解析整数", Builtin::ParseInt}, {"parse_int", Builtin::ParseInt},
        {"解析浮点", Builtin::ParseFloat}, {"parse_float", Builtin::ParseFloat},
        {"绝对值", Builtin::Abs}, {"abs", Builtin::Abs},
        {"平方根", Builtin::Sqrt}, {"sqrt", Builtin::Sqrt},
        {"取整", Builtin::Floor}, {"floor", Builtin::Floor},
        {"向上取整", Builtin::Ceil}, {"ceil", Builtin::Ceil},
        {"最大值", Builtin::Max}, {"max", Builtin::Max},
        {"最小值", Builtin::Min}, {"min", Builtin::Min},
        {"长度", Builtin::Len}, {"len", Builtin::Len},
        {"读取文件", Builtin::ReadFile}, {"read_file", Builtin::ReadFile},
        {"写入文件", Builtin::WriteFile}, {"write_file", Builtin::WriteFile},
        {"环境变量", Builtin::Env}, {"env", Builtin::Env},
        {"参数列表", Builtin::Args}, {"args", Builtin::Args},
        {"时钟毫秒", Builtin::ClockMs}, {"clock_ms", Builtin::ClockMs},
        {"随机整数", Builtin::RandomInt}, {"rand_int", Builtin::RandomInt},
        {"回收", Builtin::GcHint}, {"gc_hint", Builtin::GcHint},
        {"回收并等待", Builtin::GcFull}, {"gc_full", Builtin::GcFull},
        {"分配计数", Builtin::AllocCount}, {"alloc_count", Builtin::AllocCount},
        {"类型名", Builtin::TypeName}, {"type_name", Builtin::TypeName},
        {"__格式化", Builtin::FormatValue}, {"format_value", Builtin::FormatValue},
    };
    return table;
}

inline bool lookupBuiltin(const std::string& name, Builtin& out) {
    auto& table = builtinNameTable();
    auto it = table.find(name);
    if (it == table.end()) return false;
    out = it->second;
    return true;
}

} // namespace li
