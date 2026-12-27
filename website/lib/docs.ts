import type { Lang } from "./content";

export type DocBlock =
  | { type: "p"; text: string }
  | { type: "h3"; text: string }
  | { type: "code"; title?: string; code: string }
  | { type: "list"; items: string[]; ordered?: boolean }
  | { type: "table"; headers: string[]; rows: string[][] }
  | { type: "callout"; tone?: "info" | "warn" | "success"; title: string; text: string }
  | { type: "links"; items: { label: string; href: string; external?: boolean }[] }
  | {
      type: "steps";
      items: { title: string; body: string; code?: string }[];
    };

export interface DocSection {
  id: string;
  number: string;
  title: string;
  summary: string;
  blocks: DocBlock[];
}

export interface DocsCopy {
  badge: string;
  title: string;
  description: string;
  tocTitle: string;
  updated: string;
  copyLabel: string;
  copiedLabel: string;
  backHome: string;
  nextLabel: string;
  prevLabel: string;
  tipTitle: string;
}

export const docs: Record<
  Lang,
  { copy: DocsCopy; sections: DocSection[] }
> = {
  en: {
    copy: {
      badge: "DOCS · v0.3.0-dev",
      title: "li Documentation",
      description:
        "Everything you need to install li, learn the language, understand the toolchain and follow the pure-native toolchain.",
      tocTitle: "ON THIS PAGE",
      updated: "Updated December 2026",
      copyLabel: "Copy",
      copiedLabel: "Copied",
      backHome: "Back to home",
      nextLabel: "Next",
      prevLabel: "Previous",
      tipTitle: "Tip",
    },
    sections: [
      {
        id: "overview",
        number: "01",
        title: "Overview",
        summary: "What li is, what it values, and where it is today.",
        blocks: [
          {
            type: "p",
            text: "**li** is a statically typed, compiled systems language with a fully self-developed toolchain. The lexer, parser, type and ownership checker, LIR optimizer, assembler, object writers and linkers all live in one repository — with no LLVM, MLIR or third-party compiler libraries.",
          },
          {
            type: "p",
            text: "The project is currently at `0.3.0-dev` (M3). The compiler is pure native: `.li` source goes through lexer/parser, sema, LIR and the `-O1` optimizer directly to x86-64 ELF64 or AArch64 Mach-O. `li build`, `li run` and `li test` all use native executables. Remaining work is native stage2 self-hosting, AArch64 aggregates, more targets, optimizer v2 and performance gates.",
          },
          {
            type: "table",
            headers: ["Property", "Value"],
            rows: [
              ["Typing", "Static, compiled, with move semantics and borrow checking"],
              ["Memory model", "Ownership + explicit `unsafe(id, reason, invariant)` contracts"],
              ["Primary repository", "[github.com/LiStudioorg/li](https://github.com/LiStudioorg/li) (source of truth)"],
              ["Backup mirrors", "[gitea.com/LiStudioorg/li](https://gitea.com/LiStudioorg/li) · [codeberg.org/LiStudioorg/li](https://codeberg.org/LiStudioorg/li)"],
              ["Native formats", "ELF64 (x86-64 Linux) · Mach-O (AArch64 Apple silicon)"],
              ["Self-hosting", "li frontend in `compiler/li-front` + Rust seed compiler"],
              ["Version", "`0.3.0-dev`"],
              ["License", "MIT OR Apache-2.0"],
            ],
          },
          {
            type: "callout",
            tone: "info",
            title: "Design north star",
            text: "A fully native pipeline from source to executable, owned end to end. Every layer is inspectable, every unsupported feature fails honestly at compile time, and everything from IR to executable is owned in-house.",
          },
        ],
      },
      {
        id: "quick-start",
        number: "02",
        title: "Quick start",
        summary: "Install li, build from source and run your first program.",
        blocks: [
          {
            type: "p",
            text: "Requirements: Linux x86-64, Rust toolchain `1.101.0` (pinned in `toolchain.lock`), Python `3.12` for test scripts, and the repository's build scripts. No external compiler dependencies are needed.",
          },
          {
            type: "steps",
            items: [
              {
                title: "Install the latest release",
                body: "The install script downloads the latest fire package from GitHub Releases and installs it under ~/.local, with a stable entry point at ~/.local/bin/li.",
                code: `curl -fsSL https://raw.githubusercontent.com/LiStudioorg/li/main/install.sh -o install.sh
bash install.sh

# Optional flags:
bash install.sh --version v0.3.0-dev
bash install.sh --force`,
              },
              {
                title: "Build from source",
                body: "Clone the repository and run build.sh. The seed compiler binary is written to compiler/bootstrap/target/release/li.",
                code: `git clone https://github.com/LiStudioorg/li.git
cd li
./build.sh`,
              },
              {
                title: "Run and build a native binary",
                body: "li run is the compile-and-execute shortcut. li build keeps the generated native executable at the path you choose.",
                code: `li version
li run examples/hello.li

li build examples/hello.li --target x86_64-unknown-linux-gnu -o hello
./hello`,
              },
            ],
          },
          {
            type: "callout",
            tone: "info",
            title: "run vs build",
            text: "`li build` emits a native ELF64 executable directly. `li run` is the convenience shortcut: it compiles a temporary native ELF64 executable and execs it directly.",
          },
          {
            type: "links",
            items: [
              { label: "README", href: "https://github.com/LiStudioorg/li/blob/main/README.md", external: true },
              { label: "Bootstrap & recovery", href: "https://github.com/LiStudioorg/li/blob/main/BOOTSTRAP.md", external: true },
              { label: "Repository", href: "https://github.com/LiStudioorg/li", external: true },
            ],
          },
        ],
      },
      {
        id: "language",
        number: "03",
        title: "Language tour",
        summary: "Types, ownership, structs, enums, impl and unsafe contracts.",
        blocks: [
          {
            type: "p",
            text: "li keeps the surface compact: statically typed primitives, arrays, structs, enums, pattern matching, `impl` blocks and explicit `unsafe` contracts. Mutability is explicit (`let` vs `let mut`) and ownership is checked before code generation.",
          },
          {
            type: "table",
            headers: ["Area", "Today"],
            rows: [
              ["Scalars", "`i64`, `f64`, `bool`, `str`, `()`"],
              ["Compound types", "Arrays `[T]`, `struct`, `enum`/`match`, tuples in progress"],
              ["Abstraction", "`impl` methods, associated functions, `const`, modules and packages"],
              ["References", "`&T` shared borrows, `&mut T` local exclusive borrows, dereference `*`"],
              ["Safety", "Move semantics, borrow checking, three-tier unsafe audit"],
              ["Not yet", "Generics, traits, closures, payload enums — see ROADMAP.md"],
            ],
          },
          {
            type: "h3",
            text: "Structs and methods",
          },
          {
            type: "code",
            title: "point.li",
            code: `struct Point {
    x: i64,
    y: i64,
}

impl Point {
    fn new(x: i64, y: i64) -> Point {
        return Point { x: x, y: y };
    }

    fn sum(&self) -> i64 {
        return self.x + self.y;
    }
}

fn main() {
    let p = Point::new(3, 4);
    __println_i64(p.sum());
}`,
          },
          {
            type: "h3",
            text: "Ownership and explicit mutation",
          },
          {
            type: "code",
            title: "borrow.li",
            code: `let mut x: i64 = 10;
{
    let r = &mut x;
    *r = *r + 5;
}
// x is 15 and the mutable borrow has ended`,
          },
          {
            type: "callout",
            tone: "warn",
            title: "unsafe is a contract, not a switch",
            text: "Unsafe operations require `unsafe(id, reason, invariant)` metadata. The compiler supports forbid / warn / allow policies and can emit an audit report with `li audit --out report.json`.",
          },
        ],
      },
      {
        id: "toolchain",
        number: "04",
        title: "Toolchain architecture",
        summary: "How a .li file becomes an ELF64 or Mach-O executable.",
        blocks: [
          {
            type: "p",
            text: "li owns the whole compilation pipeline. Each stage has a clear contract and can be inspected independently through CLI flags, object-file readers and diagnostics.",
          },
          {
            type: "steps",
            items: [
              { title: "Lexer & parser", body: "UTF-8 tokens, recursive-descent and Pratt parsing into AST items and expressions." },
              { title: "Semantic analysis", body: "Name resolution, module loading, type checking, ownership and borrow checking, unsafe policy enforcement." },
              { title: "LIR & optimizer", body: "Lowering to virtual-register LIR. Optimizer v1 folds constants, simplifies algebra and jumps, and removes dead code (`-O1` default)." },
              { title: "Native backend", body: "x86-64 and AArch64 instruction encoders emit object files with symbols and relocations." },
              { title: "Assembler, object writer & linker", body: "In-house ELF64 / Mach-O writers and linkers resolve symbols, apply relocations and produce the executable." },
            ],
          },
          {
            type: "table",
            headers: ["Component", "Location"],
            rows: [
              ["Rust seed compiler", "`compiler/bootstrap/src/` (`sema`, `lir`, `optimizer`, backends, linkers)"],
              ["Self-hosting frontend", "`compiler/li-front/src/` (`lexer.li`, `parser.li`, `emit.li`, `main.li`)"],
              ["Leaf crates", "`crates/` (`li-ast`, `li-lexer`, `li-parser`, `li-astdump`, `li-tomlkit`)"],
              ["Standard libraries", "`stdlib/` (written in li; `libs` links to it for compatibility)"],
              ["Tests and gates", "`tests/`, `scripts/run_all_tests.sh`, `scripts/selfhost_check.py`"],
            ],
          },
          {
            type: "callout",
            tone: "success",
            title: "Optimization roadmap",
            text: "LIR optimizer v1 is available today (constant folding/propagation, algebraic and jump simplification, unreachable-block removal, liveness DCE, vreg slot compaction; default `-O1`, `-O0` disables). Optimizer v2 will add SSA, inlining, loop optimizations, bounds-check elimination, register allocation and a content-hash check cache.",
          },
        ],
      },
      {
        id: "targets",
        number: "05",
        title: "Native backends & targets",
        summary: "What compiles natively today and what fails honestly.",
        blocks: [
          {
            type: "table",
            headers: ["Target triple", "Object format", "Status"],
            rows: [
              ["`x86_64-unknown-linux-gnu`", "ELF64 executable", "Complete native backend: f64, strings, arrays, structs, env, fs/time/TCP, up to 64 args"],
              ["`aarch64-apple-darwin`", "Mach-O executable", "Assembler, object writer, linker and emulator validation"],
              ["78 other registered targets (80 total)", "—", "Registered but not implemented; compile-time error"],
            ],
          },
          {
            type: "p",
            text: "The x86-64 native backend covers i64/bool/str/f64, string methods, arrays, structs, environment variables, filesystem/time/TCP builtins, and more than 6 arguments via stack passing (up to 64). The AArch64 backend currently covers the i64/bool/str subset and is validated by `li emu` plus `macho_inspect.py`; f64 and aggregates are pending. Unsupported constructs produce explicit compile-time diagnostics.",
          },
          {
            type: "code",
            title: "Build for a native target",
            code: `# Linux x86-64 ELF64
li build examples/hello.li --target x86_64-unknown-linux-gnu -o hello

# Inspect the object file
li objinfo hello.o

# List registered targets and backend capabilities
li targets
li caps`,
          },
          {
            type: "callout",
            tone: "info",
            title: "Backend contract",
            text: "Unsupported features and targets must produce a clear compile-time diagnostic. The pipeline is 100% native from source to executable.",
          },
        ],
      },
      {
        id: "bootstrap",
        number: "06",
        title: "Bootstrap & recovery",
        summary: "Seed compiler, native stage1 frontend, fire packages and CI backups.",
        blocks: [
          {
            type: "p",
            text: "The bootstrap chain starts from the locked Rust seed compiler (stage0), which compiles the li-written frontend directly into a native x86-64 stage1 ELF (`bootstrap/stage1/li-front.stage1.x86_64`). Its token stream matches the seed on checked samples. Native stage2 is not closed yet because li-front still emits LASM rather than ELF. Every release archives a fire package containing source, native stage1, checksums and a git bundle for offline recovery.",
          },
          {
            type: "code",
            title: "Bootstrap and packaging scripts",
            code: `bash scripts/preflight.sh          # strict toolchain and lockfile checks
bash scripts/bootstrap_chain.sh     # staged bootstrap chain
python3 scripts/selfhost_check.py   # native stage1 token differential
bash scripts/make_fire_package.sh   # build a fire package
bash scripts/backup.sh              # offline backup bundle`,
          },
          {
            type: "list",
            items: [
              "`bootstrap/` stores the stage0 seed index and recovery notes; `BOOTSTRAP.md` is the human runbook.",
              "`backup.yml` runs the Backup (Fire Package) workflow and archives the fire package with 90-day retention.",
              "`release.yml` publishes releases from tags with SHA256SUMS and install assets consumed by `install.sh`.",
              "`ci.yml` runs preflight, locked builds, quality gates and the native stage1 check on every push and pull request.",
            ],
          },
          {
            type: "callout",
            tone: "info",
            title: "Clean checkout rule",
            text: "Build artifacts and `build/` are not committed. `scripts/bootstrap_chain.sh` compiles `compiler/li-front/src/main.li` natively, refreshes the archived stage1 ELF and `SHA256SUMS`, then runs a hello token smoke test, so clean CI checkouts and the Backup workflow stay reproducible.",
          },
        ],
      },
      {
        id: "roadmap",
        number: "07",
        title: "Roadmap & performance goals",
        summary: "M1 and M2 are complete. M3 focuses on native self-hosting and performance.",
        blocks: [
          {
            type: "table",
            headers: ["Milestone", "Status", "Highlights"],
            rows: [
              ["M1 · Foundation", "Complete", "Seed compiler, type/ownership checks, LIR v1, x86-64 ELF64, AArch64 Mach-O"],
              ["M2 · Language", "Complete", "Structs, arrays, enums, match, impl, &mut borrows, const, li frontend, native x86-64 runtime"],
              ["M3 · Native completion", "In progress", "x86-64 backend complete; native stage1 archived; stage2/stage3 self-hosting, SSA + register allocation, cache, performance gates pending"],
            ],
          },
          {
            type: "h3",
            text: "Hard targets",
          },
          {
            type: "table",
            headers: ["Target", "Metric", "Status"],
            rows: [
              ["Type-check speed", "≤ 5 seconds for large projects (faster on content-hash cache hit)", "In progress"],
              ["Compile speed", "≤ 5 seconds for native stage2 compiling itself", "In progress"],
              ["Runtime performance", "Beat C -O3 and Rust baselines on unified benchmarks", "In progress"],
              ["Pure native pipeline", "Source compiles directly to ELF64/Mach-O executables", "Done"],
            ],
          },
          {
            type: "callout",
            tone: "warn",
            title: "Honest status",
            text: "These are release gates recorded in todo.md and CI, not claims of completed results. The site will only mark them green after measured runs pass.",
          },
        ],
      },
      {
        id: "cli",
        number: "08",
        title: "CLI reference",
        summary: "Common commands in the li seed compiler.",
        blocks: [
          {
            type: "table",
            headers: ["Command", "Purpose"],
            rows: [
              ["`li version`", "Print compiler version and build information"],
              ["`li run <file.li>`", "Compile-and-execute shortcut (target: native temp binary, exec directly)"],
              ["`li build <file> --target <triple> -o <out>`", "Emit a native executable or object artifact"],
              ["`li test [path]`", "Compile, link and run language / library tests (`--json` report)"],
              ["`li audit <path> --policy X`", "Audit unsafe contracts and emit a JSON report"],
              ["`li targets`", "List and validate the target registry"],
              ["`li caps`", "Print the backend capability table"],
              ["`li objinfo <object>`", "Inspect ELF64 / Mach-O sections, symbols and relocations"],
              ["`li emu <macho>`", "Run an AArch64 Mach-O binary in the built-in emulator"],
              ["`li tokens <file.li>`", "Print the normalized token stream used by lexer diffs"],
            ],
          },
          {
            type: "code",
            title: "Example session",
            code: `$ li version
li 0.3.0-dev

$ li build examples/hello.li --target x86_64-unknown-linux-gnu -o hello
✓ ELF64 executable generated

$ ./hello
你好，li 语言！`,
          },
          {
            type: "callout",
            tone: "warn",
            title: "Native-only commands",
            text: "Use native `li build` targets and `li test`; the compiler has a single pure-native execution path.",
          },
        ],
      },
    ],
  },
  zh: {
    copy: {
      badge: "文档 · v0.3.0-dev",
      title: "li 官方文档",
      description:
        "安装 li、学习语言、理解工具链，以及了解纯原生工具链所需的一切。",
      tocTitle: "本页目录",
      updated: "更新于 2026 年 12 月",
      copyLabel: "复制",
      copiedLabel: "已复制",
      backHome: "返回首页",
      nextLabel: "下一节",
      prevLabel: "上一节",
      tipTitle: "提示",
    },
    sections: [
      {
        id: "overview",
        number: "01",
        title: "概览",
        summary: "li 是什么、坚持什么，以及现在走到哪一步。",
        blocks: [
          {
            type: "p",
            text: "**li** 是一门静态类型、编译型系统语言，拥有全链路自研工具链。词法、语法、类型与所有权检查、LIR 优化器、汇编器、对象文件写入器与链接器都在同一个仓库中，不依赖 LLVM、MLIR 或任何第三方编译器库。",
          },
          {
            type: "p",
            text: "项目当前处于 `0.3.0-dev`（M3）。编译器已是纯原生链路：`.li` 源码经词法/语法、语义、LIR 与 `-O1` 优化器直接生成 x86-64 ELF64 或 AArch64 Mach-O。`li build`、`li run`、`li test` 均使用原生可执行文件。剩余重点是原生 stage2 自举、AArch64 聚合类型、更多目标、优化器 v2 与性能门禁。",
          },
          {
            type: "table",
            headers: ["属性", "取值"],
            rows: [
              ["类型系统", "静态、编译型，带移动语义与借用检查"],
              ["内存模型", "所有权 + 显式 `unsafe(id, reason, invariant)` 契约"],
              ["主仓库", "[github.com/LiStudioorg/li](https://github.com/LiStudioorg/li)（唯一事实来源）"],
              ["备份仓库", "[gitea.com/LiStudioorg/li](https://gitea.com/LiStudioorg/li) · [codeberg.org/LiStudioorg/li](https://codeberg.org/LiStudioorg/li)"],
              ["原生格式", "ELF64（x86-64 Linux）· Mach-O（AArch64 Apple silicon）"],
              ["自举", "`compiler/li-front` 中的 li 前端 + Rust 种子编译器"],
              ["版本", "`0.3.0-dev`"],
              ["许可证", "MIT OR Apache-2.0"],
            ],
          },
          {
            type: "callout",
            tone: "info",
            title: "设计北极星",
            text: "从源码到可执行文件的全原生流水线，每一层都由自己掌控。每一层都可检查，每个未支持的特性在编译期诚实报错，从 IR 到可执行文件全部自研。",
          },
        ],
      },
      {
        id: "quick-start",
        number: "02",
        title: "快速开始",
        summary: "安装 li、从源码构建并运行第一个程序。",
        blocks: [
          {
            type: "p",
            text: "环境要求：Linux x86-64、Rust 工具链 `1.101.0`（锁定在 `toolchain.lock`）、Python `3.12`（仅测试脚本），以及仓库内的构建脚本。不需要任何外部编译器依赖。",
          },
          {
            type: "steps",
            items: [
              {
                title: "安装最新发行版",
                body: "安装脚本从 GitHub Releases 下载最新火种包并安装到 ~/.local，稳定入口为 ~/.local/bin/li。",
                code: `curl -fsSL https://raw.githubusercontent.com/LiStudioorg/li/main/install.sh -o install.sh
bash install.sh

# 可选参数：
bash install.sh --version v0.3.0-dev
bash install.sh --force`,
              },
              {
                title: "从源码构建",
                body: "克隆仓库并运行 build.sh，种子编译器二进制输出到 compiler/bootstrap/target/release/li。",
                code: `git clone https://github.com/LiStudioorg/li.git
cd li
./build.sh`,
              },
              {
                title: "运行并构建原生二进制",
                body: "li run 是编译并执行的快捷入口；li build 会把生成的原生可执行文件保留在你指定的路径。",
                code: `li version
li run examples/hello.li

li build examples/hello.li --target x86_64-unknown-linux-gnu -o hello
./hello`,
              },
            ],
          },
          {
            type: "callout",
            tone: "info",
            title: "run 与 build 的区别",
            text: "`li build` 直接产出原生 ELF64 可执行文件。`li run` 是便捷入口：它编译出临时原生 ELF64 可执行文件并直接 exec。",
          },
          {
            type: "links",
            items: [
              { label: "README", href: "https://github.com/LiStudioorg/li/blob/main/README.zh.md", external: true },
              { label: "自举与恢复", href: "https://github.com/LiStudioorg/li/blob/main/BOOTSTRAP.md", external: true },
              { label: "GitHub 仓库", href: "https://github.com/LiStudioorg/li", external: true },
            ],
          },
        ],
      },
      {
        id: "language",
        number: "03",
        title: "语言导览",
        summary: "类型、所有权、结构体、枚举、impl 与 unsafe 契约。",
        blocks: [
          {
            type: "p",
            text: "li 保持克制的语言表面：静态类型标量、数组、结构体、枚举、模式匹配、`impl` 块与显式 `unsafe` 契约。可变性必须显式声明（`let` 与 `let mut`），所有权在代码生成前完成检查。",
          },
          {
            type: "table",
            headers: ["领域", "当前状态"],
            rows: [
              ["标量", "`i64`、`f64`、`bool`、`str`、`()`"],
              ["复合类型", "数组 `[T]`、`struct`、`enum`/`match`，元组推进中"],
              ["抽象", "`impl` 方法、关联函数、`const`、模块与包"],
              ["引用", "`&T` 共享借用、`&mut T` 局部独占借用、解引用 `*`"],
              ["安全", "移动语义、借用检查、三档 unsafe 审计"],
              ["尚未支持", "泛型、trait、闭包、带负载枚举 — 见 ROADMAP.md"],
            ],
          },
          {
            type: "h3",
            text: "结构体与方法",
          },
          {
            type: "code",
            title: "point.li",
            code: `struct Point {
    x: i64,
    y: i64,
}

impl Point {
    fn new(x: i64, y: i64) -> Point {
        return Point { x: x, y: y };
    }

    fn sum(&self) -> i64 {
        return self.x + self.y;
    }
}

fn main() {
    let p = Point::new(3, 4);
    __println_i64(p.sum());
}`,
          },
          {
            type: "h3",
            text: "所有权与显式修改",
          },
          {
            type: "code",
            title: "borrow.li",
            code: `let mut x: i64 = 10;
{
    let r = &mut x;
    *r = *r + 5;
}
// x 现在是 15，可变借用已经结束`,
          },
          {
            type: "callout",
            tone: "warn",
            title: "unsafe 是契约，不是开关",
            text: "不安全操作必须携带 `unsafe(id, reason, invariant)` 元数据。编译器支持 forbid / warn / allow 策略，也可以通过 `li audit --out report.json` 生成审计报告。",
          },
        ],
      },
      {
        id: "toolchain",
        number: "04",
        title: "工具链架构",
        summary: "一个 .li 文件如何变成 ELF64 或 Mach-O 可执行文件。",
        blocks: [
          {
            type: "p",
            text: "li 自己掌握整条编译流水线。每个阶段都有清晰契约，可以通过 CLI 参数、对象文件读取器与诊断信息独立检查。",
          },
          {
            type: "steps",
            items: [
              { title: "词法与语法", body: "UTF-8 token，递归下降与 Pratt 解析，生成 AST 条目与表达式。" },
              { title: "语义分析", body: "名称解析、模块加载、类型检查、所有权与借用检查、unsafe 策略执行。" },
              { title: "LIR 与优化器", body: "降级到虚拟寄存器 LIR。优化器 v1 做常量折叠、代数与跳转化简、死代码消除（默认 `-O1`）。" },
              { title: "原生后端", body: "x86-64 与 AArch64 指令编码器生成带符号与重定位的目标文件。" },
              { title: "汇编器、对象写入器与链接器", body: "自研 ELF64 / Mach-O 写入器与链接器完成符号解析、重定位并产出可执行文件。" },
            ],
          },
          {
            type: "table",
            headers: ["组件", "位置"],
            rows: [
              ["Rust 种子编译器", "`compiler/bootstrap/src/`（`sema`、`lir`、`optimizer`、后端、链接器）"],
              ["自举前端", "`compiler/li-front/src/`（`lexer.li`、`parser.li`、`emit.li`、`main.li`）"],
              ["叶子 crate", "`crates/`（`li-ast`、`li-lexer`、`li-parser`、`li-astdump`、`li-tomlkit`）"],
              ["标准库", "`stdlib/`（li 编写；`libs` 为兼容链接）"],
              ["测试与门禁", "`tests/`、`scripts/run_all_tests.sh`、`scripts/selfhost_check.py`"],
            ],
          },
          {
            type: "callout",
            tone: "success",
            title: "优化路线",
            text: "LIR 优化器 v1 已可用（常量折叠/传播、代数与跳转化简、不可达块删除、活跃变量 DCE、vreg 槽收缩；默认 `-O1`，`-O0` 关闭）。优化器 v2 将加入 SSA、内联、循环优化、边界检查消除、寄存器分配与内容哈希检查缓存。",
          },
        ],
      },
      {
        id: "targets",
        number: "05",
        title: "原生后端与目标",
        summary: "今天哪些目标可以原生编译，哪些会在编译期诚实报错。",
        blocks: [
          {
            type: "table",
            headers: ["目标三元组", "对象格式", "状态"],
            rows: [
              ["`x86_64-unknown-linux-gnu`", "ELF64 可执行文件", "完整原生后端：f64、字符串、数组、结构体、环境变量、文件/时间/TCP、最多 64 参数"],
              ["`aarch64-apple-darwin`", "Mach-O 可执行文件", "汇编器、对象写入器、链接器与模拟器验证"],
              ["其余 78 个已登记目标（共 80 个）", "—", "仅登记未实现；编译期报错"],
            ],
          },
          {
            type: "p",
            text: "x86-64 原生后端覆盖 i64/bool/str/f64、字符串方法、数组、结构体、环境变量、文件/时间/TCP 内建，并支持 >6 参数经栈传递（上限 64）。AArch64 后端目前覆盖 i64/bool/str 子集，由 `li emu` 与 `macho_inspect.py` 校验；f64 与聚合类型待补。未支持的构造会给出明确编译期诊断。",
          },
          {
            type: "code",
            title: "构建原生目标",
            code: `# Linux x86-64 ELF64
li build examples/hello.li --target x86_64-unknown-linux-gnu -o hello

# 查看对象文件
li objinfo hello.o

# 查看目标注册表与后端能力
li targets
li caps`,
          },
          {
            type: "callout",
            tone: "info",
            title: "后端契约",
            text: "未支持的特性与目标必须给出清晰的编译期诊断。从源码到可执行文件全程 100% 原生。",
          },
        ],
      },
      {
        id: "bootstrap",
        number: "06",
        title: "自举与恢复",
        summary: "种子编译器、原生 stage1 前端、火种包与 CI 备份。",
        blocks: [
          {
            type: "p",
            text: "自举链从锁定版本的 Rust 种子编译器（stage0）开始，直接把 li 编写的前端编译为原生 x86-64 stage1 ELF（`bootstrap/stage1/li-front.stage1.x86_64`），其 token 流在检查样例上与种子一致。由于 li-front 仍输出 LASM 而不是 ELF，原生 stage2 尚未闭环。每次发行归档火种包，包含源码、原生 stage1、校验和与 git bundle，用于离线恢复。",
          },
          {
            type: "code",
            title: "自举与打包脚本",
            code: `bash scripts/preflight.sh          # 严格工具链与锁文件检查
bash scripts/bootstrap_chain.sh     # 分阶段自举链
python3 scripts/selfhost_check.py   # 原生 stage1 词法差分
bash scripts/make_fire_package.sh   # 生成火种包
bash scripts/backup.sh              # 离线备份包`,
          },
          {
            type: "list",
            items: [
              "`bootstrap/` 保存 stage0 种子索引与恢复说明；`BOOTSTRAP.md` 是操作手册。",
              "`backup.yml` 运行 Backup (Fire Package) 工作流，归档火种包并保留 90 天。",
              "`release.yml` 从 tag 发布版本，生成 SHA256SUMS 与 `install.sh` 使用的安装资产。",
              "`ci.yml` 在每次 push 与 pull request 上运行预检、锁定构建、质量门禁与原生 stage1 检查。",
            ],
          },
          {
            type: "callout",
            tone: "info",
            title: "干净检出规则",
            text: "构建产物与 `build/` 不入库。`scripts/bootstrap_chain.sh` 原生编译 `compiler/li-front/src/main.li`，刷新归档的 stage1 ELF 与 `SHA256SUMS`，再运行 hello token 冒烟，保证干净的 CI 检出与 Backup 工作流可复现。",
          },
        ],
      },
      {
        id: "roadmap",
        number: "07",
        title: "路线图与性能目标",
        summary: "M1 与 M2 已完成，M3 聚焦原生自举与性能。",
        blocks: [
          {
            type: "table",
            headers: ["里程碑", "状态", "重点"],
            rows: [
              ["M1 · 基础", "已完成", "种子编译器、类型/所有权检查、LIR v1、x86-64 ELF64、AArch64 Mach-O"],
              ["M2 · 语言", "已完成", "结构体、数组、枚举、match、impl、&mut 借用、const、li 前端、x86-64 原生运行时"],
              ["M3 · 原生完善", "进行中", "x86-64 后端完成；原生 stage1 已归档；stage2/stage3 自举、SSA + 寄存器分配、缓存、性能门禁待做"],
            ],
          },
          {
            type: "h3",
            text: "硬指标",
          },
          {
            type: "table",
            headers: ["目标", "指标", "状态"],
            rows: [
              ["类型检查速度", "大型项目 ≤ 5 秒（内容哈希缓存命中后更快）", "推进中"],
              ["编译速度", "原生 stage2 自编译 ≤ 5 秒", "推进中"],
              ["运行性能", "统一基准上超过 C -O3 与 Rust 基线", "推进中"],
              ["纯原生链路", "源码直接编译为 ELF64/Mach-O 可执行文件", "已完成"],
            ],
          },
          {
            type: "callout",
            tone: "warn",
            title: "如实标注状态",
            text: "这些是写入 todo.md 并纳入 CI 门禁的发布目标，不是已经完成的结果宣称。只有实测通过后，官网才会把它们标记为绿色。",
          },
        ],
      },
      {
        id: "cli",
        number: "08",
        title: "CLI 参考",
        summary: "li 种子编译器的常用命令。",
        blocks: [
          {
            type: "table",
            headers: ["命令", "用途"],
            rows: [
              ["`li version`", "打印编译器版本与构建信息"],
              ["`li run <file.li>`", "编译并执行的快捷入口（目标：生成临时原生二进制并直接 exec）"],
              ["`li build <file> --target <triple> -o <out>`", "产出原生可执行文件或目标产物"],
              ["`li test [path]`", "编译、链接并运行语言/标准库测试（`--json` 报告）"],
              ["`li audit <path> --policy X`", "审计 unsafe 契约并输出 JSON 报告"],
              ["`li targets`", "列出并校验目标注册表"],
              ["`li caps`", "打印后端能力表"],
              ["`li objinfo <object>`", "查看 ELF64 / Mach-O 的节、符号与重定位"],
              ["`li emu <macho>`", "用内置模拟器运行 AArch64 Mach-O 二进制"],
              ["`li tokens <file.li>`", "输出用于词法差分的规范化 token 流"],
            ],
          },
          {
            type: "code",
            title: "示例会话",
            code: `$ li version
li 0.3.0-dev

$ li build examples/hello.li --target x86_64-unknown-linux-gnu -o hello
✓ ELF64 executable generated

$ ./hello
你好，li 语言！`,
          },
          {
            type: "callout",
            tone: "warn",
            title: "纯原生命令",
            text: "请使用原生 `li build` 目标与 `li test`；编译器只有一条纯原生执行链路。"
          },
        ],
      },
    ],
  },
};
