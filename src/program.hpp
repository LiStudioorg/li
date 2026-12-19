// 编译产物：线性 IR / 寄存器字节码、类型信息与序列化接口。
#pragma once

#include "common.hpp"
#include <cstdint>
#include <string>
#include <utility>
#include <vector>

namespace li {

// 指令操作码
enum class Op : uint8_t {
    ConstI = 0, ConstF, ConstBool, ConstUnit, ConstText, ConstChar,
    Mov, CopyValue,
    Add, Sub, Mul, Div, Mod, BitAnd, BitOr, BitXor, Shl, Shr,
    Neg, Not, BitNot,
    Eq, Ne, Lt, Le, Gt, Ge,
    Jump, JumpIfFalse, JumpIfTrue,
    Call, CallClosure, MethodCall,
    GetField, SetField, GetIndex, SetIndex, Slice, Len, IterLen,
    IterGet, Cast,
    GetTag, GetPayload, IsVariant, TryProp,
    MakeList, MakeMap, MakeStruct, MakeEnum, MakeClosure,
    MakeBox, LoadBox, StoreBox, LoadCapture,
    Return
};

// 一条三地址风格的线性 IR 指令
struct Instr {
    Op op = Op::ConstUnit;
    int dst = -1;
    int a = -1;
    int b = -1;
    int c = -1;
    int64_t imm = 0;      // 常量 / 字符串池下标 / 跳转目标 / 类型或方法下标
    double fimm = 0.0;    // 浮点常量
    std::vector<int> args; // 调用参数、构造字段等变长操作数
};

// 类型信息：结构体字段顺序或枚举变体顺序，以及附带的方法表
struct TypeInfo {
    enum class Kind : uint8_t { Struct = 0, Enum = 1 };
    Kind kind = Kind::Struct;
    std::string name;
    std::vector<std::string> fields;         // 结构字段名（按声明顺序）
    std::vector<std::string> variantNames;   // 枚举变体名（按声明顺序，下标即 tag）
    std::vector<std::pair<std::string, int>> methods; // 方法名 -> 函数编号
};

// 函数（含入口、普通函数、方法、闭包）
struct FnInfo {
    std::string name;
    int paramCount = 0;
    int regCount = 0;
    int captureCount = 0;
    std::vector<Instr> code;
    std::vector<int> lines;   // 与 code 一一对应的源码行号（调试映射）
};

// 完整可执行程序
struct Program {
    std::vector<FnInfo> funcs;
    std::vector<TypeInfo> types;
    std::vector<std::string> texts;   // 字符串池（文本常量与方法/字段名）
    int entryId = 0;
};

// 二进制序列化与反序列化（供磁盘缓存使用；单元格格式不依赖本机结构体布局）
std::vector<uint8_t> serializeProgram(const Program& prog);
bool deserializeProgram(const std::vector<uint8_t>& data, Program& out);

} // namespace li
