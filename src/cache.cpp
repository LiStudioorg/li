// 编译缓存容器实现：分节编码、CRC32 校验、原子落盘与损坏回退。
#include "cache.hpp"
#include <cstdio>
#include <cstring>
#include <filesystem>

namespace li {

namespace {

constexpr uint32_t kContainerVersion = 1;
constexpr uint32_t kSecMeta = 1;
constexpr uint32_t kSecMachineCode = 2;
constexpr uint32_t kSecIR = 3;
constexpr uint32_t kSecStackMap = 4;
constexpr uint32_t kSecDebugMap = 5;

struct Section {
    uint32_t type = 0;
    uint32_t flags = 0;
    std::vector<uint8_t> payload;
};

struct Encoder {
    std::vector<uint8_t> buf;
    void u8(uint8_t v) { buf.push_back(v); }
    void u32(uint32_t v) {
        for (int i = 0; i < 4; ++i) buf.push_back((uint8_t)((v >> (i * 8)) & 0xFF));
    }
    void u64(uint64_t v) {
        for (int i = 0; i < 8; ++i) buf.push_back((uint8_t)((v >> (i * 8)) & 0xFF));
    }
    void bytes(const void* p, size_t n) {
        const uint8_t* b = (const uint8_t*)p;
        buf.insert(buf.end(), b, b + n);
    }
    void str(const std::string& s) {
        u32((uint32_t)s.size());
        bytes(s.data(), s.size());
    }
};

struct Decoder {
    const std::vector<uint8_t>& data;
    size_t pos;
    bool ok = true;
    Decoder(const std::vector<uint8_t>& d, size_t start) : data(d), pos(start) {}
    bool need(size_t n) {
        if (!ok || pos + n > data.size() || pos + n < pos) { ok = false; return false; }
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
    uint64_t u64() {
        if (!need(8)) return 0;
        uint64_t v = 0;
        for (int i = 0; i < 8; ++i) v |= (uint64_t)data[pos + i] << (i * 8);
        pos += 8;
        return v;
    }
    std::vector<uint8_t> take(size_t n) {
        std::vector<uint8_t> out;
        if (!need(n)) return out;
        out.assign(data.begin() + (long)pos, data.begin() + (long)(pos + n));
        pos += n;
        return out;
    }
    std::string str() {
        uint32_t n = u32();
        if (!need(n)) return std::string();
        std::string out((const char*)data.data() + pos, n);
        pos += n;
        return out;
    }
};

std::string hex64(uint64_t v) {
    char buf[17];
    std::snprintf(buf, sizeof(buf), "%016llx", (unsigned long long)v);
    return std::string(buf);
}

bool readWholeFile(const std::string& path, std::vector<uint8_t>& out) {
    FILE* fp = std::fopen(path.c_str(), "rb");
    if (!fp) return false;
    out.clear();
    uint8_t buf[16384];
    size_t n = 0;
    while ((n = std::fread(buf, 1, sizeof(buf), fp)) > 0) {
        out.insert(out.end(), buf, buf + n);
    }
    bool ok = std::ferror(fp) == 0;
    std::fclose(fp);
    return ok;
}

bool writeWholeFile(const std::string& path, const std::vector<uint8_t>& data) {
    FILE* fp = std::fopen(path.c_str(), "wb");
    if (!fp) return false;
    size_t written = data.empty() ? 0 : std::fwrite(data.data(), 1, data.size(), fp);
    int closed = std::fclose(fp);
    return written == data.size() && closed == 0;
}

void appendSection(std::vector<uint8_t>& out, uint32_t type, uint32_t flags,
                   const std::vector<uint8_t>& payload) {
    Encoder e;
    e.u32(type);
    e.u32(flags);
    e.u32(crc32(payload.data(), payload.size()));
    e.u64((uint64_t)payload.size());
    out.insert(out.end(), e.buf.begin(), e.buf.end());
    out.insert(out.end(), payload.begin(), payload.end());
}

std::vector<uint8_t> encodeMeta(const CacheKey& key) {
    Encoder e;
    e.u64(key.sourceHash);
    e.u64(key.depHash);
    e.u64(key.optionsHash);
    e.u64(key.macroHash);
    e.u64(key.constHash);
    e.str(key.compilerVersion);
    return e.buf;
}

std::vector<uint8_t> encodeDebugMap(const Program& prog) {
    Encoder e;
    e.u32((uint32_t)prog.funcs.size());
    for (const auto& fn : prog.funcs) {
        e.u32((uint32_t)fn.lines.size());
    }
    return e.buf;
}

} // namespace

uint64_t CacheKey::environmentFingerprint() const {
    std::string s = compilerVersion;
    s.push_back('\x1f');
    s += target;
    s.push_back('\x1f');
    uint64_t h = fnv1a64(s);
    uint64_t nums[4] = {depHash, optionsHash, macroHash, constHash};
    h ^= fnv1a64(nums, sizeof(nums)) + 0x9E3779B97F4A7C15ULL + (h << 6) + (h >> 2);
    return h;
}

Cache::Cache(CacheMode mode, const std::string& cacheRoot, bool logEnabled)
    : mode_(mode), root_(cacheRoot), logEnabled_(logEnabled) {}

Cache::~Cache() = default;

CacheKey Cache::makeKey(const std::string& source, uint64_t optionsHash,
                        const std::string& compilerVersion) {
    CacheKey key;
    key.sourceHash = fnv1a64(source);
    key.optionsHash = optionsHash;
    key.compilerVersion = compilerVersion;
    key.target = targetTriple();
    return key;
}

std::string Cache::partitionDir(const CacheKey& key) const {
    std::filesystem::path base(root_);
    base /= key.target;
    return base.string();
}

std::string Cache::memoryKey(const CacheKey& key) const {
    return key.target + ":" + key.compilerVersion + ":" + hex64(key.sourceHash) + ":" +
           hex64(key.optionsHash) + ":" + hex64(key.environmentFingerprint());
}

std::string Cache::filePath(const CacheKey& key) const {
    std::filesystem::path p(partitionDir(key));
    std::string name = hex64(key.sourceHash) + "-" + hex64(key.optionsHash);
    if (key.depHash != 0) name += "-" + hex64(key.depHash);
    name += ".licache";
    p /= name;
    return p.string();
}

const char* Cache::statusText(CacheStatus s) {
    switch (s) {
        case CacheStatus::Disabled: return "关闭";
        case CacheStatus::HitMemory: return "命中内存";
        case CacheStatus::HitDisk: return "命中磁盘";
        case CacheStatus::Miss: return "未命中";
        case CacheStatus::CorruptFallback: return "缓存损坏，回退重新编译";
        case CacheStatus::Stored: return "已写入";
    }
    return "未知";
}

void Cache::log(const std::string& msg) const {
    if (!logEnabled_) return;
    std::fprintf(stderr, "[缓存] %s\n", msg.c_str());
    std::fflush(stderr);
}

std::vector<uint8_t> Cache::encode(const CacheKey& key, const Program& prog) {
    // 头部：魔数 + 容器版本 + 目标平台分区
    Encoder header;
    const char magic[8] = {'L', 'I', 'C', 'A', 'C', 'H', 'E', '1'};
    header.bytes(magic, 8);
    header.u32(kContainerVersion);
    header.str(key.target);

    // 各节负载
    std::vector<uint8_t> meta = encodeMeta(key);
    std::vector<uint8_t> machine;   // 解释执行运行器暂不缓存机器码，保留空节
    std::vector<uint8_t> ir = serializeProgram(prog);
    std::vector<uint8_t> stackMap;  // 解释器精确扫描全部帧寄存器，safepoint 节保留
    std::vector<uint8_t> debugMap = encodeDebugMap(prog);

    const uint32_t sectionCount = 5;
    header.u32(sectionCount);

    std::vector<uint8_t> out = header.buf;
    appendSection(out, kSecMeta, 0, meta);
    appendSection(out, kSecMachineCode, 0, machine);
    appendSection(out, kSecIR, 0, ir);
    appendSection(out, kSecStackMap, 0, stackMap);
    appendSection(out, kSecDebugMap, 0, debugMap);
    return out;
}

bool Cache::decode(const std::vector<uint8_t>& data, const CacheKey& expected, Program& out) {
    if (data.size() < 8 + 4 + 4) return false;
    if (std::memcmp(data.data(), "LICACHE1", 8) != 0) return false;
    Decoder header(data, 8);
    uint32_t containerVersion = header.u32();
    if (containerVersion != kContainerVersion) return false;
    std::string target = header.str();
    if (!header.ok || target != expected.target) return false;
    uint32_t sectionCount = header.u32();
    if (!header.ok || sectionCount == 0 || sectionCount > 32) return false;

    bool hasMeta = false, hasIR = false;
    bool metaOk = false;
    Program prog;
    std::vector<uint32_t> seenTypes;

    for (uint32_t i = 0; i < sectionCount; ++i) {
        Decoder dh(data, header.pos);
        uint32_t type = dh.u32();
        uint32_t flags = dh.u32();
        uint32_t expectedCrc = dh.u32();
        uint64_t len = dh.u64();
        if (!dh.ok) return false;
        if (len > data.size() - dh.pos) return false;
        size_t payloadPos = dh.pos;
        std::vector<uint8_t> payload = dh.take((size_t)len);
        if (!dh.ok) return false;
        header.pos = dh.pos;
        (void)flags;
        // 逐节校验和：任一节损坏都视为整个缓存无效
        uint32_t actualCrc = crc32(payload.data(), payload.size());
        if (actualCrc != expectedCrc) return false;
        for (uint32_t st : seenTypes) {
            if (st == type) return false;
        }
        seenTypes.push_back(type);
        if (type == kSecMeta) {
            hasMeta = true;
            Decoder md(data, payloadPos);
            CacheKey got;
            got.sourceHash = md.u64();
            got.depHash = md.u64();
            got.optionsHash = md.u64();
            got.macroHash = md.u64();
            got.constHash = md.u64();
            got.compilerVersion = md.str();
            if (!md.ok || md.pos != payloadPos + (size_t)len) return false;
            metaOk = got.sourceHash == expected.sourceHash &&
                     got.depHash == expected.depHash &&
                     got.optionsHash == expected.optionsHash &&
                     got.macroHash == expected.macroHash &&
                     got.constHash == expected.constHash &&
                     got.compilerVersion == expected.compilerVersion;
        } else if (type == kSecIR) {
            hasIR = true;
            if (!deserializeProgram(payload, prog)) return false;
        } else if (type == kSecMachineCode || type == kSecStackMap || type == kSecDebugMap) {
            // 保留节：当前解释器不读取机器码与栈映射
        } else {
            // 未知节类型：忽略，保持向前兼容
        }
    }
    if (!hasMeta || !hasIR || !metaOk) return false;
    if (header.pos != data.size()) return false;
    out = std::move(prog);
    return true;
}

bool Cache::loadFromDisk(const CacheKey& key, Program& out, bool& corrupt) {
    corrupt = false;
    std::string path = filePath(key);
    std::vector<uint8_t> data;
    if (!readWholeFile(path, data)) return false;
    Program tmp;
    if (!decode(data, key, tmp)) {
        corrupt = true;
        // 损坏缓存直接删除，避免反复读取同一坏文件
        std::error_code ec;
        std::filesystem::remove(path, ec);
        return false;
    }
    out = std::move(tmp);
    return true;
}

bool Cache::storeToDisk(const CacheKey& key, const Program& prog) {
    std::string dir = partitionDir(key);
    std::error_code ec;
    std::filesystem::create_directories(dir, ec);
    if (ec) return false;
    std::vector<uint8_t> bytes = encode(key, prog);
    std::string finalPath = filePath(key);
    ++tempCounter_;
    std::string tmpPath = finalPath + ".tmp" + std::to_string((unsigned long long)tempCounter_) + "." +
                          hex64((uint64_t)(uintptr_t)&prog);
    if (!writeWholeFile(tmpPath, bytes)) {
        std::filesystem::remove(tmpPath, ec);
        return false;
    }
    std::filesystem::rename(tmpPath, finalPath, ec);
    if (ec) {
        // 某些平台不支持覆盖式 rename：先删除目标再重试
        std::error_code ec2;
        std::filesystem::remove(finalPath, ec2);
        ec.clear();
        std::filesystem::rename(tmpPath, finalPath, ec);
        if (ec) {
            std::filesystem::remove(tmpPath, ec2);
            return false;
        }
    }
    return true;
}

bool Cache::load(const CacheKey& key, Program& out) {
    if (mode_ == CacheMode::Off) {
        lastStatus_ = CacheStatus::Disabled;
        return false;
    }
    std::string mk = memoryKey(key);
    auto mit = memory_.find(mk);
    if (mit != memory_.end()) {
        out = mit->second;
        ++stats_.hits;
        lastStatus_ = CacheStatus::HitMemory;
        log(std::string("命中内存缓存：") + filePath(key));
        return true;
    }
    if (mode_ == CacheMode::Memory || mode_ == CacheMode::ReadOnly) {
        if (mode_ == CacheMode::Memory) {
            ++stats_.misses;
            lastStatus_ = CacheStatus::Miss;
            log("内存缓存未命中：" + filePath(key));
            return false;
        }
    }
    // 磁盘与只读模式：读取分平台分区文件
    bool corrupt = false;
    Program diskProg;
    if (loadFromDisk(key, diskProg, corrupt)) {
        out = std::move(diskProg);
        memory_[mk] = out;
        ++stats_.hits;
        lastStatus_ = CacheStatus::HitDisk;
        log(std::string("命中磁盘缓存：") + filePath(key));
        return true;
    }
    if (corrupt) {
        ++stats_.corruptions;
        lastStatus_ = CacheStatus::CorruptFallback;
        log("缓存文件损坏或校验失败，已回退重新编译：" + filePath(key));
        return false;
    }
    ++stats_.misses;
    lastStatus_ = CacheStatus::Miss;
    log("磁盘缓存未命中：" + filePath(key));
    return false;
}

void Cache::store(const CacheKey& key, const Program& prog) {
    if (mode_ == CacheMode::Off || mode_ == CacheMode::ReadOnly) {
        if (mode_ == CacheMode::ReadOnly) lastStatus_ = CacheStatus::Disabled;
        return;
    }
    std::string mk = memoryKey(key);
    if (mode_ == CacheMode::Memory) {
        memory_[mk] = prog;
    } else {
        memory_[mk] = prog;
        if (!storeToDisk(key, prog)) {
            log("写入磁盘缓存失败：" + filePath(key));
            return;
        }
    }
    ++stats_.stores;
    lastStatus_ = CacheStatus::Stored;
    log("已写入缓存：" + filePath(key));
}

} // namespace li
