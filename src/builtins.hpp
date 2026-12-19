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
    Pow,
    Round,
    Log,
    Exp,
    Sin,
    Cos,
    Tan,
    Join,
    HexEncode,
    HexDecode,
    Base64Encode,
    Base64Decode,
    ToJson,
    ParseJson,
    FileExists,
    RemoveFile,
    MakeDir,
    ListDir,
    PathJoin,
    CurrentDir,
    TimestampSec,
    SleepMs,
    RunCommand,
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
        {"幂", Builtin::Pow}, {"pow", Builtin::Pow},
        {"四舍五入", Builtin::Round}, {"round", Builtin::Round},
        {"对数", Builtin::Log}, {"log", Builtin::Log},
        {"指数", Builtin::Exp}, {"exp", Builtin::Exp},
        {"正弦", Builtin::Sin}, {"sin", Builtin::Sin},
        {"余弦", Builtin::Cos}, {"cos", Builtin::Cos},
        {"正切", Builtin::Tan}, {"tan", Builtin::Tan},
        {"连接", Builtin::Join}, {"join", Builtin::Join},
        {"十六进制编码", Builtin::HexEncode}, {"hex_encode", Builtin::HexEncode},
        {"十六进制解码", Builtin::HexDecode}, {"hex_decode", Builtin::HexDecode},
        {"Base64编码", Builtin::Base64Encode}, {"base64_encode", Builtin::Base64Encode},
        {"Base64解码", Builtin::Base64Decode}, {"base64_decode", Builtin::Base64Decode},
        {"转JSON", Builtin::ToJson}, {"to_json", Builtin::ToJson},
        {"解析JSON", Builtin::ParseJson}, {"parse_json", Builtin::ParseJson},
        {"文件存在", Builtin::FileExists}, {"file_exists", Builtin::FileExists},
        {"删除文件", Builtin::RemoveFile}, {"remove_file", Builtin::RemoveFile},
        {"创建目录", Builtin::MakeDir}, {"make_dir", Builtin::MakeDir},
        {"目录列表", Builtin::ListDir}, {"list_dir", Builtin::ListDir},
        {"路径拼接", Builtin::PathJoin}, {"path_join", Builtin::PathJoin},
        {"当前目录", Builtin::CurrentDir}, {"current_dir", Builtin::CurrentDir},
        {"当前时间戳", Builtin::TimestampSec}, {"timestamp_sec", Builtin::TimestampSec},
        {"休眠毫秒", Builtin::SleepMs}, {"sleep_ms", Builtin::SleepMs},
        {"执行命令", Builtin::RunCommand}, {"run_command", Builtin::RunCommand},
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
