// 编译缓存：分节容器 LICACHE1，支持关闭/内存/磁盘/只读四种模式。
// 容器带魔数、版本、目标平台分区、源哈希/选项哈希与逐节 CRC32 校验；
// 读取到损坏文件时自动忽略并回退到重新编译。
#pragma once

#include "common.hpp"
#include "program.hpp"
#include <cstdint>
#include <string>
#include <unordered_map>
#include <vector>

namespace li {

enum class CacheMode { Off, Memory, Disk, ReadOnly };

// 缓存键：任一字段变化都会导致缓存失效
struct CacheKey {
    uint64_t sourceHash = 0;     // 源文件内容哈希
    uint64_t depHash = 0;        // 依赖哈希（当前单文件固定为 0）
    uint64_t optionsHash = 0;    // 编译选项哈希
    uint64_t macroHash = 0;      // 宏展开哈希（当前固定为 0）
    uint64_t constHash = 0;      // 常量求值哈希（当前固定为 0）
    std::string compilerVersion; // 编译器版本
    std::string target;          // 目标平台，例如 aarch64-linux

    // 将除源哈希外的字段混合为选项/环境指纹
    uint64_t environmentFingerprint() const;
};

// 缓存操作结果（用于诊断日志与 CLI 反馈）
enum class CacheStatus { Disabled, HitMemory, HitDisk, Miss, CorruptFallback, Stored };

struct CacheStats {
    uint64_t hits = 0;
    uint64_t misses = 0;
    uint64_t stores = 0;
    uint64_t corruptions = 0;
};

class Cache {
public:
    Cache(CacheMode mode, const std::string& cacheRoot, bool logEnabled = false);
    ~Cache();

    CacheMode mode() const { return mode_; }
    const std::string& root() const { return root_; }
    const CacheStats& stats() const { return stats_; }

    // 根据源文件、编译选项与平台构造缓存键
    static CacheKey makeKey(const std::string& source, uint64_t optionsHash,
                            const std::string& compilerVersion);

    // 尝试读取缓存；命中时填充 out 并返回 true
    bool load(const CacheKey& key, Program& out);

    // 写入缓存（只读与关闭模式不写入）
    void store(const CacheKey& key, const Program& prog);

    // 本平台分区目录
    std::string partitionDir(const CacheKey& key) const;

    // 文件路径：<root>/<target>/<源哈希>-<选项哈希>.licache
    std::string filePath(const CacheKey& key) const;

    // 供测试使用：编码/解码容器
    static std::vector<uint8_t> encode(const CacheKey& key, const Program& prog);
    static bool decode(const std::vector<uint8_t>& data, const CacheKey& expected, Program& out);

    // 最近一次操作的状态
    CacheStatus lastStatus() const { return lastStatus_; }
    static const char* statusText(CacheStatus s);

private:
    CacheMode mode_;
    std::string root_;
    bool logEnabled_ = false;
    CacheStats stats_;
    CacheStatus lastStatus_ = CacheStatus::Disabled;
    // 内存模式与磁盘模式的二级缓存
    std::unordered_map<std::string, Program> memory_;
    uint64_t tempCounter_ = 0;

    std::string memoryKey(const CacheKey& key) const;
    bool loadFromDisk(const CacheKey& key, Program& out, bool& corrupt);
    bool storeToDisk(const CacheKey& key, const Program& prog);
    void log(const std::string& msg) const;
};

} // namespace li
