// “李”语言命令行入口：李 [选项] 文件名.李 [-- 程序参数...]
#include "ast.hpp"
#include "cache.hpp"
#include "codegen.hpp"
#include "common.hpp"
#include "lexer.hpp"
#include "parser.hpp"
#include "program.hpp"
#include "runtime.hpp"
#include "sema.hpp"
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <string>
#include <vector>

namespace {

using namespace li;

void printHelp() {
    std::printf(
        "李 语言编译器与运行时 %s（目标平台：%s）\n"
        "\n"
        "用法：\n"
        "  李 [选项] <文件名.李> [-- 程序参数...]\n"
        "\n"
        "选项：\n"
        "  -h, --帮助, --help            显示本帮助\n"
        "  -V, --版本, --version         显示版本与目标平台\n"
        "  --检查, --check               只做词法/语法/语义检查，不执行\n"
        "  --缓存=磁盘|内存|关闭|只读     选择编译缓存模式（默认：磁盘）\n"
        "  --cache=disk|memory|off|readonly  缓存模式的英文写法\n"
        "  --缓存目录=<目录>             指定缓存根目录\n"
        "  --溢出检查, --overflow-check  开启整数算术溢出检查\n"
        "  --调试信息, --debug-info      生成并缓存调试映射（源行号）\n"
        "  --GC压力, --gc-stress         每次分配前触发回收，用于测试\n"
        "\n"
        "环境变量：\n"
        "  LI_CACHE_DIR   覆盖默认缓存目录（默认 $HOME/.li/缓存）\n"
        "  LI_CACHE_LOG   设为 1 时在标准错误输出缓存命中/写入/损坏回退日志\n"
        "\n"
        "退出码：\n"
        "  0 成功；1 编译期错误；2 运行时错误；64 命令行用法错误\n",
        kCompilerVersion, targetTriple().c_str());
}

void printVersion() {
    std::printf("李 %s（目标平台：%s）\n", kCompilerVersion, targetTriple().c_str());
}

bool readSourceFile(const std::string& path, std::string& out) {
    FILE* fp = std::fopen(path.c_str(), "rb");
    if (!fp) return false;
    out.clear();
    char buf[8192];
    size_t n = 0;
    while ((n = std::fread(buf, 1, sizeof(buf), fp)) > 0) out.append(buf, n);
    bool ok = std::ferror(fp) == 0;
    std::fclose(fp);
    return ok;
}

std::string cacheRootFromEnv() {
    const char* explicitDir = std::getenv("LI_CACHE_DIR");
    if (explicitDir && *explicitDir) return std::string(explicitDir);
    const char* home = std::getenv("HOME");
    if (!home || !*home) home = std::getenv("USERPROFILE");
    if (!home || !*home) home = ".";
    return std::string(home) + "/.li/缓存";
}

bool parseCacheMode(const std::string& s, CacheMode& out) {
    if (s == "磁盘" || s == "disk") { out = CacheMode::Disk; return true; }
    if (s == "内存" || s == "memory") { out = CacheMode::Memory; return true; }
    if (s == "关闭" || s == "off" || s == "none") { out = CacheMode::Off; return true; }
    if (s == "只读" || s == "readonly" || s == "read-only") { out = CacheMode::ReadOnly; return true; }
    return false;
}

const char* runtimeHint(const std::string& code) {
    if (code == "李R1001") return "检查 终止() 的调用条件，或改用 结果<T,E> 返回错误";
    if (code == "李R1003" || code == "李R1004")
        return "请确认下标或切片范围位于 [0, 长度) 内；可先使用 长度() 检查边界";
    if (code == "李R1008") return "检查 断言(条件, 说明) 的条件表达式，或补充失败说明";
    if (code == "李R1010") return "在除法/取模前检查除数是否为零";
    if (code == "李R1011") return "移位位数必须在 0 到 63 之间";
    if (code == "李R1020") return "可使用 检查转为 / 饱和运算，或确认输入范围";
    if (code == "李R1024") return "在解包前使用 是成功() / 匹配 检查变体，或使用 解包或(默认值)";
    if (code == "李R1026") return "在索引映射前使用 包含(键) 或 获取(键) 返回的 选项";
    if (code == "李R1027") return "确认转换的源值与目标类型范围匹配";
    return "请根据错误信息检查该行代码的输入与边界条件";
}

void printRuntimeError(const SourceFile& src, const RuntimeError& err) {
    std::fprintf(stderr, "运行时错误 [%s] %s:%d:1: %s\n",
                 err.code.c_str(), src.path.c_str(), err.line, err.message.c_str());
    std::string text = src.lineText(err.line);
    if (!text.empty()) {
        std::fprintf(stderr, "  %4d | %s\n", err.line, text.c_str());
    }
    std::fprintf(stderr, "  提示：%s\n", runtimeHint(err.code));
    std::fflush(stderr);
}

} // namespace

int main(int argc, char** argv) {
    std::vector<std::string> raw;
    for (int i = 1; i < argc; ++i) raw.push_back(argv[i]);

    bool checkOnly = false;
    bool overflowCheck = false;
    bool debugInfo = false;
    bool gcStress = false;
    bool showHelp = false;
    bool showVersion = false;
    CacheMode cacheMode = CacheMode::Disk;
    std::string cacheRoot = cacheRootFromEnv();
    std::string filePath;
    std::vector<std::string> programArgs;
    bool afterDoubleDash = false;

    auto usageError = [&](const std::string& msg) -> int {
        std::fprintf(stderr, "命令行错误：%s\n使用 '李 --帮助' 查看用法。\n", msg.c_str());
        return 64;
    };

    for (size_t i = 0; i < raw.size(); ++i) {
        const std::string& a = raw[i];
        if (afterDoubleDash) {
            programArgs.push_back(a);
            continue;
        }
        if (a == "--") {
            afterDoubleDash = true;
            continue;
        }
        if (a == "-h" || a == "--帮助" || a == "--help") { showHelp = true; continue; }
        if (a == "-V" || a == "--版本" || a == "--version") { showVersion = true; continue; }
        if (a == "--检查" || a == "--check") { checkOnly = true; continue; }
        if (a == "--溢出检查" || a == "--overflow-check") { overflowCheck = true; continue; }
        if (a == "--调试信息" || a == "--debug-info") { debugInfo = true; continue; }
        if (a == "--GC压力" || a == "--gc-stress") { gcStress = true; continue; }

        auto handleCacheValue = [&](const std::string& value, int& rc) -> bool {
            if (!parseCacheMode(value, cacheMode)) {
                rc = usageError("未知缓存模式 '" + value + "'，可用：磁盘、内存、关闭、只读");
                return false;
            }
            return true;
        };

        if (a.rfind("--缓存=", 0) == 0) {
            int rc = 0;
            if (!handleCacheValue(a.substr(std::strlen("--缓存=")), rc)) return rc;
            continue;
        }
        if (a.rfind("--cache=", 0) == 0) {
            int rc = 0;
            if (!handleCacheValue(a.substr(std::strlen("--cache=")), rc)) return rc;
            continue;
        }
        if (a == "--缓存" || a == "--cache") {
            if (i + 1 >= raw.size()) return usageError("选项 '" + a + "' 缺少值");
            int rc = 0;
            if (!handleCacheValue(raw[++i], rc)) return rc;
            continue;
        }
        if (a.rfind("--缓存目录=", 0) == 0) {
            cacheRoot = a.substr(std::strlen("--缓存目录="));
            if (cacheRoot.empty()) return usageError("缓存目录不能为空");
            continue;
        }
        if (a.rfind("--cache-dir=", 0) == 0) {
            cacheRoot = a.substr(std::strlen("--cache-dir="));
            if (cacheRoot.empty()) return usageError("缓存目录不能为空");
            continue;
        }
        if (a == "--缓存目录" || a == "--cache-dir") {
            if (i + 1 >= raw.size()) return usageError("选项 '" + a + "' 缺少值");
            cacheRoot = raw[++i];
            continue;
        }
        if (!a.empty() && a[0] == '-') {
            return usageError("未知选项 '" + a + "'");
        }
        if (filePath.empty()) {
            filePath = a;
        } else {
            // 文件名之后的非选项参数视作程序参数
            programArgs.push_back(a);
        }
    }

    if (showHelp) { printHelp(); return 0; }
    if (showVersion) { printVersion(); return 0; }
    if (filePath.empty()) {
        std::fprintf(stderr, "命令行错误：缺少源文件\n用法：李 [选项] <文件名.李> [-- 程序参数...]\n");
        return 64;
    }
    if (filePath.size() < std::strlen(".李") ||
        filePath.compare(filePath.size() - std::strlen(".李"), std::strlen(".李"), ".李") != 0) {
        std::fprintf(stderr, "命令行错误：源文件扩展名必须为 .李，实际为 '%s'\n", filePath.c_str());
        return 64;
    }

    SourceFile src;
    src.path = filePath;
    if (!readSourceFile(filePath, src.content)) {
        std::fprintf(stderr, "无法读取源文件：%s\n", filePath.c_str());
        return 1;
    }
    src.buildIndex();

    // 编译选项参与缓存键，避免不同选项之间错误复用
    std::string optString = std::string("overflow=") + (overflowCheck ? "1" : "0") +
                            ";debug=" + (debugInfo ? "1" : "0") +
                            ";gc=" + (gcStress ? "1" : "0") +
                            ";fmt=licache1";
    uint64_t optionsHash = fnv1a64(optString);
    CacheKey key = Cache::makeKey(src.content, optionsHash, kCompilerVersion);

    const char* cacheLogEnv = std::getenv("LI_CACHE_LOG");
    bool cacheLog = cacheLogEnv && *cacheLogEnv && std::strcmp(cacheLogEnv, "0") != 0;
    Cache cache(cacheMode, cacheRoot, cacheLog);

    Program prog;
    bool loaded = cache.load(key, prog);
    if (!loaded) {
        DiagEngine diag;
        Lexer lexer(src.content, diag);
        std::vector<Token> tokens = lexer.scanAll();

        ModuleAst module;
        if (!diag.hasErrors()) {
            Parser parser(std::move(tokens), diag);
            module = parser.parseModule();
        }
        if (!diag.hasErrors()) {
            Sema sema(module, diag);
            sema.analyze();
        }
        if (!diag.hasErrors()) {
            Codegen codegen(module, diag);
            prog = codegen.generate();
        }
        diag.emit(src);
        if (diag.hasErrors()) return 1;
        cache.store(key, prog);
    }

    if (checkOnly) {
        std::printf("检查通过：%s\n", filePath.c_str());
        return 0;
    }

    VM vm(prog, src, overflowCheck, gcStress);
    vm.setProgramArgs(programArgs);
    bool ok = vm.run();
    if (!ok) {
        printRuntimeError(src, vm.error);
        return 2;
    }
    return 0;
}
