# 提示词记录

本文档按时间顺序记录用户发送给代理的全部提示词。任何代理在本仓库开展工作前，必须先完整读取本文件；用户每次发来的话，都必须原样追加到本文件末尾。

说明：条目 2–6 的顺序按对话重建，文字内容均为原文。

---

## 提示 1：M1 批次 0 任务书

你是一名资深 Rust 编译器工程师。现在从零搭建一门名为 li（中文名“李”）的编译型中文编程语言的 M1 批次 0 骨架。只做骨架，不实现任何编译器功能。

# 一、项目身份
- 语言名：li / 李
- 文件扩展名：.li（主），.李（等价别名）；打开文件前对文件名做 NFC 归一化再比较
- CLI 命令：li
- 仓库：[REDACTED]:LiStudioorg/li.git（必须用 SSH，禁止 HTTPS）
- Git 用户名：li，邮箱：[REDACTED]
- 编译器实现语言：Rust stable，edition 2021
- 开源协议：MIT OR Apache-2.0 双协议，使用者任选其一
- 最终目标：全平台全架构、自写后端直接生成二进制、最严编译期警告器
- M1 最终目标：`函数 主() -> 整数 { 返回 42 }` 编译为 Linux x86-64 纯静态 ELF，执行退出码 42
- 本次只做 M1 批次 0：workspace 骨架 + 接口签名 + 测试骨架 + 开源协议 + Git 签名提交推送

# 二、语言与文本规范（强制）
- 所有代码注释、文档注释、README、提交说明、诊断文案、测试名称与失败信息，必须使用简体中文
- 代码标识符（类型名、函数名、变量名、crate 名、模块名）使用英文，注释解释用简体中文
- 禁止中英文混排注释；禁止使用繁体中文；禁止使用英文注释
- Git commit message 使用简体中文，格式：`M1 批次 0：工作区骨架与接口定义`

# 三、批次 0 交付物（仅此，不多做）
1. Cargo workspace 根 Cargo.toml
2. 10 个 crate，每个 lib.rs 只有公开类型/函数签名，函数体一律 todo!()
3. examples/m1_minimal.li，内容精确为：函数 主() -> 整数 { 返回 42 }
4. tests/e2e/ 测试骨架（可 #[ignore]），断言 CLI 编译后退出码 42
5. 确定性测试骨架：同一输入编译两次输出字节一致（可 #[ignore]）
6. 全角归一化与中文/ASCII 关键字等价性测试骨架
7. 开源协议文件：LICENSE-MIT、LICENSE-APACHE，每个 crate 的 Cargo.toml 声明 license = "MIT OR Apache-2.0"
8. 根 README.md（简体中文），包含项目简介与开源协议声明
9. Git 签名提交并通过 SSH 推送到远程

# 四、目录结构与接口签名（严格照写，不扩展）

li/
  Cargo.toml
  README.md
  LICENSE-MIT
  LICENSE-APACHE
  crates/
    li-source/
    li-lexer/
    li-ast/
    li-parser/
    li-diagnostic/
    li-target/
    li-elf/
    li-codegen/
    li-driver/
    li-cli/
  tests/e2e/
  examples/m1_minimal.li

li-source:
/// 源码映射表，保存文件路径、原文与行列换算所需信息
pub struct SourceMap;
/// 源码区间，使用字节偏移
pub struct Span { pub start: usize, pub end: usize }
impl SourceMap {
  /// 创建源码映射表
  pub fn new(path: impl Into<String>, text: String) -> Self { todo!() }
  /// 将字节区间转换为从 1 开始的行号与列号
  pub fn span_to_line_col(&self, span: Span) -> (usize, usize) { todo!() }
}
/// 将全角标点归一化为半角，字符串与注释内部不归一化
pub fn normalize_fullwidth(input: &str) -> String { todo!() }

li-lexer:
/// 词法单元种类；中文关键字与 ASCII 别名归一为同一种类
pub enum TokenKind { Fn, Return, Ident, Int, Arrow, LParen, RParen, LBrace, RBrace, Eof }
/// 词法单元，携带种类与源码区间
pub struct Token { pub kind: TokenKind, pub span: li_source::Span }
/// 对源码执行词法分析
pub fn lex(source: &li_source::SourceMap) -> Vec<Token> { todo!() }
中文关键字与 ASCII 别名归一为同一 TokenKind：函数/fn→Fn，返回/return→Return

li-ast:
/// AST 节点索引
pub type NodeId = usize;
/// 抽象语法树，所有节点集中存放于 nodes
pub struct Ast { pub nodes: Vec<Node> }
/// AST 节点种类
pub enum Node {
  /// 函数声明：名称、返回类型、函数体
  FnDecl { name: NodeId, ret: NodeId, body: NodeId },
  /// 语句块
  Block(Vec<NodeId>),
  /// 返回语句
  Return(NodeId),
  /// 整数字面量
  IntLit(i64),
}
/// 创建空语法树
pub fn new_ast() -> Ast { todo!() }

li-parser:
/// 将词法单元序列解析为抽象语法树
pub fn parse(tokens: &[li_lexer::Token]) -> Result<li_ast::Ast, Vec<li_diagnostic::Diagnostic>> { todo!() }

li-diagnostic:
/// 诊断信息，携带源码区间、错误码与中文消息
pub struct Diagnostic { pub span: li_source::Span, pub code: &'static str, pub message: String }
/// 将诊断渲染为带行列号的中文错误信息
pub fn render(diagnostics: &[Diagnostic], source: &li_source::SourceMap) -> String { todo!() }

li-target:
/// 目标平台描述
pub struct TargetSpec { pub arch: Arch, pub os: Os, pub abi: Abi, pub entry: &'static str, pub object_format: ObjectFormat }
/// 目标架构
pub enum Arch { X86_64 }
/// 目标操作系统
pub enum Os { Linux }
/// 目标 ABI
pub enum Abi { SysV }
/// 目标文件格式
pub enum ObjectFormat { Elf }
/// 返回 M1 使用的宿主目标平台
pub fn host_m1() -> TargetSpec { todo!() }

li-elf:
/// 根据机器码、入口地址与目标平台生成 ELF 可执行文件字节
pub fn build(code: &[u8], entry: u64, target: &li_target::TargetSpec) -> Vec<u8> { todo!() }

li-codegen:
/// 将语法树降级为目标平台机器码
pub fn codegen(ast: &li_ast::Ast, target: &li_target::TargetSpec) -> Vec<u8> { todo!() }

li-driver:
/// 编译入口：读取源码，依次执行词法、语法、代码生成与 ELF 写出
pub fn compile(path: &std::path::Path, out: &std::path::Path) -> Result<(), Vec<li_diagnostic::Diagnostic>> { todo!() }

li-cli:
/// 命令行入口，解析参数并调用 li_driver::compile
/// 用法：li 构建 <file.li> -o <out>
main 解析参数并调用 li_driver::compile

# 五、硬约束（批次 0 也必须遵守）
1. 确定性：遍历顺序用 Vec + 显式排序键，禁止依赖 HashMap 迭代顺序影响输出
2. AST 用 Vec<Node> + NodeId（arena + 索引），禁止 Rc<RefCell<>> 和循环引用
3. .李 文件路径先 NFC 归一化再比较扩展名
4. li-elf 与 li-codegen 只接受 TargetSpec，不硬编码 x86-64 常量
5. 编译器内部错误用 panic；只有用户源码诊断走 li_diagnostic::Diagnostic
6. 不引入额外依赖，除非 thiserror 或同类最小诊断辅助
7. 每个 crate 的 Cargo.toml 必须包含 license = "MIT OR Apache-2.0"

# 六、开源协议要求
- 根目录放置 LICENSE-MIT（MIT 协议全文）与 LICENSE-APACHE（Apache-2.0 协议全文）
- 每个 crate 的 Cargo.toml 写明 license = "MIT OR Apache-2.0"
- README.md 末尾用简体中文声明：
  ## 开源协议
  本项目采用 MIT 或 Apache-2.0 双协议，使用者可任选其一。
  - Apache License, Version 2.0（LICENSE-APACHE）
  - MIT License（LICENSE-MIT）

# 七、Git 签名与 SSH 推送流程（必须严格执行）
1. 在本仓库执行：
   git config user.name "li"
   git config user.email "[REDACTED]"
   git config gpg.format ssh
   git config user.signingkey ~/.ssh/id_li_signing.pub
   git config commit.gpgsign true
2. 建立 allowed_signers：
   mkdir -p ~/.config/git
   echo "[REDACTED] $(awk '{print $1" "$2}' ~/.ssh/id_li_signing.pub)" > ~/.config/git/allowed_signers
   git config gpg.ssh.allowedSignersFile ~/.config/git/allowed_signers
3. 提交并签名：
   git add -A
   git commit -S -m "M1 批次 0：工作区骨架与接口定义"
4. 本地验证签名：
   git log --show-signature -1
   必须看到 Good "ssh" signature 才能继续
5. 确认远端为 SSH：
   git remote set-url origin [REDACTED]:LiStudioorg/li.git
6. 推送：
   git push -u origin main
7. 每次后续提交都必须先 git commit -S 并本地验证签名，再 push；签名不通过禁止推送

# 八、验收标准
- cargo build 通过
- cargo test 通过（e2e 与确定性测试可 #[ignore]，但骨架存在）
- examples/m1_minimal.li 内容精确为：函数 主() -> 整数 { 返回 42 }
- 10 个 crate 均存在，接口签名与第四节完全一致，函数体为 todo!()
- 所有注释、README、测试失败信息、提交说明均为简体中文
- 根 Cargo.toml workspace members 包含全部 10 个 crate
- LICENSE-MIT、LICENSE-APACHE 存在，每个 crate 的 Cargo.toml 声明 license = "MIT OR Apache-2.0"
- git log --show-signature -1 显示 Good "ssh" signature
- 已通过 SSH 推送到 [REDACTED]:LiStudioorg/li.git
- GitHub 提交旁显示 Verified 徽章

# 九、禁止事项
- 不实现任何 lexer/parser/codegen/ELF 逻辑，批次 0 只写签名
- 不添加类型检查、警告器、控制流、字符串、libc、动态链接
- 不改变 crate 划分或接口签名（除非编译无法通过且明确说明原因）
- 不用 HTTPS 推送，不跳过签名
- 不使用英文或繁体中文写注释、文档、提交说明
- 不在输出中显示私钥内容

# 十、执行顺序
1. 创建 workspace 与 10 个 crate 空壳
2. 按第四节写入接口签名与简体中文注释
3. 创建 examples/m1_minimal.li 与 tests/e2e 骨架
4. 添加 LICENSE-MIT、LICENSE-APACHE，并在每个 Cargo.toml 声明 license = "MIT OR Apache-2.0"
5. 编写根 README.md（简体中文，含开源协议声明）
6. cargo build 与 cargo test 确认骨架可编译可运行
7. 配置 Git 身份与 SSH 签名
8. git add -A && git commit -S -m "M1 批次 0：工作区骨架与接口定义"
9. git log --show-signature -1 验证签名
10. SSH 推送到远端
11. 汇报：提交哈希、签名验证输出、推送结果、cargo build 与 cargo test 结果、最终目录树

---

## 提示 2

切换到中文模式，用中文思考和输出。

## 提示 3

不是啊 你就用那个推送密钥 就是那个签名密钥

（含义：不要查找不存在的 ~/.ssh/id_li_signing.pub，直接使用现有的 ~/.ssh/id_ed25519 推送密钥兼作 SSH 签名密钥，即 git config user.signingkey 指向 ~/.ssh/id_ed25519.pub。）

## 提示 4

切换到中文模式，用中文思考和输出。

## 提示 5

你先别管这个了

## 提示 6

你先别管这个了

## 提示 7

记得把我给你那个提示词写进一个md,AGENTS.md里面写上自动读那个，每次我给你的提示词都写在那里，也就是我每次发给你的话都写进那个md

## 提示 8

切换到中文模式，用中文思考和输出。并且把这个写入AGENTS.md

## 提示 9

继续

## 提示 10

你之前的推送已成功，但 GitHub 验证失败的原因是 `no_user`（提交邮箱未关联到已验证的账户，或 SSH 密钥未注册为签名密钥）。这属于账户配置问题，不是签名本身的问题。

用户已在浏览器中完成以下操作（请向用户确认是否完成）：
1. 在 GitHub 的 Emails 设置中，已验证 `[REDACTED]`。
2. 在 GitHub 的 SSH and GPG keys 中，已将本地公钥（~/.ssh/id_li_signing.pub 或实际使用的公钥）单独添加为 **Signing Key**（不是 Authentication Key）。

用户确认完成后，请执行以下操作来触发 GitHub 重新验证历史提交：
1. 执行 `git log --format="%H %ae %s" -n 2`，确认两个提交的 committer email 都是 `[REDACTED]`。
2. 对最近的两个提交进行交互式变基并重新签名。使用以下非交互命令（将 `HEAD~2` 替换为实际需要重签的提交范围）：
   `GIT_SEQUENCE_EDITOR=: git rebase -i HEAD~2 --exec "git commit --amend --no-edit -S"`
   如果变基过程出现冲突或中断，请先解决或中止（`git rebase --abort`），并如实向用户报告。
3. 重新签名后，执行 `git log --show-signature -2`，确认两个提交在本地依然显示 `Good "git" signature`。
4. 执行强制推送：`git push --force-with-lease origin main`。
5. 推送成功后，通过 GitHub API 验证两个提交的 `verification` 状态：
   `gh api repos/LiStudioorg/li/commits/$(git rev-parse HEAD) --jq '.commit.verification'`
   确认 `reason` 字段是否已变为 `valid` 或 `verified` 为 `true`。
6. 将验证结果（API 输出）和最终的 `git log --oneline -2` 报告给用户。

## 提示 11

别废话了，现在立刻执行以下操作，把这两个提交的签名彻底修好，并强制覆盖远端分支。

核心原因：之前推送的提交被 GitHub 判定为 `no_user`（未验证）。现在用户在 GitHub 网页端已经绑定了 `[REDACTED]`，并且已经把公钥添加为 **Signing Key**。

立刻按以下步骤执行：

1. 强制修正本地 Git 身份：
   git config user.name "li"
   git config user.email "[REDACTED]"
   git config gpg.format ssh
   git config user.signingkey ~/.ssh/id_li_signing.pub
   git config commit.gpgsign true

2. 强制重写最近两个提交并重新签名（使用非交互模式，防止卡住）：
   GIT_SEQUENCE_EDITOR=: git rebase -i HEAD~2 --exec "git commit --amend --no-edit -S"

3. 检查重写后的结果：
   git log --show-signature -2
   确保两个提交的提交者邮箱都是 `[REDACTED]`，且输出包含 `Good "git" signature`（或者 ssh signature）。

4. 强制覆盖推送到远端：
   git push --force origin main

5. 推送完毕后，调用 GitHub API 验证最新提交的签名状态：
   gh api repos/LiStudioorg/li/commits/main --jq '.commit.verification'
   确认返回的 `verified` 字段是否为 `true`，或者 `reason` 是否为 `valid`。

6. 把 API 返回的 verification JSON 结果原样输出给我。

不要再提什么沙箱 DNS 问题，之前已经配过 `ssh.github.com:443` 了，直接干！立刻！马上！

## 提示 12

指纹已经完全确认一致（GitHub 和本地均为 SHA256:ABpule0...），密钥类型也确认添加了 Signing Key。用户确认 GitHub 的 Emails 设置中 [REDACTED] 已经是 Verified 状态。

目前依然报 no_user，说明提交对象里的 Author 和 Committer 信息没有被 GitHub 完全正确解析，或者有缓存残留。

现在执行最后一次终极重写（强制显式指定 Author 和 Committer，不要依赖 git config）：
1. 重置所有历史提交（包括第一个提交），使用明确的作者和提交者信息，并重新签名：
   git rebase -i --root --exec "git commit --amend --no-edit -S --author='li <[REDACTED]>'" --env "GIT_COMMITTER_NAME='li' GIT_COMMITTER_EMAIL='[REDACTED]'"
2. 强制推送到远端：
   git push --force origin main
3. 等待 10 秒，再次调用匿名 API 检查最新提交状态：
   curl -s https://api.github.com/repos/LiStudioorg/li/commits/main | grep -E '"verified"|"reason"'
4. 把 API 的输出结果和 git log -1 --format="%an <%ae> | %cn <%ce>" 的输出结果报告给我。

## 提示 13

继续

## 提示 14

M1 批次 0 骨架已完成。现在开始 M1 批次 1：实现 `li-source` 和 `li-diagnostic` 两个 crate 的全部逻辑，并编写单元测试。

# 全局约束
1. 代码、注释、文档、测试报错信息必须全部使用简体中文。
2. 严格遵守 M1 批次 0 定下的接口签名，不得随意修改。
3. 不依赖 `Rc<RefCell<>>`，保持确定性。
4. 【严厉警告】在执行 Git 命令时，绝对禁止将 `[REDACTED]` 等任何脱敏占位符写入配置。必须使用真实的 `git config user.email "[REDACTED]"` 和 `user.name "li"`。

# 任务一：实现 li-source
1. 引入 `unicode-normalization` 依赖（仅此一个外部依赖），实现 `.李` 文件路径的 NFC 归一化工具函数 `pub fn normalize_path_nfc(path: &str) -> String`。
2. 实现 `SourceMap`：
   - 内部存储文件路径、源码原文，以及每一行的起始字节偏移量（`Vec<usize>`）。
   - `new` 函数需预处理行偏移。
   - `span_to_line_col` 基于行偏移计算 1-based 的行号和列号。
3. 实现 `normalize_fullwidth`：
   - 将代码区的全角标点归一化为半角：`，` -> `,`，`：` -> `:`，`；` -> `;`，`（）` -> `()`，`｛｝` -> `{}`，`“”` -> `"`，`‘’` -> `'`，`！` -> `!`，`？` -> `?`，`【】` -> `[]`。
   - 保留字符串字面量（内部字符）和注释内部的全角标点不归一化（写一个简单的状态机跳过 `//` 和 `/* */` 以及 `"..."`）。
   - 如果遇到全角空格（U+3000）或不间断空格，直接抛出 panic 或返回包含“全角空格”的错误提示（具体看接口限制，若无法返回 Result 就保留原样让词法分析器去报错，但如果是代码区，最好替换为半角普通空格）。

# 任务二：实现 li-diagnostic
1. 补充 `Diagnostic` 的构造函数：
   - `pub fn new(span: li_source::Span, code: &'static str, message: String) -> Self`
2. 实现 `render` 函数：
   - 输入诊断列表和源码映射表。
   - 输出带有醒目排版的中文错误提示，格式如下：
     错误 [错误码]: 简明原因
       --> 文件名:行号:列号
        |
     行号 | 源码该行内容
        | ^^^^ (根据 span 长度高亮错误位置)
   - 处理多个诊断时用 `\n\n` 分隔。

# 测试要求
- 为 `normalize_fullwidth` 编写测试：验证普通全角转半角、字符串内不转、注释内不转。
- 为 `SourceMap` 编写测试：验证多行文本、含中文字符（UTF-8 多字节）时的行列号计算绝对正确。
- 为 `render` 编写测试：验证输出字符串包含正确的行列号和源码片段。

# Git 提交与推送
完成上述代码编写和单元测试（`cargo test -p li-source -p li-diagnostic` 必须全绿）后，执行：
1. git add -A
2. git config user.email "[REDACTED]" && git config user.name "li"
3. git commit -S -m "M1 批次 1：实现源码映射与中文诊断渲染"
4. git push origin main
5. 验证 `git log --show-signature -1` 并确认远端推送成功。

## 提示 15

M1 批次 1 已成功，绿标保持。现在进入 M1 批次 2：实现 `li-lexer` 词法分析器。

# 全局约束
1. 代码、注释、文档、测试报错信息必须全部使用简体中文。
2. 严格遵守接口签名，保持数据结构的确定性。
3. 【严厉警告】Git 操作必须使用全局真实邮箱，绝对禁止将任何脱敏占位符写入配置。

# 任务：实现 li-lexer
1. 补充 `TokenKind` 定义，确保包含以下类别：
   - 关键字：`Fn`（函数/fn）、`Return`（返回/return）、`IntType`（整数/int）、`Ident`（标识符，支持中文）、`IntLiteral`（整数常量）
   - 符号：`Arrow`（->）、`LParen`（(）、`RParen`（)）、`LBrace`（{）、`RBrace`（}）
   - 其他：`Eof`（文件结束）、`Error`（非法字符）
2. 实现 `lex` 函数：
   - 输入是 `&SourceMap`。
   - 内部逻辑调用 `li_source::normalize_fullwidth` 做基础归一化，但**必须保证 Token 的 Span 依然指向用户原始输入的源码位置**（全角转半角可能导致字符数一致，但字节偏移需要注意，M1 暂只支持等长替换）。
   - 跳过空白字符（空格、换行、制表符）。
   - 跳过单行注释 `//`（注释内不处理全角）。
   - 识别中文及英文字母/下划线开头的标识符。利用最长匹配原则，先匹配关键字（函数、返回、整数、fn、return、int），匹配不上则作为普通 `Ident`。
   - 识别 `->`。
   - 识别数字（M1 只做简单的非负整数，如有前导 0 给 warning 但继续解析）。
   - 遇到无法识别的字符，生成 `TokenKind::Error` 并继续尝试向后扫描（不要直接 panic，方便后续诊断）。
3. 测试要求：
   - 验证中文关键字和 ASCII 别名被解析为同一个 `TokenKind`：`函数` 和 `fn` 均为 `Fn`。
   - 验证全角标点：`函数 主（）-> 整数 ｛ 返回 42 ｝` 必须能正确切分。
   - 验证标识符支持中文：`设 变量 = 1`。
   - 验证带 Span 的列号准确性（中文字符占 1 个列号）。
   - 测试 `cargo test -p li-lexer` 必须全绿。

# Git 提交与推送
完成并通过测试后，执行：
1. git add -A
2. git config user.email "[REDACTED]" && git config user.name "li"
3. git commit -S -m "M1 批次 2：实现词法分析器与中文关键字映射"
4. git push origin main
5. 验证 git log --show-signature -1 显示签名，且 API 验证 state=valid。
