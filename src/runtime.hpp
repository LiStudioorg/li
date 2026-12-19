// 运行时：值表示、精确追踪式 GC、字节码虚拟机与标准库内置实现。
#pragma once

#include "common.hpp"
#include "program.hpp"
#include <chrono>
#include <cstdint>
#include <string>
#include <vector>

namespace li {

// 值类型标签
enum class VK : uint8_t { Unit, Bool, Int, Float, Char, Obj };

// GC 对象类别
enum class OKind : uint8_t { Text, List, Map, Box, Closure, Struct, Enum };

struct GcObject {
    OKind kind;
    bool mark = false;
    bool pinned = false;
    uint32_t typeId = 0;
    GcObject* next = nullptr;
    explicit GcObject(OKind k) : kind(k) {}
    virtual ~GcObject() = default;
};

// 运行期值：标量直接内联，引用指向 GC 堆对象
struct Value {
    VK kind;
    union {
        bool b;
        int64_t i;
        double f;
        uint32_t ch;
        GcObject* obj;
    };
    Value() : kind(VK::Unit), i(0) {}
    static Value unit() { return Value(); }
    static Value boolean(bool v) { Value r; r.kind = VK::Bool; r.b = v; return r; }
    static Value integer(int64_t v) { Value r; r.kind = VK::Int; r.i = v; return r; }
    static Value floating(double v) { Value r; r.kind = VK::Float; r.f = v; return r; }
    static Value character(uint32_t v) { Value r; r.kind = VK::Char; r.ch = v; return r; }
    static Value object(GcObject* o) { Value r; r.kind = VK::Obj; r.obj = o; return r; }
    bool isObj(OKind k) const { return kind == VK::Obj && obj && obj->kind == k; }
};

struct TextObj : GcObject {
    std::string data;
    TextObj() : GcObject(OKind::Text) {}
};
struct ListObj : GcObject {
    std::vector<Value> items;
    ListObj() : GcObject(OKind::List) {}
};
struct MapObj : GcObject {
    std::vector<std::pair<Value, Value>> items;
    MapObj() : GcObject(OKind::Map) {}
};
struct BoxObj : GcObject {
    Value inner;
    BoxObj() : GcObject(OKind::Box) {}
};
struct ClosureObj : GcObject {
    int fnId = 0;
    std::vector<Value> captures;
    ClosureObj() : GcObject(OKind::Closure) {}
};
struct StructObj : GcObject {
    std::vector<Value> fields;
    StructObj() : GcObject(OKind::Struct) {}
};
struct EnumObj : GcObject {
    int tag = 0;
    std::vector<Value> payload;
    EnumObj() : GcObject(OKind::Enum) {}
};

// 运行时错误信息
struct RuntimeError {
    bool has = false;
    std::string code;
    std::string message;
    int line = 1;
};

// 虚拟机：解释执行寄存器字节码，内置精确 GC 与原生方法分派
class VM {
public:
    VM(const Program& prog, const SourceFile& source, bool overflowCheck, bool gcStress);
    bool run();
    void setProgramArgs(const std::vector<std::string>& args) { programArgs_ = args; }

    RuntimeError error;
    std::vector<std::string> programArgs_;

    // 统计信息（供 回收并等待 / 分配计数 使用）
    uint64_t allocationCount() const { return allocCount_; }
    uint64_t gcCollections() const { return gcCount_; }
    void rootPush(Value v) { tempRoots_.push_back(v); }
    void rootPop() { if (!tempRoots_.empty()) tempRoots_.pop_back(); }

private:
    struct Frame {
        int fnId = 0;
        int pc = 0;
        std::vector<Value> regs;
        std::vector<Value> captures;
        int callerDst = -1;
    };

    const Program& prog_;
    const SourceFile& source_;
    bool overflowCheck_ = false;
    bool gcStress_ = false;
    bool failed_ = false;
    int displayDepth_ = 0;
    std::vector<GcObject*> displayActive_;

    std::vector<Frame> frames_;
    std::vector<Value> tempRoots_;
    Value lastResult_;

    GcObject* objects_ = nullptr;
    size_t objCount_ = 0;
    size_t liveBytes_ = 0;
    size_t allocBytes_ = 0;
    size_t gcThreshold_ = 64 * 1024;
    uint64_t allocCount_ = 0;
    uint64_t gcCount_ = 0;
    uint64_t collectedCount_ = 0;
    uint64_t lastCollected_ = 0;

    std::chrono::steady_clock::time_point startTime_;
    uint64_t rngState_ = 0x9E3779B97F4A7C15ULL;

    // GC
    void maybeCollect(size_t extra);
    void collect();
    void markValue(Value v, std::vector<GcObject*>& work);
    void traceObject(GcObject* o, std::vector<GcObject*>& work);
    template <class T>
    T* allocObj() {
        maybeCollect(96);
        T* o = new T();
        o->next = objects_;
        objects_ = o;
        ++objCount_;
        allocBytes_ += 96;
        ++allocCount_;
        return o;
    }
    TextObj* newText(const std::string& s);
    ListObj* newList();
    MapObj* newMap();
    BoxObj* newBox(Value inner);
    ClosureObj* newClosure(int fnId, const std::vector<Value>& caps);
    StructObj* newStruct(uint32_t typeId, const std::vector<Value>& fields);
    EnumObj* newEnum(uint32_t typeId, int tag, const std::vector<Value>& payload);
    Value makeOption(bool some, Value inner);
    Value makeResult(bool ok, Value inner);
    Value cloneValue(Value v, int depth);

    // 错误与执行
    void fail(const std::string& code, const std::string& msg, int line);
    int currentLine() const;
    void runLoop(size_t base);
    Value callSync(Value callee, const std::vector<Value>& args);
    void invokeFunction(int fnId, std::vector<Value> args, int callerDst,
                        const std::vector<Value>* captures);
    bool invokeUserMethod(Value recv, const std::string& method,
                          const std::vector<Value>& args, int callerDst);
    bool invokeBuiltinMethod(Value recv, const std::string& method,
                             const std::vector<Value>& args, int callerDst);
    bool execBuiltin(int builtinId, const std::vector<Value>& args, Value& out, int line);

    // 值工具
    std::string display(Value v, bool debug);
    std::string displayValue(Value v, bool debug, int depth);
    bool toJson(Value v, std::string& out, std::string& err);
    bool parseJsonText(const std::string& text, Value& out, std::string& err);
    std::string formatWithSpec(Value v, const std::string& spec);
    bool valuesEqual(Value a, Value b, int depth = 0) const;
    int compareValues(Value a, Value b, bool& ok) const;
    bool valueToIndex(Value v, int64_t& out) const;
    std::string typeNameOf(Value v) const;
    bool isClosure(Value v) const { return v.isObj(OKind::Closure); }
};

} // namespace li
