// 运行时实现：值操作、GC、虚拟机主循环、内置函数与内置方法。
#include "runtime.hpp"
#include "ast.hpp"
#include "builtins.hpp"
#include <algorithm>
#include <cerrno>
#include <climits>
#include <cmath>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <ctime>
#include <filesystem>
#include <functional>
#include <thread>
#ifdef _WIN32
#include <process.h>
#else
#include <sys/wait.h>
#endif

namespace li {

namespace {

namespace fs = std::filesystem;

std::string trimText(const std::string& s) {
    size_t a = 0, b = s.size();
    while (a < b && (s[a] == ' ' || s[a] == '\t' || s[a] == '\n' || s[a] == '\r')) ++a;
    while (b > a && (s[b - 1] == ' ' || s[b - 1] == '\t' || s[b - 1] == '\n' || s[b - 1] == '\r')) --b;
    return s.substr(a, b - a);
}

bool parseIntString(const std::string& raw, int64_t& out) {
    std::string s = trimText(raw);
    if (s.empty()) return false;
    size_t i = 0;
    bool neg = false;
    if (s[i] == '+' || s[i] == '-') { neg = s[i] == '-'; ++i; }
    if (i >= s.size()) return false;
    uint64_t acc = 0;
    for (; i < s.size(); ++i) {
        if (s[i] < '0' || s[i] > '9') return false;
        uint64_t d = (uint64_t)(s[i] - '0');
        if (acc > (UINT64_MAX - d) / 10) return false;
        acc = acc * 10 + d;
    }
    if (neg) {
        if (acc > (uint64_t)INT64_MAX + 1ULL) return false;
        out = (acc == (uint64_t)INT64_MAX + 1ULL) ? INT64_MIN : -(int64_t)acc;
    } else {
        if (acc > (uint64_t)INT64_MAX) return false;
        out = (int64_t)acc;
    }
    return true;
}

bool parseFloatString(const std::string& raw, double& out) {
    std::string s = trimText(raw);
    if (s.empty()) return false;
    char* end = nullptr;
    double v = std::strtod(s.c_str(), &end);
    if (end == s.c_str()) return false;
    while (end && *end) {
        if (*end != ' ' && *end != '\t') return false;
        ++end;
    }
    out = v;
    return true;
}

std::string formatDouble(double v) {
    if (std::isnan(v)) return "NaN";
    if (std::isinf(v)) return v < 0 ? "-inf" : "inf";
    char buf[64];
    std::snprintf(buf, sizeof(buf), "%.15g", v);
    std::string s = buf;
    if (s.find('.') == std::string::npos && s.find('e') == std::string::npos &&
        s.find('E') == std::string::npos && s.find("inf") == std::string::npos &&
        s.find("NaN") == std::string::npos) {
        s += ".0";
    }
    return s;
}

std::string escapeText(const std::string& s) {
    std::string out = "\"";
    for (unsigned char c : s) {
        switch (c) {
            case '"': out += "\\\""; break;
            case '\\': out += "\\\\"; break;
            case '\n': out += "\\n"; break;
            case '\t': out += "\\t"; break;
            case '\r': out += "\\r"; break;
            case '\0': out += "\\0"; break;
            default:
                if (c < 0x20) {
                    char buf[8];
                    std::snprintf(buf, sizeof(buf), "\\x%02x", c);
                    out += buf;
                } else {
                    out.push_back((char)c);
                }
        }
    }
    out += "\"";
    return out;
}

std::string valueDisplay(const Program& prog, Value v, bool debug, int depth) {
    if (depth > 32) return "…";
    switch (v.kind) {
        case VK::Unit: return "()";
        case VK::Bool: return v.b ? "真" : "假";
        case VK::Int: return std::to_string(v.i);
        case VK::Float: return formatDouble(v.f);
        case VK::Char: return utf8Encode(v.ch);
        case VK::Obj: {
            if (!v.obj) return "()";
            switch (v.obj->kind) {
                case OKind::Text: {
                    const std::string& s = static_cast<TextObj*>(v.obj)->data;
                    return debug ? escapeText(s) : s;
                }
                case OKind::List: {
                    auto* l = static_cast<ListObj*>(v.obj);
                    std::string s = "[";
                    for (size_t i = 0; i < l->items.size(); ++i) {
                        if (i) s += ", ";
                        s += valueDisplay(prog, l->items[i], debug, depth + 1);
                    }
                    s += "]";
                    return s;
                }
                case OKind::Map: {
                    auto* m = static_cast<MapObj*>(v.obj);
                    std::string s = "{";
                    for (size_t i = 0; i < m->items.size(); ++i) {
                        if (i) s += ", ";
                        s += valueDisplay(prog, m->items[i].first, true, depth + 1);
                        s += ": ";
                        s += valueDisplay(prog, m->items[i].second, debug, depth + 1);
                    }
                    s += "}";
                    return s;
                }
                case OKind::Box: {
                    auto* b = static_cast<BoxObj*>(v.obj);
                    return "盒(" + valueDisplay(prog, b->inner, debug, depth + 1) + ")";
                }
                case OKind::Closure: return "<函数>";
                case OKind::Struct: {
                    auto* st = static_cast<StructObj*>(v.obj);
                    std::string name = st->typeId < prog.types.size() ? prog.types[st->typeId].name : "结构";
                    std::string s = name + " { ";
                    for (size_t i = 0; i < st->fields.size(); ++i) {
                        if (i) s += ", ";
                        std::string fname = (st->typeId < prog.types.size() &&
                                             i < prog.types[st->typeId].fields.size())
                                                ? prog.types[st->typeId].fields[i]
                                                : ("字段" + std::to_string(i));
                        s += fname + ": " + valueDisplay(prog, st->fields[i], debug, depth + 1);
                    }
                    s += " }";
                    return s;
                }
                case OKind::Enum: {
                    auto* en = static_cast<EnumObj*>(v.obj);
                    const TypeInfo* ti = en->typeId < prog.types.size() ? &prog.types[en->typeId] : nullptr;
                    std::string name = ti ? ti->name : "枚举";
                    std::string vname = (ti && en->tag >= 0 && en->tag < (int)ti->variantNames.size())
                                            ? ti->variantNames[en->tag]
                                            : ("变体" + std::to_string(en->tag));
                    (void)name;
                    if (en->typeId == 0) {
                        // 选项<T>
                        if (en->tag == 0) return "无";
                        return "有(" + valueDisplay(prog, en->payload.empty() ? Value::unit() : en->payload[0], debug, depth + 1) + ")";
                    }
                    if (en->typeId == 1) {
                        Value pl = en->payload.empty() ? Value::unit() : en->payload[0];
                        return vname + "(" + valueDisplay(prog, pl, debug, depth + 1) + ")";
                    }
                    if (en->payload.empty()) return vname;
                    std::string s = vname + "(";
                    for (size_t i = 0; i < en->payload.size(); ++i) {
                        if (i) s += ", ";
                        s += valueDisplay(prog, en->payload[i], debug, depth + 1);
                    }
                    s += ")";
                    return s;
                }
            }
        }
    }
    return "()";
}

std::string radixString(int64_t value, int base) {
    if (value == 0) return "0";
    bool neg = value < 0;
    uint64_t mag;
    if (neg) mag = (uint64_t)(-(value + 1)) + 1ULL;
    else mag = (uint64_t)value;
    static const char* digits = "0123456789abcdef";
    std::string out;
    while (mag > 0) {
        out.push_back(digits[mag % (uint64_t)base]);
        mag /= (uint64_t)base;
    }
    if (neg) out.push_back('-');
    std::reverse(out.begin(), out.end());
    return out;
}

bool numericToDouble(Value v, double& out) {
    if (v.kind == VK::Float) { out = v.f; return true; }
    if (v.kind == VK::Int) { out = (double)v.i; return true; }
    if (v.kind == VK::Char) { out = (double)v.ch; return true; }
    return false;
}

// 判断字节下标是否位于 UTF-8 字符边界
bool isUtf8Boundary(const std::string& s, size_t pos) {
    if (pos == 0 || pos >= s.size()) return true;
    return ((unsigned char)s[pos] & 0xC0) != 0x80;
}

// 显示/序列化期间的活动对象守卫：用于检测循环引用
struct ActiveObjectGuard {
    std::vector<GcObject*>& active;
    explicit ActiveObjectGuard(std::vector<GcObject*>& a, GcObject* obj) : active(a) {
        active.push_back(obj);
    }
    ~ActiveObjectGuard() { active.pop_back(); }
};

std::string hexEncode(const std::string& in) {
    static const char* digits = "0123456789abcdef";
    std::string out;
    out.reserve(in.size() * 2);
    for (unsigned char c : in) {
        out.push_back(digits[c >> 4]);
        out.push_back(digits[c & 0x0F]);
    }
    return out;
}

bool hexDecode(const std::string& in, std::string& out, std::string& err) {
    auto val = [](char c) -> int {
        if (c >= '0' && c <= '9') return c - '0';
        if (c >= 'a' && c <= 'f') return c - 'a' + 10;
        if (c >= 'A' && c <= 'F') return c - 'A' + 10;
        return -1;
    };
    if (in.size() % 2 != 0) {
        err = "十六进制文本长度必须为偶数";
        return false;
    }
    out.clear();
    out.reserve(in.size() / 2);
    for (size_t i = 0; i < in.size(); i += 2) {
        int hi = val(in[i]), lo = val(in[i + 1]);
        if (hi < 0 || lo < 0) {
            err = "十六进制文本包含非法字符";
            return false;
        }
        out.push_back((char)((hi << 4) | lo));
    }
    return true;
}

std::string base64Encode(const std::string& in) {
    static const char* table = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    std::string out;
    out.reserve(((in.size() + 2) / 3) * 4);
    size_t i = 0;
    while (i + 2 < in.size()) {
        uint32_t n = ((uint32_t)(unsigned char)in[i] << 16) |
                     ((uint32_t)(unsigned char)in[i + 1] << 8) |
                     (uint32_t)(unsigned char)in[i + 2];
        out.push_back(table[(n >> 18) & 63]);
        out.push_back(table[(n >> 12) & 63]);
        out.push_back(table[(n >> 6) & 63]);
        out.push_back(table[n & 63]);
        i += 3;
    }
    if (i < in.size()) {
        uint32_t n = (uint32_t)(unsigned char)in[i] << 16;
        if (i + 1 < in.size()) n |= (uint32_t)(unsigned char)in[i + 1] << 8;
        out.push_back(table[(n >> 18) & 63]);
        out.push_back(table[(n >> 12) & 63]);
        out.push_back(i + 1 < in.size() ? table[(n >> 6) & 63] : '=');
        out.push_back('=');
    }
    return out;
}

bool base64Decode(const std::string& in, std::string& out, std::string& err) {
    auto val = [](char c) -> int {
        if (c >= 'A' && c <= 'Z') return c - 'A';
        if (c >= 'a' && c <= 'z') return c - 'a' + 26;
        if (c >= '0' && c <= '9') return c - '0' + 52;
        if (c == '+') return 62;
        if (c == '/') return 63;
        return -1;
    };
    if (in.size() % 4 != 0) {
        err = "Base64 文本长度必须为 4 的倍数";
        return false;
    }
    out.clear();
    out.reserve((in.size() / 4) * 3);
    for (size_t i = 0; i < in.size(); i += 4) {
        bool last = (i + 4 == in.size());
        int v0 = val(in[i]), v1 = val(in[i + 1]);
        if (v0 < 0 || v1 < 0) {
            err = "Base64 文本包含非法字符";
            return false;
        }
        char c2 = in[i + 2], c3 = in[i + 3];
        if (c2 == '=') {
            if (!last || c3 != '=') {
                err = "Base64 填充位置非法";
                return false;
            }
            out.push_back((char)((v0 << 2) | (v1 >> 4)));
            continue;
        }
        int v2 = val(c2);
        if (v2 < 0) {
            err = "Base64 文本包含非法字符";
            return false;
        }
        if (c3 == '=') {
            if (!last) {
                err = "Base64 填充位置非法";
                return false;
            }
            out.push_back((char)((v0 << 2) | (v1 >> 4)));
            out.push_back((char)(((v1 & 15) << 4) | (v2 >> 2)));
            continue;
        }
        int v3 = val(c3);
        if (v3 < 0) {
            err = "Base64 文本包含非法字符";
            return false;
        }
        out.push_back((char)((v0 << 2) | (v1 >> 4)));
        out.push_back((char)(((v1 & 15) << 4) | (v2 >> 2)));
        out.push_back((char)(((v2 & 3) << 6) | v3));
    }
    return true;
}

std::string jsonEscape(const std::string& s) {
    std::string out = "\"";
    for (unsigned char c : s) {
        switch (c) {
            case '"': out += "\\\""; break;
            case '\\': out += "\\\\"; break;
            case '\b': out += "\\b"; break;
            case '\f': out += "\\f"; break;
            case '\n': out += "\\n"; break;
            case '\r': out += "\\r"; break;
            case '\t': out += "\\t"; break;
            default:
                if (c < 0x20) {
                    char buf[8];
                    std::snprintf(buf, sizeof(buf), "\\u%04x", c);
                    out += buf;
                } else {
                    out.push_back((char)c);
                }
        }
    }
    out += "\"";
    return out;
}

struct JsonWriter {
    const Program& prog;
    std::vector<GcObject*> active;
    std::string err;

    explicit JsonWriter(const Program& p) : prog(p) {}

    bool write(Value v, int depth, std::string& out) {
        if (!err.empty()) return false;
        if (depth > 128) {
            err = "JSON 序列化嵌套过深";
            return false;
        }
        switch (v.kind) {
            case VK::Unit: out += "null"; return true;
            case VK::Bool: out += v.b ? "true" : "false"; return true;
            case VK::Int: out += std::to_string(v.i); return true;
            case VK::Float:
                if (!std::isfinite(v.f)) {
                    err = "JSON 不支持非有限浮点数";
                    return false;
                }
                out += formatDouble(v.f);
                return true;
            case VK::Char: out += jsonEscape(utf8Encode(v.ch)); return true;
            case VK::Obj: break;
        }
        if (!v.obj) { out += "null"; return true; }
        if (v.obj->kind == OKind::Text) {
            out += jsonEscape(static_cast<TextObj*>(v.obj)->data);
            return true;
        }
        if (v.obj->kind == OKind::Closure) {
            err = "JSON 不支持函数值";
            return false;
        }
        if (std::find(active.begin(), active.end(), v.obj) != active.end()) {
            err = "JSON 序列化检测到循环引用";
            return false;
        }
        ActiveObjectGuard guard(active, v.obj);
        switch (v.obj->kind) {
            case OKind::List: {
                auto* l = static_cast<ListObj*>(v.obj);
                out.push_back('[');
                for (size_t i = 0; i < l->items.size(); ++i) {
                    if (i) out.push_back(',');
                    if (!write(l->items[i], depth + 1, out)) return false;
                }
                out.push_back(']');
                return true;
            }
            case OKind::Map: {
                auto* m = static_cast<MapObj*>(v.obj);
                out.push_back('{');
                for (size_t i = 0; i < m->items.size(); ++i) {
                    if (!m->items[i].first.isObj(OKind::Text)) {
                        err = "JSON 对象的键必须为文本";
                        return false;
                    }
                    if (i) out.push_back(',');
                    out += jsonEscape(static_cast<TextObj*>(m->items[i].first.obj)->data);
                    out.push_back(':');
                    if (!write(m->items[i].second, depth + 1, out)) return false;
                }
                out.push_back('}');
                return true;
            }
            case OKind::Box: {
                return write(static_cast<BoxObj*>(v.obj)->inner, depth + 1, out);
            }
            case OKind::Struct: {
                auto* st = static_cast<StructObj*>(v.obj);
                if (st->typeId >= prog.types.size()) {
                    err = "JSON 序列化的结构类型信息无效";
                    return false;
                }
                const TypeInfo& ti = prog.types[st->typeId];
                out.push_back('{');
                for (size_t i = 0; i < st->fields.size(); ++i) {
                    if (i) out.push_back(',');
                    std::string fname = i < ti.fields.size() ? ti.fields[i] : ("字段" + std::to_string(i));
                    out += jsonEscape(fname);
                    out.push_back(':');
                    if (!write(st->fields[i], depth + 1, out)) return false;
                }
                out.push_back('}');
                return true;
            }
            case OKind::Enum: {
                auto* en = static_cast<EnumObj*>(v.obj);
                const TypeInfo* ti = en->typeId < prog.types.size() ? &prog.types[en->typeId] : nullptr;
                std::string vname = (ti && en->tag >= 0 && en->tag < (int)ti->variantNames.size())
                                        ? ti->variantNames[(size_t)en->tag]
                                        : ("变体" + std::to_string(en->tag));
                out += "{\"变体\":";
                out += jsonEscape(vname);
                out += ",\"载荷\":[";
                for (size_t i = 0; i < en->payload.size(); ++i) {
                    if (i) out.push_back(',');
                    if (!write(en->payload[i], depth + 1, out)) return false;
                }
                out += "]}";
                return true;
            }
            case OKind::Text:
            case OKind::Closure:
                break;
        }
        err = "JSON 序列化遇到不支持的值";
        return false;
    }
};

} // namespace

// ------------------------- VM 构造与 GC -------------------------

VM::VM(const Program& prog, const SourceFile& source, bool overflowCheck, bool gcStress)
    : prog_(prog), source_(source), overflowCheck_(overflowCheck), gcStress_(gcStress) {
    startTime_ = std::chrono::steady_clock::now();
}

void VM::fail(const std::string& code, const std::string& msg, int line) {
    failed_ = true;
    if (error.has) return;
    error.has = true;
    error.code = code;
    error.message = msg;
    error.line = line;
}

int VM::currentLine() const {
    if (frames_.empty()) return 1;
    const Frame& f = frames_.back();
    if (f.fnId < 0 || f.fnId >= (int)prog_.funcs.size()) return 1;
    const FnInfo& fn = prog_.funcs[f.fnId];
    int pc = f.pc - 1;
    if (pc >= 0 && pc < (int)fn.lines.size()) return fn.lines[pc];
    return 1;
}

void VM::maybeCollect(size_t extra) {
    if (gcStress_ || allocBytes_ + extra > gcThreshold_) {
        collect();
    }
}

void VM::markValue(Value v, std::vector<GcObject*>& work) {
    if (v.kind != VK::Obj || !v.obj) return;
    if (!v.obj->mark) {
        v.obj->mark = true;
        work.push_back(v.obj);
    }
}

void VM::traceObject(GcObject* o, std::vector<GcObject*>& work) {
    switch (o->kind) {
        case OKind::Text:
            break;
        case OKind::List: {
            auto* l = static_cast<ListObj*>(o);
            for (const auto& v : l->items) markValue(v, work);
            break;
        }
        case OKind::Map: {
            auto* m = static_cast<MapObj*>(o);
            for (const auto& kv : m->items) {
                markValue(kv.first, work);
                markValue(kv.second, work);
            }
            break;
        }
        case OKind::Box:
            markValue(static_cast<BoxObj*>(o)->inner, work);
            break;
        case OKind::Closure: {
            auto* c = static_cast<ClosureObj*>(o);
            for (const auto& v : c->captures) markValue(v, work);
            break;
        }
        case OKind::Struct: {
            auto* s = static_cast<StructObj*>(o);
            for (const auto& v : s->fields) markValue(v, work);
            break;
        }
        case OKind::Enum: {
            auto* e = static_cast<EnumObj*>(o);
            for (const auto& v : e->payload) markValue(v, work);
            break;
        }
    }
}

void VM::collect() {
    ++gcCount_;
    std::vector<GcObject*> work;
    // 精确根扫描：所有活动帧寄存器、闭包捕获、临时根与上一返回值
    for (const auto& fr : frames_) {
        for (const auto& v : fr.regs) markValue(v, work);
        for (const auto& v : fr.captures) markValue(v, work);
    }
    for (const auto& v : tempRoots_) markValue(v, work);
    markValue(lastResult_, work);

    while (!work.empty()) {
        GcObject* o = work.back();
        work.pop_back();
        traceObject(o, work);
    }

    // 清扫未标记对象（固定对象在本阶段不移动也不回收）
    size_t live = 0;
    size_t removed = 0;
    size_t liveBytes = 0;
    GcObject** pp = &objects_;
    while (*pp) {
        GcObject* o = *pp;
        if (!o->mark && !o->pinned) {
            *pp = o->next;
            delete o;
            ++removed;
        } else {
            o->mark = false;
            liveBytes += 96;
            switch (o->kind) {
                case OKind::Text: liveBytes += static_cast<TextObj*>(o)->data.capacity(); break;
                case OKind::List: liveBytes += static_cast<ListObj*>(o)->items.capacity() * sizeof(Value); break;
                case OKind::Map: liveBytes += static_cast<MapObj*>(o)->items.capacity() * sizeof(Value) * 2; break;
                case OKind::Closure: liveBytes += static_cast<ClosureObj*>(o)->captures.capacity() * sizeof(Value); break;
                case OKind::Struct: liveBytes += static_cast<StructObj*>(o)->fields.capacity() * sizeof(Value); break;
                case OKind::Enum: liveBytes += static_cast<EnumObj*>(o)->payload.capacity() * sizeof(Value); break;
                default: break;
            }
            pp = &o->next;
            ++live;
        }
    }
    objCount_ = live;
    collectedCount_ += removed;
    lastCollected_ = removed;
    allocBytes_ = 0;
    liveBytes_ = liveBytes;
    gcThreshold_ = std::max<size_t>(64 * 1024, liveBytes_ * 2);
}

TextObj* VM::newText(const std::string& s) {
    TextObj* o = allocObj<TextObj>();
    o->data = s;
    return o;
}

ListObj* VM::newList() { return allocObj<ListObj>(); }
MapObj* VM::newMap() { return allocObj<MapObj>(); }

BoxObj* VM::newBox(Value inner) {
    BoxObj* o = allocObj<BoxObj>();
    o->inner = inner;
    return o;
}

ClosureObj* VM::newClosure(int fnId, const std::vector<Value>& caps) {
    ClosureObj* o = allocObj<ClosureObj>();
    o->fnId = fnId;
    o->captures = caps;
    return o;
}

StructObj* VM::newStruct(uint32_t typeId, const std::vector<Value>& fields) {
    StructObj* o = allocObj<StructObj>();
    o->typeId = typeId;
    o->fields = fields;
    return o;
}

EnumObj* VM::newEnum(uint32_t typeId, int tag, const std::vector<Value>& payload) {
    EnumObj* o = allocObj<EnumObj>();
    o->typeId = typeId;
    o->tag = tag;
    o->payload = payload;
    return o;
}

Value VM::makeOption(bool some, Value inner) {
    std::vector<Value> payload;
    if (some) payload.push_back(inner);
    return Value::object(newEnum(0, some ? 1 : 0, payload));
}

Value VM::makeResult(bool ok, Value inner) {
    std::vector<Value> payload{inner};
    return Value::object(newEnum(1, ok ? 0 : 1, payload));
}

Value VM::cloneValue(Value v, int depth) {
    if (depth > 64 || v.kind != VK::Obj || !v.obj) return v;
    if (v.obj->kind == OKind::Struct) {
        auto* src = static_cast<StructObj*>(v.obj);
        StructObj* dst = allocObj<StructObj>();
        dst->typeId = src->typeId;
        // 新对象在递归克隆子字段前尚未写入目标寄存器，必须显式入根，
        // 否则子字段分配触发 GC 时会把正在构造的副本回收或复用。
        Value rooted = Value::object(dst);
        rootPush(rooted);
        dst->fields.reserve(src->fields.size());
        for (size_t i = 0; i < src->fields.size(); ++i) {
            dst->fields.push_back(cloneValue(src->fields[i], depth + 1));
        }
        rootPop();
        return rooted;
    }
    if (v.obj->kind == OKind::Enum) {
        auto* src = static_cast<EnumObj*>(v.obj);
        EnumObj* dst = allocObj<EnumObj>();
        dst->typeId = src->typeId;
        dst->tag = src->tag;
        Value rooted = Value::object(dst);
        rootPush(rooted);
        dst->payload.reserve(src->payload.size());
        for (size_t i = 0; i < src->payload.size(); ++i) {
            dst->payload.push_back(cloneValue(src->payload[i], depth + 1));
        }
        rootPop();
        return rooted;
    }
    return v;
}

std::string VM::display(Value v, bool debug) {
    return displayValue(v, debug, 0);
}

std::string VM::displayValue(Value v, bool debug, int depth) {
    if (depth > 32) return "…";
    if (failed_) return "";
    switch (v.kind) {
        case VK::Unit: return "()";
        case VK::Bool: return v.b ? "真" : "假";
        case VK::Int: return std::to_string(v.i);
        case VK::Float: return formatDouble(v.f);
        case VK::Char: return utf8Encode(v.ch);
        case VK::Obj: break;
    }
    if (!v.obj) return "()";
    // 循环引用检测：同一个 GC 对象在显示递归栈中再次出现时输出占位标记，
    // 避免自引用列表、映射、盒或结构字段导致无限递归。
    if (std::find(displayActive_.begin(), displayActive_.end(), v.obj) != displayActive_.end())
        return "<循环>";
    ActiveObjectGuard activeGuard(displayActive_, v.obj);
    // 用户结构/枚举可定义 显示（或 显示文本）与 调试显示 方法，
    // 插值、打印、调试打印与格式化会自动调用；选项/结果为内置枚举不参与。
    if ((v.obj->kind == OKind::Struct || v.obj->kind == OKind::Enum) &&
        v.obj->typeId >= 2 && v.obj->typeId < prog_.types.size() && displayDepth_ < 8) {
        const TypeInfo& ti = prog_.types[v.obj->typeId];
        const char* orderNormal[] = {"显示", "显示文本"};
        const char* orderDebug[] = {"调试显示", "调试", "显示", "显示文本"};
        const char* const* order = debug ? orderDebug : orderNormal;
        size_t count = debug ? 4 : 2;
        for (size_t k = 0; k < count; ++k) {
            const std::string& wanted = order[k];
            for (const auto& m : ti.methods) {
                if (m.first != wanted) continue;
                if (m.second < 0 || m.second >= (int)prog_.funcs.size()) return "";
                ++displayDepth_;
                size_t base = frames_.size();
                std::vector<Value> args{v};
                invokeFunction(m.second, std::move(args), -1, nullptr);
                if (!failed_) runLoop(base);
                Value rv = lastResult_;
                --displayDepth_;
                if (failed_) return "";
                if (rv.isObj(OKind::Text)) return static_cast<TextObj*>(rv.obj)->data;
                return displayValue(rv, debug, depth + 1);
            }
        }
    }
    switch (v.obj->kind) {
        case OKind::Text: {
            const std::string& s = static_cast<TextObj*>(v.obj)->data;
            return debug ? escapeText(s) : s;
        }
        case OKind::List: {
            auto* l = static_cast<ListObj*>(v.obj);
            std::string s = "[";
            for (size_t i = 0; i < l->items.size(); ++i) {
                if (i) s += ", ";
                s += displayValue(l->items[i], debug, depth + 1);
                if (failed_) return "";
            }
            s += "]";
            return s;
        }
        case OKind::Map: {
            auto* m = static_cast<MapObj*>(v.obj);
            std::string s = "{";
            for (size_t i = 0; i < m->items.size(); ++i) {
                if (i) s += ", ";
                s += displayValue(m->items[i].first, true, depth + 1);
                s += ": ";
                s += displayValue(m->items[i].second, debug, depth + 1);
                if (failed_) return "";
            }
            s += "}";
            return s;
        }
        case OKind::Box: {
            auto* b = static_cast<BoxObj*>(v.obj);
            return "盒(" + displayValue(b->inner, debug, depth + 1) + ")";
        }
        case OKind::Closure: return "<函数>";
        case OKind::Struct: {
            auto* st = static_cast<StructObj*>(v.obj);
            std::string name = st->typeId < prog_.types.size() ? prog_.types[st->typeId].name : "结构";
            std::string s = name + " { ";
            for (size_t i = 0; i < st->fields.size(); ++i) {
                if (i) s += ", ";
                std::string fname = (st->typeId < prog_.types.size() &&
                                     i < prog_.types[st->typeId].fields.size())
                                        ? prog_.types[st->typeId].fields[i]
                                        : ("字段" + std::to_string(i));
                s += fname + ": " + displayValue(st->fields[i], debug, depth + 1);
                if (failed_) return "";
            }
            s += " }";
            return s;
        }
        case OKind::Enum: {
            auto* en = static_cast<EnumObj*>(v.obj);
            const TypeInfo* ti = en->typeId < prog_.types.size() ? &prog_.types[en->typeId] : nullptr;
            std::string vname = (ti && en->tag >= 0 && en->tag < (int)ti->variantNames.size())
                                    ? ti->variantNames[en->tag]
                                    : ("变体" + std::to_string(en->tag));
            if (en->typeId == 0) {
                if (en->tag == 0) return "无";
                return "有(" + displayValue(en->payload.empty() ? Value::unit() : en->payload[0], debug, depth + 1) + ")";
            }
            if (en->typeId == 1) {
                Value pl = en->payload.empty() ? Value::unit() : en->payload[0];
                return vname + "(" + displayValue(pl, debug, depth + 1) + ")";
            }
            if (en->payload.empty()) return vname;
            std::string s = vname + "(";
            for (size_t i = 0; i < en->payload.size(); ++i) {
                if (i) s += ", ";
                s += displayValue(en->payload[i], debug, depth + 1);
                if (failed_) return "";
            }
            s += ")";
            return s;
        }
    }
    return "()";
}

bool VM::toJson(Value v, std::string& out, std::string& err) {
    JsonWriter writer(prog_);
    out.clear();
    bool ok = writer.write(v, 0, out);
    if (!ok) err = writer.err.empty() ? "JSON 序列化失败" : writer.err;
    return ok;
}

bool VM::parseJsonText(const std::string& text, Value& out, std::string& err) {
    size_t pos = 0;
    err.clear();
    auto fail = [&](const std::string& msg) -> bool {
        if (err.empty())
            err = "JSON 解析失败（位置 " + std::to_string(pos) + "）：" + msg;
        return false;
    };
    auto skipWs = [&]() {
        while (pos < text.size() &&
               (text[pos] == ' ' || text[pos] == '\t' || text[pos] == '\r' || text[pos] == '\n'))
            ++pos;
    };
    auto hexVal = [](char c) -> int {
        if (c >= '0' && c <= '9') return c - '0';
        if (c >= 'a' && c <= 'f') return c - 'a' + 10;
        if (c >= 'A' && c <= 'F') return c - 'A' + 10;
        return -1;
    };
    std::function<bool(uint32_t&)> parseHex4 = [&](uint32_t& cp) -> bool {
        if (pos + 4 > text.size()) return fail("Unicode 转义不完整");
        cp = 0;
        for (int i = 0; i < 4; ++i) {
            int h = hexVal(text[pos + (size_t)i]);
            if (h < 0) return fail("Unicode 转义包含非法十六进制字符");
            cp = (cp << 4) | (uint32_t)h;
        }
        pos += 4;
        return true;
    };
    std::function<bool(Value&)> parseString = [&](Value& result) -> bool {
        if (pos >= text.size() || text[pos] != '"') return fail("期望字符串");
        ++pos;
        std::string content;
        while (pos < text.size()) {
            unsigned char c = (unsigned char)text[pos];
            if (c == '"') {
                ++pos;
                result = Value::object(newText(content));
                return true;
            }
            if (c < 0x20) return fail("字符串中出现未转义的控制字符");
            if (c != '\\') {
                content.push_back((char)c);
                ++pos;
                continue;
            }
            ++pos;
            if (pos >= text.size()) return fail("转义序列不完整");
            char esc = text[pos++];
            switch (esc) {
                case '"': content.push_back('"'); break;
                case '\\': content.push_back('\\'); break;
                case '/': content.push_back('/'); break;
                case 'b': content.push_back('\b'); break;
                case 'f': content.push_back('\f'); break;
                case 'n': content.push_back('\n'); break;
                case 'r': content.push_back('\r'); break;
                case 't': content.push_back('\t'); break;
                case 'u': {
                    uint32_t cp = 0;
                    if (!parseHex4(cp)) return false;
                    if (cp >= 0xD800 && cp <= 0xDBFF) {
                        if (pos + 2 > text.size() || text[pos] != '\\' || text[pos + 1] != 'u')
                            return fail("高位代理项后缺少低位代理项");
                        pos += 2;
                        uint32_t lo = 0;
                        if (!parseHex4(lo)) return false;
                        if (lo < 0xDC00 || lo > 0xDFFF) return fail("低位代理项无效");
                        cp = 0x10000 + ((cp - 0xD800) << 10) + (lo - 0xDC00);
                    } else if (cp >= 0xDC00 && cp <= 0xDFFF) {
                        return fail("出现孤立低位代理项");
                    }
                    content += utf8Encode(cp);
                    break;
                }
                default:
                    return fail("未知的转义序列");
            }
        }
        return fail("字符串未闭合");
    };
    std::function<bool(Value&, int)> parseValue;
    parseValue = [&](Value& result, int depth) -> bool {
        if (depth > 128) return fail("嵌套过深");
        skipWs();
        if (pos >= text.size()) return fail("意外的输入结束");
        char c = text[pos];
        if (c == '"') return parseString(result);
        if (c == '{') {
            ++pos;
            MapObj* map = newMap();
            Value mv = Value::object(map);
            rootPush(mv);
            skipWs();
            if (pos < text.size() && text[pos] == '}') {
                ++pos;
                result = mv;
                rootPop();
                return true;
            }
            for (;;) {
                skipWs();
                if (pos >= text.size() || text[pos] != '"') {
                    rootPop();
                    return fail("对象的键必须为字符串");
                }
                Value key;
                if (!parseString(key)) {
                    rootPop();
                    return false;
                }
                rootPush(key);
                skipWs();
                if (pos >= text.size() || text[pos] != ':') {
                    rootPop();
                    rootPop();
                    return fail("对象的键后缺少 ':'");
                }
                ++pos;
                Value val;
                if (!parseValue(val, depth + 1)) {
                    rootPop();
                    rootPop();
                    return false;
                }
                const std::string& ktext = static_cast<TextObj*>(key.obj)->data;
                bool replaced = false;
                for (auto& kv : map->items) {
                    if (kv.first.isObj(OKind::Text) &&
                        static_cast<TextObj*>(kv.first.obj)->data == ktext) {
                        kv.second = val;
                        replaced = true;
                        break;
                    }
                }
                if (!replaced) map->items.push_back({key, val});
                rootPop();
                skipWs();
                if (pos < text.size() && text[pos] == ',') {
                    ++pos;
                    continue;
                }
                if (pos < text.size() && text[pos] == '}') {
                    ++pos;
                    result = mv;
                    rootPop();
                    return true;
                }
                rootPop();
                return fail("对象成员之间缺少 ',' 或 '}'");
            }
        }
        if (c == '[') {
            ++pos;
            ListObj* list = newList();
            Value lv = Value::object(list);
            rootPush(lv);
            skipWs();
            if (pos < text.size() && text[pos] == ']') {
                ++pos;
                result = lv;
                rootPop();
                return true;
            }
            for (;;) {
                Value elem;
                if (!parseValue(elem, depth + 1)) {
                    rootPop();
                    return false;
                }
                list->items.push_back(elem);
                skipWs();
                if (pos < text.size() && text[pos] == ',') {
                    ++pos;
                    continue;
                }
                if (pos < text.size() && text[pos] == ']') {
                    ++pos;
                    result = lv;
                    rootPop();
                    return true;
                }
                rootPop();
                return fail("数组元素之间缺少 ',' 或 ']'");
            }
        }
        if (text.compare(pos, 4, "true") == 0) {
            pos += 4;
            result = Value::boolean(true);
            return true;
        }
        if (text.compare(pos, 5, "false") == 0) {
            pos += 5;
            result = Value::boolean(false);
            return true;
        }
        if (text.compare(pos, 4, "null") == 0) {
            pos += 4;
            result = Value::unit();
            return true;
        }
        if (c == '-' || (c >= '0' && c <= '9')) {
            size_t start = pos;
            if (text[pos] == '-') ++pos;
            if (pos >= text.size() || text[pos] < '0' || text[pos] > '9')
                return fail("数字格式无效");
            if (text[pos] == '0') {
                ++pos;
                if (pos < text.size() && text[pos] >= '0' && text[pos] <= '9')
                    return fail("数字不能包含前导零");
            } else {
                while (pos < text.size() && text[pos] >= '0' && text[pos] <= '9') ++pos;
            }
            bool isFloat = false;
            if (pos < text.size() && text[pos] == '.') {
                isFloat = true;
                ++pos;
                if (pos >= text.size() || text[pos] < '0' || text[pos] > '9')
                    return fail("小数点后缺少数字");
                while (pos < text.size() && text[pos] >= '0' && text[pos] <= '9') ++pos;
            }
            if (pos < text.size() && (text[pos] == 'e' || text[pos] == 'E')) {
                isFloat = true;
                ++pos;
                if (pos < text.size() && (text[pos] == '+' || text[pos] == '-')) ++pos;
                if (pos >= text.size() || text[pos] < '0' || text[pos] > '9')
                    return fail("指数部分缺少数字");
                while (pos < text.size() && text[pos] >= '0' && text[pos] <= '9') ++pos;
            }
            std::string token = text.substr(start, pos - start);
            if (!isFloat) {
                int64_t iv = 0;
                if (parseIntString(token, iv)) {
                    result = Value::integer(iv);
                    return true;
                }
            }
            errno = 0;
            char* end = nullptr;
            double dv = std::strtod(token.c_str(), &end);
            if (!end || *end != '\0' || !std::isfinite(dv))
                return fail("数值超出范围或格式无效");
            result = Value::floating(dv);
            return true;
        }
        return fail("非法字符 '" + std::string(1, c) + "'");
    };
    Value parsed;
    if (!parseValue(parsed, 0)) return false;
    skipWs();
    if (pos != text.size()) return fail("值后存在多余内容");
    out = parsed;
    return true;
}

bool VM::valueToIndex(Value v, int64_t& out) const {
    if (v.kind != VK::Int) return false;
    out = v.i;
    return true;
}

std::string VM::typeNameOf(Value v) const {
    switch (v.kind) {
        case VK::Unit: return "无";
        case VK::Bool: return "布尔";
        case VK::Int: return "整数";
        case VK::Float: return "浮点";
        case VK::Char: return "字符";
        case VK::Obj:
            if (!v.obj) return "无";
            switch (v.obj->kind) {
                case OKind::Text: return "文本";
                case OKind::List: return "列表";
                case OKind::Map: return "映射";
                case OKind::Box: return "盒";
                case OKind::Closure: return "函数";
                case OKind::Struct:
                case OKind::Enum: {
                    uint32_t id = v.obj->typeId;
                    return id < prog_.types.size() ? prog_.types[id].name : "未知";
                }
            }
    }
    return "未知";
}

bool VM::valuesEqual(Value a, Value b, int depth) const {
    if (depth > 32) return a.kind == VK::Obj && b.kind == VK::Obj && a.obj == b.obj;
    bool an = a.kind == VK::Int || a.kind == VK::Float;
    bool bn = b.kind == VK::Int || b.kind == VK::Float;
    if (an && bn) {
        if (a.kind == VK::Int && b.kind == VK::Int) return a.i == b.i;
        double x = a.kind == VK::Float ? a.f : (double)a.i;
        double y = b.kind == VK::Float ? b.f : (double)b.i;
        return x == y;
    }
    if (a.kind != b.kind) return false;
    switch (a.kind) {
        case VK::Unit: return true;
        case VK::Bool: return a.b == b.b;
        case VK::Int: return a.i == b.i;
        case VK::Float: return a.f == b.f;
        case VK::Char: return a.ch == b.ch;
        case VK::Obj: {
            if (!a.obj || !b.obj) return a.obj == b.obj;
            if (a.obj == b.obj) return true;
            if (a.obj->kind != b.obj->kind) return false;
            switch (a.obj->kind) {
                case OKind::Text:
                    return static_cast<TextObj*>(a.obj)->data == static_cast<TextObj*>(b.obj)->data;
                case OKind::List: {
                    auto* la = static_cast<ListObj*>(a.obj);
                    auto* lb = static_cast<ListObj*>(b.obj);
                    if (la->items.size() != lb->items.size()) return false;
                    for (size_t i = 0; i < la->items.size(); ++i)
                        if (!valuesEqual(la->items[i], lb->items[i], depth + 1)) return false;
                    return true;
                }
                case OKind::Map: {
                    auto* ma = static_cast<MapObj*>(a.obj);
                    auto* mb = static_cast<MapObj*>(b.obj);
                    if (ma->items.size() != mb->items.size()) return false;
                    for (const auto& kv : ma->items) {
                        bool found = false;
                        for (const auto& kvb : mb->items) {
                            if (valuesEqual(kv.first, kvb.first, depth + 1)) {
                                if (!valuesEqual(kv.second, kvb.second, depth + 1)) return false;
                                found = true;
                                break;
                            }
                        }
                        if (!found) return false;
                    }
                    return true;
                }
                case OKind::Struct: {
                    auto* sa = static_cast<StructObj*>(a.obj);
                    auto* sb = static_cast<StructObj*>(b.obj);
                    if (sa->typeId != sb->typeId || sa->fields.size() != sb->fields.size()) return false;
                    for (size_t i = 0; i < sa->fields.size(); ++i)
                        if (!valuesEqual(sa->fields[i], sb->fields[i], depth + 1)) return false;
                    return true;
                }
                case OKind::Enum: {
                    auto* ea = static_cast<EnumObj*>(a.obj);
                    auto* eb = static_cast<EnumObj*>(b.obj);
                    if (ea->typeId != eb->typeId || ea->tag != eb->tag ||
                        ea->payload.size() != eb->payload.size()) return false;
                    for (size_t i = 0; i < ea->payload.size(); ++i)
                        if (!valuesEqual(ea->payload[i], eb->payload[i], depth + 1)) return false;
                    return true;
                }
                case OKind::Box:
                case OKind::Closure:
                    return false;
            }
        }
    }
    return false;
}

int VM::compareValues(Value a, Value b, bool& ok) const {
    ok = true;
    bool an = a.kind == VK::Int || a.kind == VK::Float;
    bool bn = b.kind == VK::Int || b.kind == VK::Float;
    if (an && bn && (a.kind == VK::Float || b.kind == VK::Float)) {
        double x = a.kind == VK::Float ? a.f : (double)a.i;
        double y = b.kind == VK::Float ? b.f : (double)b.i;
        if (x < y) return -1;
        if (x > y) return 1;
        return 0;
    }
    if (a.kind != b.kind) { ok = false; return 0; }
    switch (a.kind) {
        case VK::Int: return a.i < b.i ? -1 : (a.i > b.i ? 1 : 0);
        case VK::Float: return a.f < b.f ? -1 : (a.f > b.f ? 1 : 0);
        case VK::Char: return a.ch < b.ch ? -1 : (a.ch > b.ch ? 1 : 0);
        case VK::Bool: return (int)a.b < (int)b.b ? -1 : ((int)a.b > (int)b.b ? 1 : 0);
        case VK::Obj:
            if (a.obj && b.obj && a.obj->kind == OKind::Text && b.obj->kind == OKind::Text) {
                auto& x = static_cast<TextObj*>(a.obj)->data;
                auto& y = static_cast<TextObj*>(b.obj)->data;
                if (x < y) return -1;
                if (x > y) return 1;
                return 0;
            }
            ok = false;
            return 0;
        default:
            ok = false;
            return 0;
    }
}

std::string VM::formatWithSpec(Value v, const std::string& spec) {
    int width = 0;
    int precision = -1;
    std::string align;   // 左 / 右 / 中
    int base = 10;
    std::string fill = " ";
    std::string signMode;
    bool zeroFill = false;
    bool debug = false;
    bool fillExplicit = false;
    // 解析 "键=值" 列表
    size_t i = 0;
    while (i <= spec.size()) {
        size_t comma = spec.find(',', i);
        std::string item = trimText(spec.substr(i, comma == std::string::npos ? std::string::npos : comma - i));
        if (!item.empty()) {
            size_t eq = item.find('=');
            std::string key = trimText(eq == std::string::npos ? item : item.substr(0, eq));
            std::string val = eq == std::string::npos ? "" : trimText(item.substr(eq + 1));
            if (key == "宽度") {
                width = 0;
                for (char c : val) if (c >= '0' && c <= '9') width = width * 10 + (c - '0');
            } else if (key == "精度") {
                precision = 0;
                for (char c : val) if (c >= '0' && c <= '9') precision = precision * 10 + (c - '0');
            } else if (key == "对齐") {
                if (val == "左") align = "左";
                else if (val == "右") align = "右";
                else if (val == "中") align = "中";
            } else if (key == "进制") {
                if (val == "二" || val == "二进制") base = 2;
                else if (val == "八" || val == "八进制") base = 8;
                else if (val == "十六" || val == "十六进制") base = 16;
                else base = 10;
            } else if (key == "填充") {
                if (!val.empty()) { fill = val; fillExplicit = true; }
            } else if (key == "符号") {
                signMode = val;
            } else if (key == "零填充") {
                zeroFill = (val.empty() || val == "真" || val == "true");
            } else if (key == "调试") {
                debug = (val.empty() || val == "真" || val == "true");
            }
        }
        if (comma == std::string::npos) break;
        i = comma + 1;
    }
    if (zeroFill && !fillExplicit) fill = "0";
    std::string text;
    if (debug) {
        text = displayValue(v, true, 0);
    } else if (v.kind == VK::Int) {
        if (base == 10) {
            bool neg = v.i < 0;
            uint64_t mag = neg ? (uint64_t)(-(v.i + 1)) + 1ULL : (uint64_t)v.i;
            text = std::to_string(mag);
            if (neg) text = "-" + text;
            else if (signMode == "+" || signMode == "加号") text = "+" + text;
        } else {
            text = radixString(v.i, base);
            if (signMode == "+" || signMode == "加号") {
                if (!text.empty() && text[0] != '-') text = "+" + text;
            }
        }
    } else if (v.kind == VK::Float) {
        if (precision >= 0 && std::isfinite(v.f)) {
            char buf[512];
            int n = std::snprintf(buf, sizeof(buf), "%.*f", precision, v.f);
            text = (n > 0) ? std::string(buf, (size_t)n) : formatDouble(v.f);
        } else {
            text = formatDouble(v.f);
        }
        if ((signMode == "+" || signMode == "加号") && !text.empty() && text[0] != '-' &&
            text.rfind("inf", 0) != 0 && text.rfind("NaN", 0) != 0) {
            text = "+" + text;
        }
    } else {
        text = displayValue(v, false, 0);
    }
    if (failed_) return "";
    if (width > 0) {
        size_t len = utf8Length(text);
        if ((int)len < width) {
            size_t pad = (size_t)width - len;
            std::string leftPad, rightPad;
            bool numeric = v.kind == VK::Int || v.kind == VK::Float;
            std::string effAlign = align;
            if (effAlign.empty()) effAlign = numeric ? "右" : "左";
            if (zeroFill && numeric && base == 10) {
                // 零填充：符号保留在前，零插在符号后
                std::string sign;
                if (!text.empty() && (text[0] == '-' || text[0] == '+')) {
                    sign = text.substr(0, 1);
                    text = text.substr(1);
                }
                std::string zeros;
                for (size_t k = 0; k < pad; ++k) zeros += fill;
                text = sign + zeros + text;
            } else if (effAlign == "右") {
                for (size_t k = 0; k < pad; ++k) leftPad += fill;
            } else if (effAlign == "中") {
                size_t l = pad / 2;
                for (size_t k = 0; k < l; ++k) leftPad += fill;
                for (size_t k = l; k < pad; ++k) rightPad += fill;
            } else {
                for (size_t k = 0; k < pad; ++k) rightPad += fill;
            }
            text = leftPad + text + rightPad;
        }
    }
    return text;
}

// ------------------------- 调用与内建 -------------------------

void VM::invokeFunction(int fnId, std::vector<Value> args, int callerDst,
                        const std::vector<Value>* captures) {
    if (fnId < 0 || fnId >= (int)prog_.funcs.size()) {
        fail("李R1006", "函数编号无效", currentLine());
        return;
    }
    const FnInfo& fn = prog_.funcs[fnId];
    if ((int)args.size() != fn.paramCount) {
        fail("李R1006", "函数 '" + fn.name + "' 需要 " + std::to_string(fn.paramCount) +
                          " 个参数，但提供了 " + std::to_string(args.size()) + " 个", currentLine());
        return;
    }
    Frame fr;
    fr.fnId = fnId;
    fr.pc = 0;
    fr.callerDst = callerDst;
    fr.regs.assign((size_t)std::max(fn.regCount, fn.paramCount), Value());
    for (size_t i = 0; i < args.size(); ++i) fr.regs[i] = args[i];
    if (captures) fr.captures = *captures;
    frames_.push_back(std::move(fr));
}

Value VM::callSync(Value callee, const std::vector<Value>& args) {
    if (failed_) return Value::unit();
    if (!isClosure(callee)) {
        fail("李R1007", "值不可调用：期望 函数 类型，实际为 " + typeNameOf(callee), currentLine());
        return Value::unit();
    }
    ClosureObj* cl = static_cast<ClosureObj*>(callee.obj);
    int line = currentLine();
    const FnInfo* fn = cl->fnId >= 0 && cl->fnId < (int)prog_.funcs.size() ? &prog_.funcs[cl->fnId] : nullptr;
    if (!fn) {
        fail("李R1006", "闭包函数编号无效", line);
        return Value::unit();
    }
    if ((int)args.size() != fn->paramCount) {
        fail("李R1006", "函数 '" + fn->name + "' 需要 " + std::to_string(fn->paramCount) +
                          " 个参数，但提供了 " + std::to_string(args.size()) + " 个", line);
        return Value::unit();
    }
    size_t base = frames_.size();
    invokeFunction(cl->fnId, args, -1, &cl->captures);
    if (failed_) return Value::unit();
    runLoop(base);
    if (failed_) return Value::unit();
    return lastResult_;
}

bool VM::invokeUserMethod(Value recv, const std::string& method,
                          const std::vector<Value>& args, int callerDst) {
    if (recv.kind != VK::Obj || !recv.obj) return false;
    uint32_t tid = recv.obj->typeId;
    if (recv.obj->kind == OKind::Box) {
        // 盒<T> 自动解引用一层查找用户方法
        Value inner = static_cast<BoxObj*>(recv.obj)->inner;
        if (inner.kind == VK::Obj && inner.obj &&
            (inner.obj->kind == OKind::Struct || inner.obj->kind == OKind::Enum)) {
            return invokeUserMethod(inner, method, args, callerDst);
        }
        return false;
    }
    if (recv.obj->kind != OKind::Struct && recv.obj->kind != OKind::Enum) return false;
    if (tid >= prog_.types.size()) return false;
    const TypeInfo& ti = prog_.types[tid];
    for (const auto& m : ti.methods) {
        if (m.first == method) {
            std::vector<Value> full;
            full.reserve(args.size() + 1);
            full.push_back(recv);
            for (const auto& a : args) full.push_back(a);
            invokeFunction(m.second, std::move(full), callerDst, nullptr);
            return true;
        }
    }
    return false;
}

bool VM::execBuiltin(int builtinId, const std::vector<Value>& args, Value& out, int line) {
    int bid = -builtinId - 1;
    if (bid < 0 || bid >= (int)Builtin::Count) {
        fail("李R1016", "内置函数编号无效", line);
        return false;
    }
    Builtin b = (Builtin)bid;
    out = Value::unit();
    auto argText = [&](size_t i) -> std::string {
        return i < args.size() ? display(args[i], false) : std::string();
    };
    auto makeFailedResult = [&](const std::string& msg) -> Value {
        Value errv = Value::object(newText(msg));
        rootPush(errv);
        Value r = makeResult(false, errv);
        rootPop();
        return r;
    };
    auto makeOkResult = [&](Value v) -> Value {
        rootPush(v);
        Value r = makeResult(true, v);
        rootPop();
        return r;
    };
    switch (b) {
        case Builtin::Print:
        case Builtin::DebugPrint: {
            bool dbg = b == Builtin::DebugPrint;
            std::string buffer;
            for (const auto& v : args) {
                buffer += display(v, dbg);
                if (failed_) return false;
            }
            buffer.push_back('\n');
            std::fwrite(buffer.data(), 1, buffer.size(), stdout);
            std::fflush(stdout);
            return true;
        }
        case Builtin::Terminate: {
            fail("李R1001", "程序终止：" + argText(0), line);
            return false;
        }
        case Builtin::Assert: {
            if (args.empty() || args[0].kind != VK::Bool) {
                fail("李R1008", "断言 的第一个参数必须为 布尔 类型", line);
                return false;
            }
            if (!args[0].b) {
                std::string msg = args.size() > 1 ? argText(1) : "断言失败";
                fail("李R1008", msg, line);
                return false;
            }
            return true;
        }
        case Builtin::ToText:
            out = Value::object(newText(argText(0)));
            return true;
        case Builtin::ToDebugText:
            out = Value::object(newText(args.empty() ? "()" : display(args[0], true)));
            return true;
        case Builtin::ParseInt: {
            if (args.empty() || !args[0].isObj(OKind::Text)) {
                fail("李R1019", "解析整数 需要 文本 参数", line);
                return false;
            }
            const std::string& s = static_cast<TextObj*>(args[0].obj)->data;
            int64_t val = 0;
            if (parseIntString(s, val)) {
                out = makeResult(true, Value::integer(val));
            } else {
                Value err = Value::object(newText("无法解析整数：'" + s + "'"));
                rootPush(err);
                out = makeResult(false, err);
                rootPop();
            }
            return true;
        }
        case Builtin::ParseFloat: {
            if (args.empty() || !args[0].isObj(OKind::Text)) {
                fail("李R1019", "解析浮点 需要 文本 参数", line);
                return false;
            }
            const std::string& s = static_cast<TextObj*>(args[0].obj)->data;
            double val = 0.0;
            if (parseFloatString(s, val)) {
                out = makeResult(true, Value::floating(val));
            } else {
                Value err = Value::object(newText("无法解析浮点：'" + s + "'"));
                rootPush(err);
                out = makeResult(false, err);
                rootPop();
            }
            return true;
        }
        case Builtin::Abs: {
            if (args.empty()) { fail("李R1019", "绝对值 需要 1 个参数", line); return false; }
            if (args[0].kind == VK::Int) {
                int64_t v = args[0].i;
                if (v == INT64_MIN) {
                    if (overflowCheck_) { fail("李R1020", "整数取绝对值溢出", line); return false; }
                    out = Value::integer(v);
                } else {
                    out = Value::integer(v < 0 ? -v : v);
                }
            } else if (args[0].kind == VK::Float) {
                out = Value::floating(std::fabs(args[0].f));
            } else {
                fail("李R1019", "绝对值 需要数值参数", line);
                return false;
            }
            return true;
        }
        case Builtin::Sqrt: {
            double x = 0.0;
            if (args.empty() || !numericToDouble(args[0], x)) {
                fail("李R1019", "平方根 需要数值参数", line);
                return false;
            }
            if (x < 0) { fail("李R1021", "平方根 的参数不能为负数", line); return false; }
            out = Value::floating(std::sqrt(x));
            return true;
        }
        case Builtin::Floor:
        case Builtin::Ceil: {
            if (args.empty()) { fail("李R1019", "取整 需要 1 个参数", line); return false; }
            double x = 0.0;
            if (args[0].kind == VK::Int) { out = args[0]; return true; }
            if (!numericToDouble(args[0], x)) {
                fail("李R1019", "取整 需要数值参数", line);
                return false;
            }
            double r = b == Builtin::Floor ? std::floor(x) : std::ceil(x);
            if (!(r >= (double)INT64_MIN && r < 9223372036854775808.0)) {
                fail("李R1020", "取整结果超出整数范围", line);
                return false;
            }
            out = Value::integer((int64_t)r);
            return true;
        }
        case Builtin::Max:
        case Builtin::Min: {
            if (args.size() != 2) { fail("李R1019", "最大值/最小值 需要 2 个参数", line); return false; }
            bool ok = false;
            int c = compareValues(args[0], args[1], ok);
            if (!ok) { fail("李R1013", "最大值/最小值 需要可比较的数值参数", line); return false; }
            bool takeFirst = (b == Builtin::Max) ? (c >= 0) : (c <= 0);
            out = takeFirst ? args[0] : args[1];
            return true;
        }
        case Builtin::Len: {
            if (args.empty()) { fail("李R1019", "长度 需要 1 个参数", line); return false; }
            const Value& v = args[0];
            if (v.isObj(OKind::Text)) {
                out = Value::integer((int64_t)static_cast<TextObj*>(v.obj)->data.size());
            } else if (v.isObj(OKind::List)) {
                out = Value::integer((int64_t)static_cast<ListObj*>(v.obj)->items.size());
            } else if (v.isObj(OKind::Map)) {
                out = Value::integer((int64_t)static_cast<MapObj*>(v.obj)->items.size());
            } else {
                fail("李R1019", "长度 不支持类型 " + typeNameOf(v), line);
                return false;
            }
            return true;
        }
        case Builtin::ReadFile: {
            if (args.empty() || !args[0].isObj(OKind::Text)) {
                fail("李R1019", "读取文件 需要 文本路径", line);
                return false;
            }
            std::string path = static_cast<TextObj*>(args[0].obj)->data;
            FILE* fp = std::fopen(path.c_str(), "rb");
            if (!fp) {
                Value err = Value::object(newText("无法读取文件：'" + path + "'"));
                rootPush(err);
                out = makeResult(false, err);
                rootPop();
                return true;
            }
            std::string content;
            char buf[8192];
            size_t n = 0;
            while ((n = std::fread(buf, 1, sizeof(buf), fp)) > 0) content.append(buf, n);
            std::fclose(fp);
            Value okv = Value::object(newText(content));
            rootPush(okv);
            out = makeResult(true, okv);
            rootPop();
            return true;
        }
        case Builtin::WriteFile: {
            if (args.size() < 2 || !args[0].isObj(OKind::Text) || !args[1].isObj(OKind::Text)) {
                fail("李R1019", "写入文件 需要 文本路径 与 文本内容", line);
                return false;
            }
            std::string path = static_cast<TextObj*>(args[0].obj)->data;
            const std::string& content = static_cast<TextObj*>(args[1].obj)->data;
            FILE* fp = std::fopen(path.c_str(), "wb");
            if (!fp) {
                Value err = Value::object(newText("无法写入文件：'" + path + "'"));
                rootPush(err);
                out = makeResult(false, err);
                rootPop();
                return true;
            }
            size_t written = std::fwrite(content.data(), 1, content.size(), fp);
            std::fclose(fp);
            if (written != content.size()) {
                Value err = Value::object(newText("写入文件不完整：'" + path + "'"));
                rootPush(err);
                out = makeResult(false, err);
                rootPop();
                return true;
            }
            out = makeResult(true, Value::unit());
            return true;
        }
        case Builtin::Env: {
            if (args.empty() || !args[0].isObj(OKind::Text)) {
                fail("李R1019", "环境变量 需要 文本名称", line);
                return false;
            }
            std::string name = static_cast<TextObj*>(args[0].obj)->data;
            const char* v = std::getenv(name.c_str());
            if (!v) {
                out = makeOption(false, Value::unit());
            } else {
                Value tv = Value::object(newText(v));
                rootPush(tv);
                out = makeOption(true, tv);
                rootPop();
            }
            return true;
        }
        case Builtin::Args: {
            ListObj* list = newList();
            Value lv = Value::object(list);
            rootPush(lv);
            for (const auto& s : programArgs_) {
                list->items.push_back(Value::object(newText(s)));
            }
            out = lv;
            rootPop();
            return true;
        }
        case Builtin::ClockMs: {
            auto now = std::chrono::steady_clock::now();
            auto ms = std::chrono::duration_cast<std::chrono::milliseconds>(now - startTime_).count();
            out = Value::integer((int64_t)ms);
            return true;
        }
        case Builtin::RandomInt: {
            if (args.size() != 2 || args[0].kind != VK::Int || args[1].kind != VK::Int) {
                fail("李R1019", "随机整数 需要 2 个整数参数", line);
                return false;
            }
            int64_t lo = args[0].i, hi = args[1].i;
            if (lo > hi) { fail("李R1022", "随机整数 的下界不能大于上界", line); return false; }
            uint64_t span = (uint64_t)hi - (uint64_t)lo + 1ULL;
            rngState_ ^= rngState_ >> 12;
            rngState_ ^= rngState_ << 25;
            rngState_ ^= rngState_ >> 27;
            uint64_t rnd = rngState_ * 2685821657736338717ULL;
            if (span == 0) out = Value::integer((int64_t)(rnd + (uint64_t)lo));
            else out = Value::integer((int64_t)((uint64_t)lo + rnd % span));
            return true;
        }
        case Builtin::GcHint:
            collect();
            out = Value::unit();
            return true;
        case Builtin::GcFull:
            collect();
            out = Value::integer((int64_t)lastCollected_);
            return true;
        case Builtin::AllocCount:
            out = Value::integer((int64_t)allocCount_);
            return true;
        case Builtin::TypeName:
            out = Value::object(newText(args.empty() ? "无" : typeNameOf(args[0])));
            return true;
        case Builtin::FormatValue: {
            if (args.size() < 2 || !args[1].isObj(OKind::Text)) {
                fail("李R1019", "格式化值 需要 值与 文本 说明符", line);
                return false;
            }
            std::string spec = static_cast<TextObj*>(args[1].obj)->data;
            std::string formatted = formatWithSpec(args[0], spec);
            if (failed_) return false;
            out = Value::object(newText(formatted));
            return true;
        }
        case Builtin::Pow: {
            if (args.size() != 2) { fail("李R1019", "幂 需要 2 个参数", line); return false; }
            if (args[0].kind == VK::Int && args[1].kind == VK::Int) {
                int64_t exp = args[1].i;
                if (exp < 0) {
                    fail("李R1019", "整数 幂 的指数不能为负数", line);
                    return false;
                }
                int64_t base = args[0].i;
                int64_t result = 1;
                int64_t cur = base;
                bool ovf = false;
                while (exp > 0) {
                    if (exp & 1) {
                        int64_t z = 0;
#if defined(__GNUC__) || defined(__clang__)
                        if (__builtin_mul_overflow(result, cur, &z)) ovf = true;
#else
                        z = (int64_t)((uint64_t)result * (uint64_t)cur);
#endif
                        result = z;
                    }
                    exp >>= 1;
                    if (exp > 0) {
                        int64_t z = 0;
#if defined(__GNUC__) || defined(__clang__)
                        if (__builtin_mul_overflow(cur, cur, &z)) ovf = true;
#else
                        z = (int64_t)((uint64_t)cur * (uint64_t)cur);
#endif
                        cur = z;
                    }
                }
                if (ovf && overflowCheck_) {
                    fail("李R1020", "整数 幂 运算溢出", line);
                    return false;
                }
                out = Value::integer(result);
                return true;
            }
            double x = 0.0, y = 0.0;
            if (!numericToDouble(args[0], x) || !numericToDouble(args[1], y)) {
                fail("李R1019", "幂 需要数值参数", line);
                return false;
            }
            out = Value::floating(std::pow(x, y));
            return true;
        }
        case Builtin::Round: {
            if (args.size() != 1) { fail("李R1019", "四舍五入 需要 1 个参数", line); return false; }
            if (args[0].kind == VK::Int) { out = args[0]; return true; }
            double x = 0.0;
            if (!numericToDouble(args[0], x) || !std::isfinite(x)) {
                fail("李R1019", "四舍五入 需要有限数值参数", line);
                return false;
            }
            double r = std::round(x);
            if (!(r >= -9223372036854775808.0 && r < 9223372036854775808.0)) {
                fail("李R1020", "四舍五入结果超出整数范围", line);
                return false;
            }
            out = Value::integer((int64_t)r);
            return true;
        }
        case Builtin::Log:
        case Builtin::Exp:
        case Builtin::Sin:
        case Builtin::Cos:
        case Builtin::Tan: {
            if (args.size() != 1) { fail("李R1019", "数学函数 需要 1 个参数", line); return false; }
            double x = 0.0;
            if (!numericToDouble(args[0], x)) {
                fail("李R1019", "数学函数 需要数值参数", line);
                return false;
            }
            double r = 0.0;
            if (b == Builtin::Log) {
                if (x <= 0.0) {
                    fail("李R1021", "对数 的参数必须为正数", line);
                    return false;
                }
                r = std::log(x);
            } else if (b == Builtin::Exp) r = std::exp(x);
            else if (b == Builtin::Sin) r = std::sin(x);
            else if (b == Builtin::Cos) r = std::cos(x);
            else r = std::tan(x);
            out = Value::floating(r);
            return true;
        }
        case Builtin::Join: {
            if (args.size() != 2 || !args[0].isObj(OKind::List) || !args[1].isObj(OKind::Text)) {
                fail("李R1019", "连接 需要 列表 与 文本分隔符", line);
                return false;
            }
            auto* list = static_cast<ListObj*>(args[0].obj);
            const std::string& sep = static_cast<TextObj*>(args[1].obj)->data;
            std::string result;
            for (size_t i = 0; i < list->items.size(); ++i) {
                if (i) result += sep;
                result += display(list->items[i], false);
                if (failed_) return false;
            }
            out = Value::object(newText(result));
            return true;
        }
        case Builtin::HexEncode: {
            if (args.size() != 1 || !args[0].isObj(OKind::Text)) {
                fail("李R1019", "十六进制编码 需要 文本 参数", line);
                return false;
            }
            out = Value::object(newText(hexEncode(static_cast<TextObj*>(args[0].obj)->data)));
            return true;
        }
        case Builtin::HexDecode: {
            if (args.size() != 1 || !args[0].isObj(OKind::Text)) {
                fail("李R1019", "十六进制解码 需要 文本 参数", line);
                return false;
            }
            std::string decoded, err;
            if (!hexDecode(static_cast<TextObj*>(args[0].obj)->data, decoded, err)) {
                out = makeFailedResult(err);
                return true;
            }
            out = makeOkResult(Value::object(newText(decoded)));
            return true;
        }
        case Builtin::Base64Encode: {
            if (args.size() != 1 || !args[0].isObj(OKind::Text)) {
                fail("李R1019", "Base64编码 需要 文本 参数", line);
                return false;
            }
            out = Value::object(newText(base64Encode(static_cast<TextObj*>(args[0].obj)->data)));
            return true;
        }
        case Builtin::Base64Decode: {
            if (args.size() != 1 || !args[0].isObj(OKind::Text)) {
                fail("李R1019", "Base64解码 需要 文本 参数", line);
                return false;
            }
            std::string decoded, err;
            if (!base64Decode(static_cast<TextObj*>(args[0].obj)->data, decoded, err)) {
                out = makeFailedResult(err);
                return true;
            }
            out = makeOkResult(Value::object(newText(decoded)));
            return true;
        }
        case Builtin::ToJson: {
            if (args.size() != 1) { fail("李R1019", "转JSON 需要 1 个参数", line); return false; }
            std::string json, err;
            if (!toJson(args[0], json, err)) {
                out = makeFailedResult(err);
                return true;
            }
            out = makeOkResult(Value::object(newText(json)));
            return true;
        }
        case Builtin::ParseJson: {
            if (args.size() != 1 || !args[0].isObj(OKind::Text)) {
                fail("李R1019", "解析JSON 需要 文本 参数", line);
                return false;
            }
            Value parsed;
            std::string err;
            if (!parseJsonText(static_cast<TextObj*>(args[0].obj)->data, parsed, err)) {
                out = makeFailedResult(err);
                return true;
            }
            out = makeOkResult(parsed);
            return true;
        }
        case Builtin::FileExists: {
            if (args.size() != 1 || !args[0].isObj(OKind::Text)) {
                fail("李R1019", "文件存在 需要 文本路径", line);
                return false;
            }
            std::error_code ec;
            bool exists = fs::exists(fs::path(static_cast<TextObj*>(args[0].obj)->data), ec);
            out = Value::boolean(exists && !ec);
            return true;
        }
        case Builtin::RemoveFile: {
            if (args.size() != 1 || !args[0].isObj(OKind::Text)) {
                fail("李R1019", "删除文件 需要 文本路径", line);
                return false;
            }
            const std::string& path = static_cast<TextObj*>(args[0].obj)->data;
            std::error_code ec;
            bool removed = fs::remove(fs::path(path), ec);
            if (ec) {
                out = makeFailedResult("删除文件失败：" + ec.message());
                return true;
            }
            if (!removed) {
                out = makeFailedResult("文件不存在：'" + path + "'");
                return true;
            }
            out = makeOkResult(Value::unit());
            return true;
        }
        case Builtin::MakeDir: {
            if (args.size() != 1 || !args[0].isObj(OKind::Text)) {
                fail("李R1019", "创建目录 需要 文本路径", line);
                return false;
            }
            const std::string& path = static_cast<TextObj*>(args[0].obj)->data;
            if (path.empty()) {
                out = makeFailedResult("目录路径不能为空");
                return true;
            }
            std::error_code ec;
            fs::create_directories(fs::path(path), ec);
            if (ec) {
                out = makeFailedResult("创建目录失败：" + ec.message());
                return true;
            }
            out = makeOkResult(Value::unit());
            return true;
        }
        case Builtin::ListDir: {
            if (args.size() != 1 || !args[0].isObj(OKind::Text)) {
                fail("李R1019", "目录列表 需要 文本路径", line);
                return false;
            }
            const std::string& path = static_cast<TextObj*>(args[0].obj)->data;
            std::error_code ec;
            fs::directory_iterator it(fs::path(path), ec);
            if (ec) {
                out = makeFailedResult("读取目录失败：" + ec.message());
                return true;
            }
            std::vector<std::string> names;
            fs::directory_iterator end;
            while (it != end) {
                names.push_back(it->path().filename().string());
                it.increment(ec);
                if (ec) {
                    out = makeFailedResult("读取目录失败：" + ec.message());
                    return true;
                }
            }
            std::sort(names.begin(), names.end());
            ListObj* list = newList();
            Value lv = Value::object(list);
            rootPush(lv);
            for (const auto& name : names) {
                list->items.push_back(Value::object(newText(name)));
            }
            Value r = makeResult(true, lv);
            rootPop();
            out = r;
            return true;
        }
        case Builtin::PathJoin: {
            if (args.size() != 2 || !args[0].isObj(OKind::Text) || !args[1].isObj(OKind::Text)) {
                fail("李R1019", "路径拼接 需要 2 个 文本 参数", line);
                return false;
            }
            const std::string& a = static_cast<TextObj*>(args[0].obj)->data;
            const std::string& b = static_cast<TextObj*>(args[1].obj)->data;
            std::string joined;
            if (a.empty()) joined = b;
            else if (b.empty()) joined = a;
            else if (a.back() == '/' || a.back() == '\\') joined = a + b;
            else joined = a + "/" + b;
            out = Value::object(newText(joined));
            return true;
        }
        case Builtin::CurrentDir: {
            std::error_code ec;
            fs::path p = fs::current_path(ec);
            if (ec) {
                out = makeFailedResult("无法获取当前目录：" + ec.message());
                return true;
            }
            out = makeOkResult(Value::object(newText(p.string())));
            return true;
        }
        case Builtin::TimestampSec: {
            auto secs = std::chrono::duration_cast<std::chrono::seconds>(
                            std::chrono::system_clock::now().time_since_epoch())
                            .count();
            out = Value::integer((int64_t)secs);
            return true;
        }
        case Builtin::SleepMs: {
            if (args.size() != 1 || args[0].kind != VK::Int || args[0].i < 0) {
                fail("李R1019", "休眠毫秒 需要非负整数", line);
                return false;
            }
            std::this_thread::sleep_for(std::chrono::milliseconds(args[0].i));
            out = Value::unit();
            return true;
        }
        case Builtin::RunCommand: {
            if (args.size() != 1 || !args[0].isObj(OKind::Text)) {
                fail("李R1019", "执行命令 需要 文本 参数", line);
                return false;
            }
            const std::string& cmd = static_cast<TextObj*>(args[0].obj)->data;
#ifdef _WIN32
            FILE* fp = _popen(cmd.c_str(), "rb");
#else
            FILE* fp = popen(cmd.c_str(), "r");
#endif
            if (!fp) {
                out = makeFailedResult("无法执行命令");
                return true;
            }
            std::string output;
            char buf[4096];
            size_t n = 0;
            while ((n = std::fread(buf, 1, sizeof(buf), fp)) > 0) output.append(buf, n);
#ifdef _WIN32
            int status = _pclose(fp);
            bool ok = (status == 0);
            int exitCode = status;
#else
            int status = pclose(fp);
            bool ok = WIFEXITED(status) && WEXITSTATUS(status) == 0;
            int exitCode = WIFEXITED(status) ? WEXITSTATUS(status) : status;
#endif
            if (ok) {
                out = makeOkResult(Value::object(newText(output)));
            } else {
                out = makeFailedResult("命令执行失败（退出码 " + std::to_string(exitCode) + "）：" + output);
            }
            return true;
        }
        default:
            fail("李R1016", "未实现的内置函数", line);
            return false;
    }
}

bool VM::invokeBuiltinMethod(Value recv, const std::string& method,
                             const std::vector<Value>& args, int callerDst) {
    int line = currentLine();
    auto setOut = [&](Value v) {
        if (callerDst >= 0 && !frames_.empty()) frames_.back().regs[callerDst] = v;
    };
    auto arity = [&](size_t minA, size_t maxA) -> bool {
        if (args.size() < minA || args.size() > maxA) {
            fail("李R1018", "方法 '" + method + "' 参数数量不正确", line);
            return false;
        }
        return true;
    };
    if (recv.kind == VK::Obj && recv.obj) {
        switch (recv.obj->kind) {
            case OKind::Text: {
                auto* t = static_cast<TextObj*>(recv.obj);
                const std::string& s = t->data;
                if (method == "长度" || method == "字节长度") {
                    if (!arity(0, 0)) return true;
                    setOut(Value::integer((int64_t)s.size()));
                    return true;
                }
                if (method == "字符数") {
                    if (!arity(0, 0)) return true;
                    setOut(Value::integer((int64_t)utf8Length(s)));
                    return true;
                }
                if (method == "切片") {
                    if (!arity(1, 2)) return true;
                    int64_t start = 0, end = (int64_t)s.size();
                    if (args[0].kind != VK::Int) { fail("李R1019", "切片起点必须为整数", line); return true; }
                    start = args[0].i;
                    if (args.size() >= 2) {
                        if (args[1].kind != VK::Int) { fail("李R1019", "切片终点必须为整数", line); return true; }
                        end = args[1].i;
                    }
                    if (start < 0 || end > (int64_t)s.size() || start > end ||
                        !isUtf8Boundary(s, (size_t)start) || !isUtf8Boundary(s, (size_t)end)) {
                        fail("李R1004", "文本切片范围无效 [" + std::to_string(start) + ", " +
                                        std::to_string(end) + ")，字节长度 " + std::to_string(s.size()), line);
                        return true;
                    }
                    setOut(Value::object(newText(s.substr((size_t)start, (size_t)(end - start)))));
                    return true;
                }
                if (method == "包含" || method == "开头是" || method == "结尾是") {
                    if (!arity(1, 1)) return true;
                    if (!args[0].isObj(OKind::Text)) { fail("李R1019", method + " 需要 文本 参数", line); return true; }
                    const std::string& sub = static_cast<TextObj*>(args[0].obj)->data;
                    bool r = false;
                    if (method == "包含") r = s.find(sub) != std::string::npos;
                    else if (method == "开头是") r = s.rfind(sub, 0) == 0;
                    else r = s.size() >= sub.size() && s.compare(s.size() - sub.size(), sub.size(), sub) == 0;
                    setOut(Value::boolean(r));
                    return true;
                }
                if (method == "查找") {
                    if (!arity(1, 1)) return true;
                    if (!args[0].isObj(OKind::Text)) { fail("李R1019", "查找 需要 文本 参数", line); return true; }
                    const std::string& sub = static_cast<TextObj*>(args[0].obj)->data;
                    size_t p = s.find(sub);
                    if (p == std::string::npos) {
                        setOut(makeOption(false, Value::unit()));
                    } else {
                        setOut(makeOption(true, Value::integer((int64_t)p)));
                    }
                    return true;
                }
                if (method == "去前缀" || method == "去后缀") {
                    if (!arity(1, 1)) return true;
                    if (!args[0].isObj(OKind::Text)) { fail("李R1019", method + " 需要 文本 参数", line); return true; }
                    const std::string& aff = static_cast<TextObj*>(args[0].obj)->data;
                    std::string out = s;
                    if (method == "去前缀") {
                        if (s.size() >= aff.size() && s.compare(0, aff.size(), aff) == 0)
                            out = s.substr(aff.size());
                    } else {
                        if (s.size() >= aff.size() &&
                            s.compare(s.size() - aff.size(), aff.size(), aff) == 0)
                            out = s.substr(0, s.size() - aff.size());
                    }
                    setOut(Value::object(newText(out)));
                    return true;
                }
                if (method == "分割") {
                    if (!arity(1, 1)) return true;
                    if (!args[0].isObj(OKind::Text)) { fail("李R1019", "分割 需要 文本 参数", line); return true; }
                    const std::string& sep = static_cast<TextObj*>(args[0].obj)->data;
                    ListObj* list = newList();
                    Value lv = Value::object(list);
                    rootPush(lv);
                    if (sep.empty()) {
                        for (uint32_t cp : utf8Decode(s)) {
                            list->items.push_back(Value::object(newText(utf8Encode(cp))));
                        }
                    } else {
                        size_t start = 0;
                        for (;;) {
                            size_t p = s.find(sep, start);
                            if (p == std::string::npos) {
                                list->items.push_back(Value::object(newText(s.substr(start))));
                                break;
                            }
                            list->items.push_back(Value::object(newText(s.substr(start, p - start))));
                            start = p + sep.size();
                        }
                    }
                    setOut(lv);
                    rootPop();
                    return true;
                }
                if (method == "替换") {
                    if (!arity(2, 2)) return true;
                    if (!args[0].isObj(OKind::Text) || !args[1].isObj(OKind::Text)) {
                        fail("李R1019", "替换 需要 2 个 文本 参数", line);
                        return true;
                    }
                    const std::string& from = static_cast<TextObj*>(args[0].obj)->data;
                    const std::string& to = static_cast<TextObj*>(args[1].obj)->data;
                    std::string out;
                    if (from.empty()) {
                        out = s;
                    } else {
                        size_t start = 0;
                        for (;;) {
                            size_t p = s.find(from, start);
                            if (p == std::string::npos) { out += s.substr(start); break; }
                            out += s.substr(start, p - start);
                            out += to;
                            start = p + from.size();
                        }
                    }
                    setOut(Value::object(newText(out)));
                    return true;
                }
                if (method == "转大写" || method == "转小写" || method == "去空白") {
                    if (!arity(0, 0)) return true;
                    std::string out = s;
                    if (method == "转大写") {
                        for (char& c : out) if (c >= 'a' && c <= 'z') c = (char)(c - 'a' + 'A');
                    } else if (method == "转小写") {
                        for (char& c : out) if (c >= 'A' && c <= 'Z') c = (char)(c - 'A' + 'a');
                    } else {
                        out = trimText(out);
                    }
                    setOut(Value::object(newText(out)));
                    return true;
                }
                if (method == "重复") {
                    if (!arity(1, 1)) return true;
                    if (args[0].kind != VK::Int || args[0].i < 0) {
                        fail("李R1019", "重复 需要非负整数", line);
                        return true;
                    }
                    if ((uint64_t)args[0].i * s.size() > 512ULL * 1024 * 1024) {
                        fail("李R1023", "重复结果过大", line);
                        return true;
                    }
                    std::string out;
                    out.reserve((size_t)(args[0].i * (int64_t)s.size()));
                    for (int64_t i = 0; i < args[0].i; ++i) out += s;
                    setOut(Value::object(newText(out)));
                    return true;
                }
                if (method == "解析整数" || method == "解析浮点") {
                    if (!arity(0, 0)) return true;
                    if (method == "解析整数") {
                        int64_t v = 0;
                        if (parseIntString(s, v)) setOut(makeResult(true, Value::integer(v)));
                        else {
                            Value err = Value::object(newText("无法解析整数：'" + s + "'"));
                            rootPush(err);
                            setOut(makeResult(false, err));
                            rootPop();
                        }
                    } else {
                        double v = 0.0;
                        if (parseFloatString(s, v)) setOut(makeResult(true, Value::floating(v)));
                        else {
                            Value err = Value::object(newText("无法解析浮点：'" + s + "'"));
                            rootPush(err);
                            setOut(makeResult(false, err));
                            rootPop();
                        }
                    }
                    return true;
                }
                if (method == "字符列表") {
                    if (!arity(0, 0)) return true;
                    ListObj* list = newList();
                    Value lv = Value::object(list);
                    rootPush(lv);
                    for (uint32_t cp : utf8Decode(s)) {
                        list->items.push_back(Value::object(newText(utf8Encode(cp))));
                    }
                    setOut(lv);
                    rootPop();
                    return true;
                }
                if (method == "转文本") {
                    if (!arity(0, 0)) return true;
                    setOut(recv);
                    return true;
                }
                return false;
            }
            case OKind::List: {
                auto* l = static_cast<ListObj*>(recv.obj);
                if (method == "推入") {
                    if (!arity(1, 1)) return true;
                    l->items.push_back(args[0]);
                    setOut(Value::unit());
                    return true;
                }
                if (method == "清空") {
                    if (!arity(0, 0)) return true;
                    l->items.clear();
                    setOut(Value::unit());
                    return true;
                }
                if (method == "弹出") {
                    if (!arity(0, 0)) return true;
                    if (l->items.empty()) {
                        setOut(makeOption(false, Value::unit()));
                    } else {
                        Value v = l->items.back();
                        l->items.pop_back();
                        setOut(makeOption(true, v));
                    }
                    return true;
                }
                if (method == "长度") {
                    if (!arity(0, 0)) return true;
                    setOut(Value::integer((int64_t)l->items.size()));
                    return true;
                }
                if (method == "包含") {
                    if (!arity(1, 1)) return true;
                    bool found = false;
                    for (const auto& x : l->items) {
                        if (valuesEqual(x, args[0])) { found = true; break; }
                    }
                    setOut(Value::boolean(found));
                    return true;
                }
                if (method == "获取") {
                    if (!arity(1, 1)) return true;
                    if (args[0].kind != VK::Int) { fail("李R1019", "获取 需要整数下标", line); return true; }
                    int64_t i = args[0].i;
                    if (i < 0 || i >= (int64_t)l->items.size()) {
                        setOut(makeOption(false, Value::unit()));
                    } else {
                        setOut(makeOption(true, l->items[(size_t)i]));
                    }
                    return true;
                }
                if (method == "设置") {
                    if (!arity(2, 2)) return true;
                    if (args[0].kind != VK::Int) { fail("李R1019", "设置 需要整数下标", line); return true; }
                    int64_t i = args[0].i;
                    if (i < 0 || i >= (int64_t)l->items.size()) {
                        fail("李R1003", "索引越界：下标 " + std::to_string(i) + "，列表长度 " +
                                        std::to_string(l->items.size()), line);
                        return true;
                    }
                    l->items[(size_t)i] = args[1];
                    setOut(Value::unit());
                    return true;
                }
                if (method == "切片") {
                    if (!arity(1, 2)) return true;
                    if (args[0].kind != VK::Int) { fail("李R1019", "切片起点必须为整数", line); return true; }
                    int64_t start = args[0].i;
                    int64_t end = (int64_t)l->items.size();
                    if (args.size() >= 2) {
                        if (args[1].kind != VK::Int) { fail("李R1019", "切片终点必须为整数", line); return true; }
                        end = args[1].i;
                    }
                    if (start < 0 || end > (int64_t)l->items.size() || start > end) {
                        fail("李R1004", "列表切片范围无效", line);
                        return true;
                    }
                    ListObj* nl = newList();
                    nl->items.assign(l->items.begin() + start, l->items.begin() + end);
                    setOut(Value::object(nl));
                    return true;
                }
                if (method == "反转") {
                    if (!arity(0, 0)) return true;
                    ListObj* nl = newList();
                    nl->items.assign(l->items.rbegin(), l->items.rend());
                    setOut(Value::object(nl));
                    return true;
                }
                if (method == "转列表") {
                    if (!arity(0, 0)) return true;
                    ListObj* nl = newList();
                    nl->items = l->items;
                    setOut(Value::object(nl));
                    return true;
                }
                if (method == "查找") {
                    if (!arity(1, 1)) return true;
                    for (size_t i = 0; i < l->items.size(); ++i) {
                        if (valuesEqual(l->items[i], args[0])) {
                            setOut(makeOption(true, Value::integer((int64_t)i)));
                            return true;
                        }
                    }
                    setOut(makeOption(false, Value::unit()));
                    return true;
                }
                if (method == "排序") {
                    if (!arity(0, 0)) return true;
                    ListObj* nl = newList();
                    nl->items = l->items;
                    for (size_t i = 1; i < nl->items.size(); ++i) {
                        Value key = nl->items[i];
                        size_t j = i;
                        while (j > 0) {
                            bool ok = false;
                            int c = compareValues(nl->items[j - 1], key, ok);
                            if (!ok) {
                                fail("李R1013", "排序 需要可比较的元素", line);
                                return true;
                            }
                            if (c <= 0) break;
                            nl->items[j] = nl->items[j - 1];
                            --j;
                        }
                        nl->items[j] = key;
                    }
                    setOut(Value::object(nl));
                    return true;
                }
                if (method == "合并") {
                    if (!arity(1, 1)) return true;
                    if (!args[0].isObj(OKind::List)) {
                        fail("李R1019", "合并 需要 列表 参数", line);
                        return true;
                    }
                    auto* other = static_cast<ListObj*>(args[0].obj);
                    ListObj* nl = newList();
                    nl->items.reserve(l->items.size() + other->items.size());
                    nl->items.insert(nl->items.end(), l->items.begin(), l->items.end());
                    nl->items.insert(nl->items.end(), other->items.begin(), other->items.end());
                    setOut(Value::object(nl));
                    return true;
                }
                return false;
            }
            case OKind::Map: {
                auto* m = static_cast<MapObj*>(recv.obj);
                auto findKey = [&](Value key) -> int {
                    for (size_t i = 0; i < m->items.size(); ++i)
                        if (valuesEqual(m->items[i].first, key)) return (int)i;
                    return -1;
                };
                if (method == "插入" || method == "设置") {
                    if (!arity(2, 2)) return true;
                    int idx = findKey(args[0]);
                    if (idx >= 0) m->items[(size_t)idx].second = args[1];
                    else m->items.push_back({args[0], args[1]});
                    setOut(Value::unit());
                    return true;
                }
                if (method == "获取") {
                    if (!arity(1, 1)) return true;
                    int idx = findKey(args[0]);
                    if (idx >= 0) setOut(makeOption(true, m->items[(size_t)idx].second));
                    else setOut(makeOption(false, Value::unit()));
                    return true;
                }
                if (method == "获取或") {
                    if (!arity(2, 2)) return true;
                    int idx = findKey(args[0]);
                    if (idx >= 0) setOut(m->items[(size_t)idx].second);
                    else setOut(args[1]);
                    return true;
                }
                if (method == "包含") {
                    if (!arity(1, 1)) return true;
                    setOut(Value::boolean(findKey(args[0]) >= 0));
                    return true;
                }
                if (method == "删除") {
                    if (!arity(1, 1)) return true;
                    int idx = findKey(args[0]);
                    if (idx >= 0) {
                        Value old = m->items[(size_t)idx].second;
                        m->items.erase(m->items.begin() + idx);
                        setOut(makeOption(true, old));
                    } else {
                        setOut(makeOption(false, Value::unit()));
                    }
                    return true;
                }
                if (method == "清空") {
                    if (!arity(0, 0)) return true;
                    m->items.clear();
                    setOut(Value::unit());
                    return true;
                }
                if (method == "长度") {
                    if (!arity(0, 0)) return true;
                    setOut(Value::integer((int64_t)m->items.size()));
                    return true;
                }
                if (method == "键列表" || method == "值列表") {
                    if (!arity(0, 0)) return true;
                    ListObj* nl = newList();
                    for (const auto& kv : m->items) {
                        nl->items.push_back(method == "键列表" ? kv.first : kv.second);
                    }
                    setOut(Value::object(nl));
                    return true;
                }
                return false;
            }
            case OKind::Box: {
                auto* bx = static_cast<BoxObj*>(recv.obj);
                if (method == "获取" || method == "取值") {
                    if (!arity(0, 0)) return true;
                    setOut(bx->inner);
                    return true;
                }
                if (method == "设置") {
                    if (!arity(1, 1)) return true;
                    bx->inner = args[0];
                    setOut(Value::unit());
                    return true;
                }
                return false;
            }
            case OKind::Enum: {
                auto* en = static_cast<EnumObj*>(recv.obj);
                if (method == "是成功" || method == "是失败") {
                    if (!arity(0, 0)) return true;
                    bool ok = false;
                    if (en->typeId == 0) ok = en->tag == 1;        // 选项：有
                    else if (en->typeId == 1) ok = en->tag == 0;   // 结果：成功
                    else return false;
                    setOut(Value::boolean(method == "是成功" ? ok : !ok));
                    return true;
                }
                if (en->typeId == 0) {
                    if (method == "解包" || method == "取值") {
                        if (!arity(0, 0)) return true;
                        if (en->tag == 1 && !en->payload.empty()) setOut(en->payload[0]);
                        else fail("李R1024", "不能对 无 调用 '" + method + "()'", line);
                        return true;
                    }
                    if (method == "解包或") {
                        if (!arity(1, 1)) return true;
                        if (en->tag == 1 && !en->payload.empty()) setOut(en->payload[0]);
                        else setOut(args[0]);
                        return true;
                    }
                    if (method == "映射") {
                        if (!arity(1, 1)) return true;
                        if (en->tag == 0) {
                            setOut(makeOption(false, Value::unit()));
                            return true;
                        }
                        Value pl = en->payload.empty() ? Value::unit() : en->payload[0];
                        Value mapped = callSync(args[0], {pl});
                        if (failed_) return true;
                        rootPush(mapped);
                        setOut(makeOption(true, mapped));
                        rootPop();
                        return true;
                    }
                    return false;
                }
                if (en->typeId == 1) {
                    if (method == "解包") {
                        if (!arity(0, 0)) return true;
                        if (en->tag == 0 && !en->payload.empty()) setOut(en->payload[0]);
                        else {
                            Value pl = en->payload.empty() ? Value::unit() : en->payload[0];
                            fail("李R1024", "解包了失败结果：" + display(pl, false), line);
                        }
                        return true;
                    }
                    if (method == "解包或") {
                        if (!arity(1, 1)) return true;
                        if (en->tag == 0 && !en->payload.empty()) setOut(en->payload[0]);
                        else setOut(args[0]);
                        return true;
                    }
                    if (method == "映射") {
                        if (!arity(1, 1)) return true;
                        if (en->tag == 1) { setOut(recv); return true; }
                        Value pl = en->payload.empty() ? Value::unit() : en->payload[0];
                        Value mapped = callSync(args[0], {pl});
                        if (failed_) return true;
                        rootPush(mapped);
                        setOut(makeResult(true, mapped));
                        rootPop();
                        return true;
                    }
                    if (method == "映射错误") {
                        if (!arity(1, 1)) return true;
                        if (en->tag == 0) { setOut(recv); return true; }
                        Value pl = en->payload.empty() ? Value::unit() : en->payload[0];
                        Value mapped = callSync(args[0], {pl});
                        if (failed_) return true;
                        rootPush(mapped);
                        setOut(makeResult(false, mapped));
                        rootPop();
                        return true;
                    }
                    if (method == "带上下文") {
                        if (!arity(1, 1)) return true;
                        if (en->tag == 0) { setOut(recv); return true; }
                        std::string ctx = args[0].isObj(OKind::Text)
                                              ? static_cast<TextObj*>(args[0].obj)->data
                                              : display(args[0], false);
                        Value pl = en->payload.empty() ? Value::unit() : en->payload[0];
                        std::string msg = ctx + "：" + display(pl, false);
                        Value err = Value::object(newText(msg));
                        rootPush(err);
                        setOut(makeResult(false, err));
                        rootPop();
                        return true;
                    }
                    return false;
                }
                return false;
            }
            default:
                return false;
        }
    }
    if (recv.kind == VK::Int || recv.kind == VK::Float || recv.kind == VK::Bool || recv.kind == VK::Char) {
        if (method == "转文本") {
            if (!arity(0, 0)) return true;
            setOut(Value::object(newText(display(recv, false))));
            return true;
        }
    }
    return false;
}

// ------------------------- 虚拟机主循环 -------------------------

void VM::runLoop(size_t base) {
    auto returnFromFrame = [&](Value val) {
        if (frames_.empty()) return;
        Frame fr = std::move(frames_.back());
        frames_.pop_back();
        if (!frames_.empty() && fr.callerDst >= 0) {
            frames_.back().regs[fr.callerDst] = val;
        } else {
            lastResult_ = val;
        }
    };

    while (!failed_ && frames_.size() > base) {
        size_t fi = frames_.size() - 1;
        {
            Frame& f0 = frames_[fi];
            if (f0.fnId < 0 || f0.fnId >= (int)prog_.funcs.size()) {
                fail("李R1006", "函数编号无效", 1);
                break;
            }
            const FnInfo& fn0 = prog_.funcs[f0.fnId];
            if (f0.pc < 0 || f0.pc >= (int)fn0.code.size()) {
                fail("李R1005", "指令指针越界", 1);
                break;
            }
        }
        Frame& f = frames_[fi];
        const FnInfo& fn = prog_.funcs[f.fnId];
        const Instr& ins = fn.code[f.pc];
        int curLine = (f.pc < (int)fn.lines.size()) ? fn.lines[f.pc] : 1;
        ++f.pc;
        auto reg = [&](int idx) -> Value& {
            return frames_[fi].regs[(size_t)idx];
        };
        auto setReg = [&](int idx, Value v) {
            if (idx >= 0) frames_[fi].regs[(size_t)idx] = v;
        };

        switch (ins.op) {
            case Op::ConstI: setReg(ins.dst, Value::integer(ins.imm)); break;
            case Op::ConstF: setReg(ins.dst, Value::floating(ins.fimm)); break;
            case Op::ConstBool: setReg(ins.dst, Value::boolean(ins.imm != 0)); break;
            case Op::ConstUnit: setReg(ins.dst, Value::unit()); break;
            case Op::ConstText: {
                const std::string& s = prog_.texts[(size_t)ins.imm];
                setReg(ins.dst, Value::object(newText(s)));
                break;
            }
            case Op::ConstChar: setReg(ins.dst, Value::character((uint32_t)ins.imm)); break;
            case Op::Mov: {
                Value v = reg(ins.a);
                setReg(ins.dst, v);
                break;
            }
            case Op::CopyValue: {
                Value v = cloneValue(reg(ins.a), 0);
                setReg(ins.dst, v);
                break;
            }
            case Op::Add:
            case Op::Sub:
            case Op::Mul:
            case Op::Div:
            case Op::Mod: {
                Value a = reg(ins.a), b = reg(ins.b);
                Value r;
                if (ins.op == Op::Add && a.isObj(OKind::Text) && b.isObj(OKind::Text)) {
                    std::string s = static_cast<TextObj*>(a.obj)->data + static_cast<TextObj*>(b.obj)->data;
                    r = Value::object(newText(s));
                    setReg(ins.dst, r);
                    break;
                }
                bool an = a.kind == VK::Int || a.kind == VK::Float;
                bool bn = b.kind == VK::Int || b.kind == VK::Float;
                if (!an || !bn) {
                    fail("李R1012", "算术运算需要数值类型", curLine);
                    break;
                }
                if (a.kind == VK::Float || b.kind == VK::Float) {
                    double x = a.kind == VK::Float ? a.f : (double)a.i;
                    double y = b.kind == VK::Float ? b.f : (double)b.i;
                    double z = 0;
                    if (ins.op == Op::Add) z = x + y;
                    else if (ins.op == Op::Sub) z = x - y;
                    else if (ins.op == Op::Mul) z = x * y;
                    else {
                        if (y == 0.0) { fail("李R1010", "除数不能为零", curLine); break; }
                        if (ins.op == Op::Div) z = x / y;
                        else { fail("李R1012", "浮点数不支持取模运算", curLine); break; }
                    }
                    setReg(ins.dst, Value::floating(z));
                    break;
                }
                int64_t x = a.i, y = b.i, z = 0;
                bool ovf = false;
                if (ins.op == Op::Add) {
#if defined(__GNUC__) || defined(__clang__)
                    ovf = __builtin_add_overflow(x, y, &z);
#else
                    z = (int64_t)((uint64_t)x + (uint64_t)y);
#endif
                } else if (ins.op == Op::Sub) {
#if defined(__GNUC__) || defined(__clang__)
                    ovf = __builtin_sub_overflow(x, y, &z);
#else
                    z = (int64_t)((uint64_t)x - (uint64_t)y);
#endif
                } else if (ins.op == Op::Mul) {
#if defined(__GNUC__) || defined(__clang__)
                    ovf = __builtin_mul_overflow(x, y, &z);
#else
                    z = (int64_t)((uint64_t)x * (uint64_t)y);
#endif
                } else if (ins.op == Op::Div) {
                    if (y == 0) { fail("李R1010", "除数不能为零", curLine); break; }
                    if (x == INT64_MIN && y == -1) {
                        ovf = true;
                        z = INT64_MIN;
                    } else {
                        z = x / y;
                    }
                } else { // Mod
                    if (y == 0) { fail("李R1010", "除数不能为零", curLine); break; }
                    if (x == INT64_MIN && y == -1) z = 0;
                    else z = x % y;
                }
                if (ovf && overflowCheck_) {
                    fail("李R1020", "整数算术溢出", curLine);
                    break;
                }
                setReg(ins.dst, Value::integer(z));
                break;
            }
            case Op::BitAnd:
            case Op::BitOr:
            case Op::BitXor:
            case Op::Shl:
            case Op::Shr: {
                Value a = reg(ins.a), b = reg(ins.b);
                if (a.kind != VK::Int || b.kind != VK::Int) {
                    fail("李R1012", "位运算需要 整数 类型", curLine);
                    break;
                }
                int64_t r = 0;
                if (ins.op == Op::BitAnd) r = a.i & b.i;
                else if (ins.op == Op::BitOr) r = a.i | b.i;
                else if (ins.op == Op::BitXor) r = a.i ^ b.i;
                else {
                    if (b.i < 0 || b.i >= 64) {
                        fail("李R1011", "移位位数超出范围（0~63）", curLine);
                        break;
                    }
                    if (ins.op == Op::Shl) r = (int64_t)((uint64_t)a.i << (unsigned)b.i);
                    else r = a.i >> (unsigned)b.i;
                }
                setReg(ins.dst, Value::integer(r));
                break;
            }
            case Op::Neg:
            case Op::Not:
            case Op::BitNot: {
                Value a = reg(ins.a);
                if (ins.op == Op::Neg) {
                    if (a.kind == VK::Int) {
                        if (a.i == INT64_MIN) {
                            if (overflowCheck_) { fail("李R1020", "整数取负溢出", curLine); break; }
                            setReg(ins.dst, Value::integer(INT64_MIN));
                        } else setReg(ins.dst, Value::integer(-a.i));
                    } else if (a.kind == VK::Float) {
                        setReg(ins.dst, Value::floating(-a.f));
                    } else {
                        fail("李R1012", "一元 '-' 需要数值类型", curLine);
                    }
                } else if (ins.op == Op::Not) {
                    if (a.kind != VK::Bool) { fail("李R1012", "'!' 需要 布尔 类型", curLine); break; }
                    setReg(ins.dst, Value::boolean(!a.b));
                } else {
                    if (a.kind != VK::Int) { fail("李R1012", "'~' 需要 整数 类型", curLine); break; }
                    setReg(ins.dst, Value::integer(~a.i));
                }
                break;
            }
            case Op::Eq:
            case Op::Ne: {
                bool eq = valuesEqual(reg(ins.a), reg(ins.b));
                setReg(ins.dst, Value::boolean(ins.op == Op::Eq ? eq : !eq));
                break;
            }
            case Op::Lt:
            case Op::Le:
            case Op::Gt:
            case Op::Ge: {
                bool ok = false;
                int c = compareValues(reg(ins.a), reg(ins.b), ok);
                if (!ok) { fail("李R1013", "不支持该类型的比较运算", curLine); break; }
                bool r = false;
                if (ins.op == Op::Lt) r = c < 0;
                else if (ins.op == Op::Le) r = c <= 0;
                else if (ins.op == Op::Gt) r = c > 0;
                else r = c >= 0;
                setReg(ins.dst, Value::boolean(r));
                break;
            }
            case Op::Jump: {
                frames_[fi].pc = (int)ins.imm;
                break;
            }
            case Op::JumpIfFalse:
            case Op::JumpIfTrue: {
                Value c = reg(ins.a);
                if (c.kind != VK::Bool) { fail("李R1012", "条件跳转需要 布尔 类型", curLine); break; }
                bool cond = ins.op == Op::JumpIfTrue ? c.b : !c.b;
                if (cond) frames_[fi].pc = (int)ins.imm;
                break;
            }
            case Op::Call: {
                std::vector<Value> args;
                args.reserve(ins.args.size());
                for (int r : ins.args) args.push_back(reg(r));
                if (ins.imm < 0) {
                    Value out;
                    std::vector<Value> savedArgs = args;
                    bool ok = execBuiltin((int)ins.imm, args, out, curLine);
                    if (ok && !failed_) setReg(ins.dst, out);
                } else {
                    invokeFunction((int)ins.imm, std::move(args), ins.dst, nullptr);
                }
                break;
            }
            case Op::CallClosure: {
                Value callee = reg(ins.a);
                std::vector<Value> args;
                args.reserve(ins.args.size());
                for (int r : ins.args) args.push_back(reg(r));
                if (!isClosure(callee)) {
                    fail("李R1007", "值不可调用：期望 函数，实际为 " + typeNameOf(callee), curLine);
                    break;
                }
                ClosureObj* cl = static_cast<ClosureObj*>(callee.obj);
                invokeFunction(cl->fnId, std::move(args), ins.dst, &cl->captures);
                break;
            }
            case Op::MethodCall: {
                Value recv = reg(ins.a);
                std::vector<Value> args;
                args.reserve(ins.args.size());
                for (int r : ins.args) args.push_back(reg(r));
                const std::string& mname = prog_.texts[(size_t)ins.imm];
                bool handled = invokeBuiltinMethod(recv, mname, args, ins.dst);
                if (!handled && !failed_) handled = invokeUserMethod(recv, mname, args, ins.dst);
                if (!handled && !failed_) {
                    fail("李R1017", "类型 '" + typeNameOf(recv) + "' 没有方法 '" + mname + "'", curLine);
                }
                break;
            }
            case Op::GetField:
            case Op::SetField: {
                Value obj = reg(ins.a);
                if (obj.isObj(OKind::Box)) obj = static_cast<BoxObj*>(obj.obj)->inner;
                if (!obj.isObj(OKind::Struct)) {
                    fail("李R1025", "只有 结构 类型支持字段访问", curLine);
                    break;
                }
                auto* st = static_cast<StructObj*>(obj.obj);
                if (st->typeId >= prog_.types.size()) {
                    fail("李R1025", "结构类型信息无效", curLine);
                    break;
                }
                const TypeInfo& ti = prog_.types[st->typeId];
                const std::string& fname = prog_.texts[(size_t)ins.imm];
                int fidx = -1;
                for (size_t i = 0; i < ti.fields.size(); ++i) {
                    if (ti.fields[i] == fname) { fidx = (int)i; break; }
                }
                if (fidx < 0 || fidx >= (int)st->fields.size()) {
                    fail("李R1025", "结构 '" + ti.name + "' 没有字段 '" + fname + "'", curLine);
                    break;
                }
                if (ins.op == Op::GetField) {
                    setReg(ins.dst, st->fields[(size_t)fidx]);
                } else {
                    st->fields[(size_t)fidx] = reg(ins.b);
                }
                break;
            }
            case Op::GetIndex: {
                Value obj = reg(ins.a);
                Value idx = reg(ins.b);
                if (obj.isObj(OKind::Box)) obj = static_cast<BoxObj*>(obj.obj)->inner;
                if (obj.isObj(OKind::List)) {
                    if (idx.kind != VK::Int) { fail("李R1003", "列表索引必须为整数", curLine); break; }
                    auto* l = static_cast<ListObj*>(obj.obj);
                    int64_t i = idx.i;
                    if (i < 0 || i >= (int64_t)l->items.size()) {
                        fail("李R1003", "索引越界：下标 " + std::to_string(i) + "，列表长度 " +
                                        std::to_string(l->items.size()), curLine);
                        break;
                    }
                    setReg(ins.dst, l->items[(size_t)i]);
                } else if (obj.isObj(OKind::Text)) {
                    if (idx.kind != VK::Int) { fail("李R1003", "文本索引必须为整数", curLine); break; }
                    auto* t = static_cast<TextObj*>(obj.obj);
                    int64_t i = idx.i;
                    // 文本索引按 UTF-8 字节下标定位到完整字符起点
                    if (i < 0 || i >= (int64_t)t->data.size() || !isUtf8Boundary(t->data, (size_t)i)) {
                        fail("李R1003", "索引越界或未落在字符边界：字节下标 " + std::to_string(i) +
                                        "，字节长度 " + std::to_string(t->data.size()), curLine);
                        break;
                    }
                    auto cps = utf8Decode(std::string_view(t->data).substr((size_t)i));
                    if (cps.empty()) {
                        fail("李R1003", "文本索引未指向有效字符", curLine);
                        break;
                    }
                    setReg(ins.dst, Value::character(cps[0]));
                } else if (obj.isObj(OKind::Map)) {
                    auto* m = static_cast<MapObj*>(obj.obj);
                    bool found = false;
                    Value val;
                    for (const auto& kv : m->items) {
                        if (valuesEqual(kv.first, idx)) { val = kv.second; found = true; break; }
                    }
                    if (!found) {
                        fail("李R1026", "映射中不存在键：" + display(idx, true), curLine);
                        break;
                    }
                    setReg(ins.dst, val);
                } else {
                    fail("李R1003", "类型 '" + typeNameOf(obj) + "' 不支持索引访问", curLine);
                }
                break;
            }
            case Op::SetIndex: {
                Value obj = reg(ins.a);
                Value idx = reg(ins.b);
                Value val = reg(ins.c);
                if (obj.isObj(OKind::Box)) obj = static_cast<BoxObj*>(obj.obj)->inner;
                if (obj.isObj(OKind::List)) {
                    if (idx.kind != VK::Int) { fail("李R1003", "列表索引必须为整数", curLine); break; }
                    auto* l = static_cast<ListObj*>(obj.obj);
                    int64_t i = idx.i;
                    if (i < 0 || i >= (int64_t)l->items.size()) {
                        fail("李R1003", "索引越界：下标 " + std::to_string(i) + "，列表长度 " +
                                        std::to_string(l->items.size()), curLine);
                        break;
                    }
                    l->items[(size_t)i] = val;
                } else if (obj.isObj(OKind::Map)) {
                    auto* m = static_cast<MapObj*>(obj.obj);
                    bool updated = false;
                    for (auto& kv : m->items) {
                        if (valuesEqual(kv.first, idx)) { kv.second = val; updated = true; break; }
                    }
                    if (!updated) m->items.push_back({idx, val});
                } else {
                    fail("李R1003", "类型 '" + typeNameOf(obj) + "' 不支持索引赋值", curLine);
                }
                break;
            }
            case Op::Slice: {
                Value obj = reg(ins.a);
                if (obj.isObj(OKind::Box)) obj = static_cast<BoxObj*>(obj.obj)->inner;
                std::vector<Value> elems;
                bool isText = false;
                std::string text;
                int64_t len = 0;
                if (obj.isObj(OKind::List)) {
                    auto* l = static_cast<ListObj*>(obj.obj);
                    elems = l->items;
                    len = (int64_t)l->items.size();
                } else if (obj.isObj(OKind::Text)) {
                    isText = true;
                    text = static_cast<TextObj*>(obj.obj)->data;
                    len = (int64_t)text.size();
                } else if (obj.isObj(OKind::Map)) {
                    auto* m = static_cast<MapObj*>(obj.obj);
                    for (const auto& kv : m->items) elems.push_back(kv.first);
                    len = (int64_t)m->items.size();
                } else {
                    fail("李R1004", "类型 '" + typeNameOf(obj) + "' 不支持切片", curLine);
                    break;
                }
                int64_t start = 0, end = len;
                if (ins.b >= 0) {
                    Value sv = reg(ins.b);
                    if (sv.kind != VK::Int) { fail("李R1004", "切片起点必须为整数", curLine); break; }
                    start = sv.i;
                }
                if (ins.c >= 0) {
                    Value ev = reg(ins.c);
                    if (ev.kind != VK::Int) { fail("李R1004", "切片终点必须为整数", curLine); break; }
                    end = ev.i;
                }
                if (start < 0 || end > len || start > end) {
                    fail("李R1004", "切片范围无效 [" + std::to_string(start) + ", " +
                                    std::to_string(end) + ")，长度 " + std::to_string(len), curLine);
                    break;
                }
                if (isText) {
                    if (!isUtf8Boundary(text, (size_t)start) || !isUtf8Boundary(text, (size_t)end)) {
                        fail("李R1004", "文本切片边界未落在 UTF-8 字符边界上", curLine);
                        break;
                    }
                    setReg(ins.dst, Value::object(newText(text.substr((size_t)start, (size_t)(end - start)))));
                } else {
                    ListObj* nl = newList();
                    if (obj.isObj(OKind::Map)) {
                        nl->items.assign(elems.begin() + start, elems.begin() + end);
                    } else {
                        nl->items.assign(elems.begin() + start, elems.begin() + end);
                    }
                    setReg(ins.dst, Value::object(nl));
                }
                break;
            }
            case Op::Len: {
                Value v = reg(ins.a);
                if (v.isObj(OKind::Text)) setReg(ins.dst, Value::integer((int64_t)static_cast<TextObj*>(v.obj)->data.size()));
                else if (v.isObj(OKind::List)) setReg(ins.dst, Value::integer((int64_t)static_cast<ListObj*>(v.obj)->items.size()));
                else if (v.isObj(OKind::Map)) setReg(ins.dst, Value::integer((int64_t)static_cast<MapObj*>(v.obj)->items.size()));
                else { fail("李R1019", "长度 不支持类型 " + typeNameOf(v), curLine); }
                break;
            }
            case Op::IterLen: {
                Value v = reg(ins.a);
                if (v.isObj(OKind::Text)) {
                    // 文本按 Unicode 码点计数，与 IterGet 的字符索引保持一致
                    setReg(ins.dst, Value::integer((int64_t)utf8Decode(static_cast<TextObj*>(v.obj)->data).size()));
                } else if (v.isObj(OKind::List)) {
                    setReg(ins.dst, Value::integer((int64_t)static_cast<ListObj*>(v.obj)->items.size()));
                } else if (v.isObj(OKind::Map)) {
                    setReg(ins.dst, Value::integer((int64_t)static_cast<MapObj*>(v.obj)->items.size()));
                } else {
                    fail("李R1019", "类型 '" + typeNameOf(v) + "' 不可遍历", curLine);
                }
                break;
            }
            case Op::IterGet: {
                Value obj = reg(ins.a);
                Value idxv = reg(ins.b);
                if (idxv.kind != VK::Int) { fail("李R1003", "遍历下标必须为整数", curLine); break; }
                int64_t i = idxv.i;
                if (obj.isObj(OKind::List)) {
                    auto* l = static_cast<ListObj*>(obj.obj);
                    if (i < 0 || i >= (int64_t)l->items.size()) {
                        fail("李R1003", "迭代下标越界", curLine);
                        break;
                    }
                    setReg(ins.dst, l->items[(size_t)i]);
                } else if (obj.isObj(OKind::Text)) {
                    auto* t = static_cast<TextObj*>(obj.obj);
                    auto cps = utf8Decode(t->data);
                    if (i < 0 || i >= (int64_t)cps.size()) { fail("李R1003", "迭代下标越界", curLine); break; }
                    setReg(ins.dst, Value::character(cps[(size_t)i]));
                } else if (obj.isObj(OKind::Map)) {
                    auto* m = static_cast<MapObj*>(obj.obj);
                    if (i < 0 || i >= (int64_t)m->items.size()) { fail("李R1003", "迭代下标越界", curLine); break; }
                    setReg(ins.dst, m->items[(size_t)i].first);
                } else {
                    fail("李R1019", "类型 '" + typeNameOf(obj) + "' 不可遍历", curLine);
                }
                break;
            }
            case Op::Cast: {
                Value src = reg(ins.a);
                CastKind ck = (CastKind)ins.imm;
                int target = ins.c; // 1 浮点、2 整数、3 字符、4 文本
                bool tryMode = (ck == CastKind::Try);
                Value out;
                bool ok = true;
                std::string attemptErr;
                auto bad = [&](const std::string& msg) {
                    ok = false;
                    if (tryMode) { if (attemptErr.empty()) attemptErr = msg; }
                    else fail("李R1027", msg, curLine);
                };
                auto textOf = [&]() -> const std::string* {
                    return src.isObj(OKind::Text) ? &static_cast<TextObj*>(src.obj)->data : nullptr;
                };
                auto doubleToInt = [&](double d) -> bool {
                    double t = std::trunc(d);
                    if (std::isnan(t) || t < -9223372036854775808.0 || t >= 9223372036854775808.0) return false;
                    out = Value::integer((int64_t)t);
                    return true;
                };
                auto toChar = [&](int64_t cp) -> bool {
                    if (cp < 0 || cp > 0x10FFFF || (cp >= 0xD800 && cp <= 0xDFFF)) return false;
                    out = Value::character((uint32_t)cp);
                    return true;
                };
                if (target == 1) {
                    if (src.kind == VK::Float) out = src;
                    else if (src.kind == VK::Int) out = Value::floating((double)src.i);
                    else if (src.kind == VK::Char) out = Value::floating((double)src.ch);
                    else if (const std::string* s = textOf()) {
                        int64_t iv = 0;
                        double dv = 0;
                        if (parseFloatString(*s, dv)) out = Value::floating(dv);
                        else if (parseIntString(*s, iv)) out = Value::floating((double)iv);
                        else bad("无法将文本转换为浮点：'" + *s + "'");
                    } else {
                        bad("不能将 " + typeNameOf(src) + " 转换为 浮点");
                    }
                } else if (target == 2) {
                    if (src.kind == VK::Int) out = src;
                    else if (src.kind == VK::Float) {
                        if (!doubleToInt(src.f)) {
                            bad(ck == CastKind::Truncate ? "截断转换超出整数范围"
                                                         : "转换结果超出整数范围或为 NaN");
                        }
                    } else if (src.kind == VK::Char) {
                        out = Value::integer((int64_t)src.ch);
                    } else if (const std::string* s = textOf()) {
                        int64_t iv = 0;
                        double dv = 0;
                        if (parseIntString(*s, iv)) out = Value::integer(iv);
                        else if (parseFloatString(*s, dv)) {
                            if (!doubleToInt(dv)) bad("转换结果超出整数范围");
                        } else {
                            bad("无法将文本转换为整数：'" + *s + "'");
                        }
                    } else {
                        bad("不能将 " + typeNameOf(src) + " 转换为 整数");
                    }
                } else if (target == 3) {
                    if (src.kind == VK::Char) {
                        out = src;
                    } else if (src.kind == VK::Int) {
                        if (!toChar(src.i)) bad("整数超出 Unicode 码点范围");
                    } else if (src.kind == VK::Float) {
                        double t = std::trunc(src.f);
                        if (std::isnan(t) || !toChar((int64_t)t)) bad("浮点值不能转换为有效字符");
                    } else if (const std::string* s = textOf()) {
                        auto cps = utf8Decode(*s);
                        if (cps.empty()) bad("空文本不能转换为字符");
                        else out = Value::character(cps[0]);
                    } else {
                        bad("不能将 " + typeNameOf(src) + " 转换为 字符");
                    }
                } else if (target == 4) {
                    if (src.isObj(OKind::Text)) out = src;
                    else if (src.kind != VK::Unit && src.kind != VK::Obj) {
                        out = Value::object(newText(display(src, false)));
                        if (failed_) ok = false;
                    } else {
                        bad("不能将 " + typeNameOf(src) + " 转换为 文本");
                    }
                } else {
                    // 无目标信息时按旧规则处理（缓存兼容与内部转换）
                    if (src.kind == VK::Int) out = src;
                    else if (src.kind == VK::Float) {
                        if (!doubleToInt(src.f)) bad("转换结果超出整数范围或为 NaN");
                    } else if (src.kind == VK::Char) out = Value::integer((int64_t)src.ch);
                    else if (src.isObj(OKind::Text)) out = src;
                    else bad("不支持该类型转换，源类型为 " + typeNameOf(src));
                }
                if (tryMode) {
                    if (!failed_) {
                        if (ok) {
                            bool isObjOut = out.kind == VK::Obj;
                            if (isObjOut) rootPush(out);
                            Value res = makeResult(true, out);
                            if (isObjOut) rootPop();
                            setReg(ins.dst, res);
                        } else {
                            Value err = Value::object(newText(attemptErr));
                            rootPush(err);
                            Value res = makeResult(false, err);
                            rootPop();
                            setReg(ins.dst, res);
                        }
                    }
                } else if (ok) {
                    setReg(ins.dst, out);
                }
                break;
            }
            case Op::GetTag: {
                Value v = reg(ins.a);
                if (!v.isObj(OKind::Enum)) { fail("李R1012", "期望枚举值", curLine); break; }
                setReg(ins.dst, Value::integer(static_cast<EnumObj*>(v.obj)->tag));
                break;
            }
            case Op::GetPayload: {
                Value v = reg(ins.a);
                if (!v.isObj(OKind::Enum)) { fail("李R1012", "期望枚举值", curLine); break; }
                auto* en = static_cast<EnumObj*>(v.obj);
                int64_t i = ins.imm;
                if (i < 0 || i >= (int64_t)en->payload.size()) {
                    fail("李R1012", "枚举负载下标越界", curLine);
                    break;
                }
                setReg(ins.dst, en->payload[(size_t)i]);
                break;
            }
            case Op::IsVariant: {
                Value v = reg(ins.a);
                if (!v.isObj(OKind::Enum)) { fail("李R1012", "匹配对象不是枚举类型", curLine); break; }
                auto* en = static_cast<EnumObj*>(v.obj);
                setReg(ins.dst, Value::boolean(en->tag == (int)ins.imm));
                break;
            }
            case Op::TryProp: {
                Value src = reg(ins.a);
                if (!src.isObj(OKind::Enum)) {
                    fail("李R1014", "'?' 只能用于 选项 或 结果 类型", curLine);
                    break;
                }
                auto* en = static_cast<EnumObj*>(src.obj);
                bool propagate = false;
                if (en->typeId == 0) propagate = (en->tag == 0);
                else if (en->typeId == 1) propagate = (en->tag == 1);
                else {
                    fail("李R1014", "'?' 只能用于 选项 或 结果 类型", curLine);
                    break;
                }
                if (propagate) {
                    returnFromFrame(src);
                    continue;
                }
                Value payload = en->payload.empty() ? Value::unit() : en->payload[0];
                setReg(ins.dst, payload);
                break;
            }
            case Op::MakeList: {
                ListObj* l = newList();
                for (int r : ins.args) l->items.push_back(reg(r));
                setReg(ins.dst, Value::object(l));
                break;
            }
            case Op::MakeMap: {
                MapObj* m = newMap();
                for (size_t i = 0; i + 1 < ins.args.size(); i += 2) {
                    Value k = reg(ins.args[i]);
                    Value v = reg(ins.args[i + 1]);
                    bool updated = false;
                    for (auto& kv : m->items) {
                        if (valuesEqual(kv.first, k)) { kv.second = v; updated = true; break; }
                    }
                    if (!updated) m->items.push_back({k, v});
                }
                setReg(ins.dst, Value::object(m));
                break;
            }
            case Op::MakeStruct: {
                std::vector<Value> fields;
                fields.reserve(ins.args.size());
                for (int r : ins.args) fields.push_back(reg(r));
                StructObj* st = newStruct((uint32_t)ins.imm, fields);
                setReg(ins.dst, Value::object(st));
                break;
            }
            case Op::MakeEnum: {
                std::vector<Value> payload;
                payload.reserve(ins.args.size());
                for (int r : ins.args) payload.push_back(reg(r));
                EnumObj* en = newEnum((uint32_t)ins.imm, ins.a, payload);
                setReg(ins.dst, Value::object(en));
                break;
            }
            case Op::MakeClosure: {
                std::vector<Value> caps;
                caps.reserve(ins.args.size());
                for (int r : ins.args) caps.push_back(reg(r));
                ClosureObj* c = newClosure((int)ins.imm, caps);
                setReg(ins.dst, Value::object(c));
                break;
            }
            case Op::MakeBox: {
                BoxObj* b = newBox(reg(ins.a));
                setReg(ins.dst, Value::object(b));
                break;
            }
            case Op::LoadBox: {
                Value v = reg(ins.a);
                if (!v.isObj(OKind::Box)) { fail("李R1012", "期望 盒 类型", curLine); break; }
                setReg(ins.dst, static_cast<BoxObj*>(v.obj)->inner);
                break;
            }
            case Op::StoreBox: {
                Value box = reg(ins.a);
                if (!box.isObj(OKind::Box)) { fail("李R1012", "期望 盒 类型", curLine); break; }
                static_cast<BoxObj*>(box.obj)->inner = reg(ins.b);
                break;
            }
            case Op::LoadCapture: {
                if (ins.imm < 0 || ins.imm >= (int64_t)frames_[fi].captures.size()) {
                    fail("李R1018", "闭包捕获下标越界", curLine);
                    break;
                }
                setReg(ins.dst, frames_[fi].captures[(size_t)ins.imm]);
                break;
            }
            case Op::Return: {
                Value v = ins.a >= 0 ? reg(ins.a) : Value::unit();
                returnFromFrame(v);
                break;
            }
        }
    }
}

bool VM::run() {
    if (prog_.entryId < 0 || prog_.entryId >= (int)prog_.funcs.size()) {
        fail("李R1006", "入口函数不存在", 1);
        return false;
    }
    // 入口函数无需参数；为顶层变量与临时值准备寄存器
    invokeFunction(prog_.entryId, {}, -1, nullptr);
    if (failed_) return false;
    runLoop(0);
    return !failed_;
}

} // namespace li
