// 编译产物二进制序列化实现
#include "program.hpp"
#include <cstring>

namespace li {

namespace {

class Writer {
public:
    std::vector<uint8_t> buf;

    void u8(uint8_t v) { buf.push_back(v); }
    void u32(uint32_t v) {
        for (int i = 0; i < 4; ++i) buf.push_back((uint8_t)((v >> (i * 8)) & 0xFF));
    }
    void i32(int32_t v) { u32((uint32_t)v); }
    void u64(uint64_t v) {
        for (int i = 0; i < 8; ++i) buf.push_back((uint8_t)((v >> (i * 8)) & 0xFF));
    }
    void i64(int64_t v) { u64((uint64_t)v); }
    void f64(double v) {
        uint64_t bits = 0;
        std::memcpy(&bits, &v, sizeof(bits));
        u64(bits);
    }
    void str(const std::string& s) {
        u32((uint32_t)s.size());
        buf.insert(buf.end(), s.begin(), s.end());
    }
};

class Reader {
public:
    const std::vector<uint8_t>& data;
    size_t pos = 0;
    bool ok = true;
    explicit Reader(const std::vector<uint8_t>& d) : data(d) {}

    bool need(size_t n) {
        if (!ok || pos + n > data.size()) { ok = false; return false; }
        return true;
    }
    uint8_t u8() {
        if (!need(1)) return 0;
        return data[pos++];
    }
    uint32_t u32() {
        if (!need(4)) return 0;
        uint32_t v = 0;
        for (int i = 0; i < 4; ++i) v |= (uint32_t)data[pos + i] << (i * 8);
        pos += 4;
        return v;
    }
    int32_t i32() { return (int32_t)u32(); }
    uint64_t u64() {
        if (!need(8)) return 0;
        uint64_t v = 0;
        for (int i = 0; i < 8; ++i) v |= (uint64_t)data[pos + i] << (i * 8);
        pos += 8;
        return v;
    }
    int64_t i64() { return (int64_t)u64(); }
    double f64() {
        uint64_t bits = u64();
        double v = 0.0;
        std::memcpy(&v, &bits, sizeof(v));
        return v;
    }
    std::string str() {
        uint32_t n = u32();
        if (!need(n)) return std::string();
        std::string s((const char*)data.data() + pos, n);
        pos += n;
        return s;
    }
};

} // namespace

std::vector<uint8_t> serializeProgram(const Program& prog) {
    Writer w;
    // 函数
    w.u32((uint32_t)prog.funcs.size());
    for (const auto& fn : prog.funcs) {
        w.str(fn.name);
        w.u32((uint32_t)fn.paramCount);
        w.u32((uint32_t)fn.regCount);
        w.u32((uint32_t)fn.captureCount);
        w.u32((uint32_t)fn.code.size());
        for (const auto& ins : fn.code) {
            w.u8((uint8_t)ins.op);
            w.i32(ins.dst);
            w.i32(ins.a);
            w.i32(ins.b);
            w.i32(ins.c);
            w.i64(ins.imm);
            w.f64(ins.fimm);
            w.u32((uint32_t)ins.args.size());
            for (int x : ins.args) w.i32(x);
        }
        w.u32((uint32_t)fn.lines.size());
        for (int ln : fn.lines) w.i32(ln);
    }
    // 类型
    w.u32((uint32_t)prog.types.size());
    for (const auto& t : prog.types) {
        w.u8((uint8_t)t.kind);
        w.str(t.name);
        w.u32((uint32_t)t.fields.size());
        for (const auto& f : t.fields) w.str(f);
        w.u32((uint32_t)t.variantNames.size());
        for (const auto& v : t.variantNames) w.str(v);
        w.u32((uint32_t)t.methods.size());
        for (const auto& m : t.methods) {
            w.str(m.first);
            w.i32(m.second);
        }
    }
    // 字符串池
    w.u32((uint32_t)prog.texts.size());
    for (const auto& s : prog.texts) w.str(s);
    w.i32(prog.entryId);
    return w.buf;
}

bool deserializeProgram(const std::vector<uint8_t>& data, Program& out) {
    Reader r(data);
    out = Program();
    uint32_t fnCount = r.u32();
    if (!r.ok || fnCount > 1000000u) return false;
    out.funcs.resize(fnCount);
    for (auto& fn : out.funcs) {
        fn.name = r.str();
        fn.paramCount = (int)r.u32();
        fn.regCount = (int)r.u32();
        fn.captureCount = (int)r.u32();
        uint32_t codeCount = r.u32();
        if (!r.ok || codeCount > 50000000u) return false;
        fn.code.resize(codeCount);
        for (auto& ins : fn.code) {
            uint8_t op = r.u8();
            if (op > (uint8_t)Op::Return) return false;
            ins.op = (Op)op;
            ins.dst = r.i32();
            ins.a = r.i32();
            ins.b = r.i32();
            ins.c = r.i32();
            ins.imm = r.i64();
            ins.fimm = r.f64();
            uint32_t argN = r.u32();
            if (!r.ok || argN > 1000000u) return false;
            ins.args.resize(argN);
            for (uint32_t i = 0; i < argN; ++i) ins.args[i] = r.i32();
        }
        uint32_t lineCount = r.u32();
        if (!r.ok || lineCount > 50000000u) return false;
        fn.lines.resize(lineCount);
        for (auto& ln : fn.lines) ln = r.i32();
        if (fn.paramCount < 0 || fn.regCount < 0 || fn.captureCount < 0) return false;
        if (fn.regCount < fn.paramCount) fn.regCount = fn.paramCount;
    }
    uint32_t typeCount = r.u32();
    if (!r.ok || typeCount > 1000000u) return false;
    out.types.resize(typeCount);
    for (auto& t : out.types) {
        uint8_t kind = r.u8();
        if (kind > 1) return false;
        t.kind = (TypeInfo::Kind)kind;
        t.name = r.str();
        uint32_t fc = r.u32();
        if (!r.ok || fc > 1000000u) return false;
        t.fields.resize(fc);
        for (auto& f : t.fields) f = r.str();
        uint32_t vc = r.u32();
        if (!r.ok || vc > 1000000u) return false;
        t.variantNames.resize(vc);
        for (auto& v : t.variantNames) v = r.str();
        uint32_t mc = r.u32();
        if (!r.ok || mc > 1000000u) return false;
        t.methods.resize(mc);
        for (auto& m : t.methods) {
            m.first = r.str();
            m.second = r.i32();
        }
    }
    uint32_t textCount = r.u32();
    if (!r.ok || textCount > 10000000u) return false;
    out.texts.resize(textCount);
    for (auto& s : out.texts) s = r.str();
    out.entryId = r.i32();
    if (!r.ok) return false;
    if (out.entryId < 0 || out.entryId >= (int)out.funcs.size()) return false;
    if (r.pos != data.size()) return false;
    return true;
}

} // namespace li
