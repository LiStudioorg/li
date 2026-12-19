# 协作与仓库规范（AGENTS.md）

本文件面向所有参与“李”语言实现的协作者与自动化代理。开始工作前请完整阅读本文件与 `todo.md`。

## 项目定位

“李”是一门面向中文开发者的静态强类型编程语言，使用 C++20 实现词法分析、递归下降与 Pratt 解析、语义检查、三地址线性 IR、寄存器字节码虚拟机、精确追踪式 GC、分节磁盘缓存与中文诊断。宿主运行时核心遵循 C 风格子集，编译关闭异常与 RTTI（`-fno-exceptions -fno-rtti`），不依赖任何第三方库。

## 硬性约束

1. 用户体验固定为 `李 文件名.李`，源文件扩展名固定为 `.李`。
2. 不搞自举，不依赖 LLVM / QBE / Cranelift，不生成 C 代码。
3. 所有交付文档与代码注释使用简体中文；不得使用被禁止的营销性等级用语与阶段序号标签（详见仓库测试中的禁用词检查），应直接陈述当前实现与路线图。
4. **`方案.md` 仅本地参考，严禁提交、暂存或推送到远程仓库**。该文件已写入 `.gitignore`，提交前必须用 `git status` 与 `git ls-files` 复核。
5. 不得声称尚未实现的能力已经支持。未完成项必须如实记录在 `todo.md` 与相关文档中，包括但不限于：JIT/AOT 原生编译、多平台原生后端、模块导入、线程与网络、过程宏、FFI、分代并发 GC、完整泛型单态化与 trait 约束检查。
6. 每次完成功能或修复缺陷后同步更新 `todo.md`。

## 构建与测试

```bash
# 构建（生成 build/李）
bash scripts/构建.sh

# 构建并运行全部自动化测试
bash scripts/测试.sh

# 手动 CMake 构建
cmake -S . -B build -DCMAKE_BUILD_TYPE=Release
cmake --build build --parallel
```

- 编译器二进制名固定为 `李`（Windows 为 `李.exe`）。
- 唯一第三方依赖是测试脚本使用的 Python 3（仅测试阶段需要，编译器本身无第三方依赖）。
- 编译选项必须保持 `-fno-exceptions -fno-rtti`；错误通过诊断引擎与返回码传递，禁止依赖 C++ 异常。

## 提交身份与 SSH 签名

仓库提交必须满足以下配置，`scripts/推送前检查.sh` 会逐项校验：

| 配置项 | 必须值 |
| --- | --- |
| `user.name` | `li63050a` |
| `user.email` | `li63050@foxmail.com` |
| `user.signingkey` | `/root/.ssh/id_ed25519` |
| `gpg.format` | `ssh` |
| `commit.gpgsign` | `true` |
| `gpg.ssh.allowedSignersFile` | `/root/.ssh/allowed_signers` |
| `remote origin` | `git@github.com:LiStudioorg/li.git` |

每次推送前必须执行：

```bash
bash scripts/推送前检查.sh
```

检查内容包括：身份配置、SSH 签名配置、私钥与允许签名者文件存在、`方案.md` 未被版本库跟踪、所有本地提交 `git verify-commit` 通过、SSH 远端认证连通。提交后可用 `git log --show-signature -1` 复核签名。

## 代码约定

- 源码位于 `src/`，入口 `src/main.cpp`；新增源文件需同步加入 `CMakeLists.txt`。
- 所有用户可见诊断使用中文，带错误码、文件路径、行列号、源码片段与修复提示；诊断输出到标准错误。
- 诊断错误码前缀：`李E1xxx` 词法、`李E2xxx` 语法、`李E3xxx` 语义、`李R1xxx` 运行时、`李W3xxx` 警告。
- 字符串插值格式说明符白名单为：`宽度`、`精度`、`对齐`、`进制`、`填充`、`符号`、`零填充`、`调试`；非法说明符或非法取值必须在解析阶段报错。
- 结构体字段赋值采用值语义深拷贝，列表与映射为引用语义；绑定的可变性由 `设 可变` 声明，闭包捕获可变变量时自动装箱。
- 缓存容器格式修改（魔数、版本、节编号、序列化编码或指令集 `Op` 变化）必须提升格式版本并在 `docs/缓存格式.md` 中记录。

## 目录结构

```
src/            编译器与运行时源码
tests/          自动化测试脚本与 .李 用例（positive / negative / runtime）
scripts/        构建、测试、本地安装、推送前检查
docs/           架构、语言规范、运行时与 GC、缓存格式、标准库、错误码、安装发行
.github/        CI 与发行工作流
AGENTS.md       本规范
README.md       项目说明
todo.md         已完成与待办事项
```

## 汇报与变更纪律

- 修改前先查看相关源码与测试，避免覆盖他人未提交的工作。
- 每个真实缺陷修复都应补充或更新对应测试用例（`tests/cases/` 或 `tests/运行测试.py`）。
- 文档描述必须与代码行为一致；若发现不一致，以规格约束为准修正代码或如实记录边界。
