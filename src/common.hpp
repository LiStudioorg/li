// 通用基础工具：源码位置、诊断输出、UTF-8 处理、哈希与平台标识。
// 说明：本文件不依赖任何第三方库，且兼容 -fno-exceptions / -fno-rtti 构建。
#pragma once

#include <algorithm>
#include <cstdint>
#include <cstddef>
#include <cstdio>
#include <cstring>
#include <string>
#include <string_view>
#include <vector>

namespace li {

constexpr const char* kCompilerVersion = "0.1.0";

// 源码中的行列位置
struct SourceLoc {
    int line = 1;
    int col = 1;
    size_t offset = 0;
    int fileId = 0;   // 多文件模块编译时的源文件编号（0 为主文件）
};

// 源文件及其行索引，用于输出带上下文的诊断信息
struct SourceFile {
    std::string path;
    std::string content;
    std::vector<size_t> lineStarts;

    void buildIndex() {
        lineStarts.clear();
        lineStarts.push_back(0);
        for (size_t i = 0; i < content.size(); ++i) {
            if (content[i] == '\n') lineStarts.push_back(i + 1);
        }
    }

    // 返回从 1 开始计数的行内容（不含换行符）
    std::string lineText(int line) const {
        if (line < 1 || (size_t)line > lineStarts.size()) return std::string();
        size_t begin = lineStarts[(size_t)line - 1];
        size_t end = (size_t)line < lineStarts.size() ? lineStarts[(size_t)line] : content.size();
        while (end > begin && (content[end - 1] == '\n' || content[end - 1] == '\r')) --end;
        return content.substr(begin, end - begin);
    }
};

// 诊断级别
enum class DiagLevel { Error, Warning };

// 单条诊断
struct Diagnostic {
    DiagLevel level = DiagLevel::Error;
    std::string code;   // 中文错误码，如 李E3001
    int line = 1;
    int col = 1;
    int fileId = 0;
    std::string message;
    std::string hint;   // 修复建议
};

// 诊断收集器：统一负责错误码、源码片段与建议的输出
class DiagEngine {
public:
    std::vector<Diagnostic> items;
    int errorCount = 0;
    int warningCount = 0;
    std::vector<SourceFile> sources;   // 按 fileId 索引，供多文件诊断定位

    void registerSource(int fileId, const SourceFile& file) {
        if (fileId < 0) return;
        if ((size_t)fileId >= sources.size()) sources.resize((size_t)fileId + 1);
        sources[(size_t)fileId] = file;
    }

    void error(const std::string& code, SourceLoc loc, const std::string& msg,
               const std::string& hint = std::string()) {
        Diagnostic d;
        d.level = DiagLevel::Error;
        d.code = code;
        d.line = loc.line;
        d.col = loc.col;
        d.fileId = loc.fileId;
        d.message = msg;
        d.hint = hint;
        items.push_back(d);
        ++errorCount;
    }

    void warning(const std::string& code, SourceLoc loc, const std::string& msg,
                 const std::string& hint = std::string()) {
        Diagnostic d;
        d.level = DiagLevel::Warning;
        d.code = code;
        d.line = loc.line;
        d.col = loc.col;
        d.fileId = loc.fileId;
        d.message = msg;
        d.hint = hint;
        items.push_back(d);
        ++warningCount;
    }

    bool hasErrors() const { return errorCount > 0; }

    // 按统一格式打印全部诊断到标准错误；多文件时按 fileId 查找对应源码
    void emit(const SourceFile& file) const {
        for (const auto& d : items) {
            const SourceFile* src = &file;
            if (d.fileId >= 0 && (size_t)d.fileId < sources.size() &&
                !sources[(size_t)d.fileId].path.empty()) {
                src = &sources[(size_t)d.fileId];
            }
            const char* tag = d.level == DiagLevel::Error ? "错误" : "警告";
            std::fprintf(stderr, "%s [%s] %s:%d:%d: %s\n", tag, d.code.c_str(),
                         src->path.c_str(), d.line, d.col, d.message.c_str());
            std::string text = src->lineText(d.line);
            if (!text.empty()) {
                std::fprintf(stderr, "  %4d | %s\n", d.line, text.c_str());
                std::string caret;
                int col = d.col < 1 ? 1 : d.col;
                // 预留行号前缀宽度，列号按字节对中文做近似对齐
                caret.append((size_t)(col - 1), ' ');
                caret += "^";
                std::fprintf(stderr, "       | %s\n", caret.c_str());
            }
            if (!d.hint.empty()) std::fprintf(stderr, "  提示：%s\n", d.hint.c_str());
        }
        std::fflush(stderr);
    }
};

// UTF-8 编码与解码
inline std::string utf8Encode(uint32_t cp) {
    std::string out;
    if (cp <= 0x7F) {
        out.push_back((char)cp);
    } else if (cp <= 0x7FF) {
        out.push_back((char)(0xC0 | (cp >> 6)));
        out.push_back((char)(0x80 | (cp & 0x3F)));
    } else if (cp <= 0xFFFF) {
        out.push_back((char)(0xE0 | (cp >> 12)));
        out.push_back((char)(0x80 | ((cp >> 6) & 0x3F)));
        out.push_back((char)(0x80 | (cp & 0x3F)));
    } else {
        out.push_back((char)(0xF0 | (cp >> 18)));
        out.push_back((char)(0x80 | ((cp >> 12) & 0x3F)));
        out.push_back((char)(0x80 | ((cp >> 6) & 0x3F)));
        out.push_back((char)(0x80 | (cp & 0x3F)));
    }
    return out;
}

inline std::vector<uint32_t> utf8Decode(std::string_view s) {
    std::vector<uint32_t> out;
    size_t i = 0;
    while (i < s.size()) {
        unsigned char c = (unsigned char)s[i];
        uint32_t cp = 0;
        size_t n = 0;
        if (c < 0x80) { cp = c; n = 1; }
        else if ((c >> 5) == 0x6) { cp = c & 0x1F; n = 2; }
        else if ((c >> 4) == 0xE) { cp = c & 0x0F; n = 3; }
        else if ((c >> 3) == 0x1E) { cp = c & 0x07; n = 4; }
        else { out.push_back(0xFFFD); ++i; continue; }
        if (i + n > s.size()) { out.push_back(0xFFFD); break; }
        bool ok = true;
        for (size_t k = 1; k < n; ++k) {
            unsigned char cc = (unsigned char)s[i + k];
            if ((cc >> 6) != 0x2) { ok = false; break; }
            cp = (cp << 6) | (cc & 0x3F);
        }
        out.push_back(ok ? cp : 0xFFFD);
        i += ok ? n : 1;
    }
    return out;
}

// 计算 UTF-8 字节串的字符（码点）个数
inline size_t utf8Length(std::string_view s) {
    size_t n = 0;
    for (unsigned char c : s) {
        if ((c & 0xC0) != 0x80) ++n;
    }
    return n;
}

// Levenshtein 编辑距离，用于名字候选建议
inline size_t levenshtein(std::string_view a, std::string_view b) {
    size_t n = a.size(), m = b.size();
    if (n == 0) return m;
    if (m == 0) return n;
    std::vector<size_t> prev(m + 1), cur(m + 1);
    for (size_t j = 0; j <= m; ++j) prev[j] = j;
    for (size_t i = 1; i <= n; ++i) {
        cur[0] = i;
        for (size_t j = 1; j <= m; ++j) {
            size_t cost = a[i - 1] == b[j - 1] ? 0 : 1;
            size_t v = prev[j] + 1;
            if (cur[j - 1] + 1 < v) v = cur[j - 1] + 1;
            if (prev[j - 1] + cost < v) v = prev[j - 1] + cost;
            cur[j] = v;
        }
        prev.swap(cur);
    }
    return prev[m];
}

// 从候选集合里挑选最接近的名字，最多返回 3 个，按距离排序
inline std::vector<std::string> suggestNames(const std::string& target,
                                             const std::vector<std::string>& candidates) {
    struct Item { size_t dist; std::string name; };
    std::vector<Item> scored;
    size_t maxDist = target.size() <= 3 ? 1 : 3;
    for (const auto& c : candidates) {
        if (c == target) continue;
        size_t d = levenshtein(target, c);
        if (d <= maxDist) scored.push_back({d, c});
    }
    std::sort(scored.begin(), scored.end(), [](const Item& x, const Item& y) {
        if (x.dist != y.dist) return x.dist < y.dist;
        return x.name < y.name;
    });
    std::vector<std::string> out;
    for (const auto& item : scored) {
        out.push_back(item.name);
        if (out.size() >= 3) break;
    }
    return out;
}

inline std::string joinNames(const std::vector<std::string>& names, const char* sep = "、") {
    std::string out;
    for (size_t i = 0; i < names.size(); ++i) {
        if (i) out += sep;
        out += names[i];
    }
    return out;
}

// FNV-1a 64 位哈希，用于缓存键与内容摘要
inline uint64_t fnv1a64(const void* data, size_t len) {
    const unsigned char* p = (const unsigned char*)data;
    uint64_t h = 1469598103934665603ULL;
    for (size_t i = 0; i < len; ++i) {
        h ^= (uint64_t)p[i];
        h *= 1099511628211ULL;
    }
    return h;
}

inline uint64_t fnv1a64(const std::string& s) {
    return fnv1a64(s.data(), s.size());
}

// CRC32（IEEE 802.3 多项式），用于缓存分节校验
inline uint32_t crc32(const void* data, size_t len) {
    static uint32_t table[256];
    static bool init = false;
    if (!init) {
        for (uint32_t i = 0; i < 256; ++i) {
            uint32_t c = i;
            for (int k = 0; k < 8; ++k) {
                c = (c & 1) ? (0xEDB88320u ^ (c >> 1)) : (c >> 1);
            }
            table[i] = c;
        }
        init = true;
    }
    const unsigned char* p = (const unsigned char*)data;
    uint32_t c = 0xFFFFFFFFu;
    for (size_t i = 0; i < len; ++i) {
        c = table[(c ^ p[i]) & 0xFF] ^ (c >> 8);
    }
    return c ^ 0xFFFFFFFFu;
}

// 目标平台标识：缓存分区与键使用，不同平台互不混用
inline std::string archName() {
#if defined(__x86_64__) || defined(_M_X64)
    return "x86_64";
#elif defined(__aarch64__) || defined(_M_ARM64)
    return "aarch64";
#elif defined(__riscv) && (__riscv_xlen == 64)
    return "riscv64";
#elif defined(__arm__) || defined(_M_ARM)
    return "arm32";
#elif defined(__wasm32__)
    return "wasm32";
#else
    return "unknown";
#endif
}

inline std::string osName() {
#if defined(_WIN32)
    return "windows";
#elif defined(__APPLE__)
    return "macos";
#elif defined(__ANDROID__)
    return "android";
#elif defined(__linux__)
    return "linux";
#elif defined(__wasm__)
    return "wasm";
#else
    return "unknown";
#endif
}

inline std::string targetTriple() {
    return archName() + "-" + osName();
}

} // namespace li
