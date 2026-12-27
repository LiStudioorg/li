export type Lang = "en" | "zh";

export interface TerminalLine {
  prompt?: string;
  text: string;
  kind?: "cmd" | "ok" | "out" | "muted";
}

export interface Feature {
  index: string;
  title: string;
  body: string;
}

export interface Milestone {
  phase: string;
  title: string;
  status: string;
  state: "done" | "active" | "next";
  points: string[];
}

export interface Target {
  value: string;
  label: string;
  status: string;
}

export interface QuickStep {
  title: string;
  body: string;
  code: string;
}

export interface Copy {
  nav: {
    language: string;
    toolchain: string;
    roadmap: string;
    docs: string;
    github: string;
    homeLabel: string;
  };
  hero: {
    badge: string;
    titleTop: string;
    titleAccent: string;
    description: string;
    primary: string;
    secondary: string;
    note: string;
    chips: string[];
    terminal: TerminalLine[];
    statusTitle: string;
    statusItems: string[];
  };
  stats: { value: string; label: string }[];
  pipeline: {
    eyebrow: string;
    title: string;
    description: string;
    steps: { name: string; detail: string }[];
    note: string;
  };
  features: {
    eyebrow: string;
    title: string;
    description: string;
    items: Feature[];
  };
  code: {
    eyebrow: string;
    title: string;
    description: string;
    tabLabels: string[];
    notes: string[];
    runLabel: string;
    outputLabel: string;
  };
  docsTeaser: {
    eyebrow: string;
    title: string;
    description: string;
    cards: { title: string; body: string; href: string; tag: string }[];
    cta: string;
  };
  roadmap: {
    eyebrow: string;
    title: string;
    description: string;
    milestones: Milestone[];
    targetsTitle: string;
    targets: Target[];
    targetNote: string;
  };
  quickstart: {
    eyebrow: string;
    title: string;
    description: string;
    steps: QuickStep[];
    note: string;
    readme: string;
    bootstrap: string;
  };
  footer: {
    tagline: string;
    product: string;
    resources: string;
    community: string;
    docs: string;
    language: string;
    toolchain: string;
    roadmap: string;
    quickstart: string;
    bootstrap: string;
    license: string;
    issues: string;
    rights: string;
  };
}

export const GITHUB_URL = "https://github.com/LiStudioorg/li";
export const DOCS_URL = "/docs/";

export const codeSamples = [
  {
    filename: "hello.li",
    code: `fn main() {
    __println("Hello, li!");
}`,
    output: "Hello, li!",
  },
  {
    filename: "fib.li",
    code: `fn fib(n: i64) -> i64 {
    let mut a: i64 = 0;
    let mut b: i64 = 1;
    let mut i: i64 = 0;
    while i < n {
        let t: i64 = a + b;
        a = b;
        b = t;
        i = i + 1;
    }
    return a;
}

fn main() {
    __println_i64(fib(30));
}`,
    output: "832040",
  },
  {
    filename: "point.li",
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
    output: "7",
  },
];

export const content: Record<Lang, Copy> = {
  en: {
    nav: {
      language: "Language",
      toolchain: "Toolchain",
      roadmap: "Roadmap",
      docs: "Docs",
      github: "GitHub",
      homeLabel: "li home",
    },
    hero: {
      badge: "v0.3.0-dev · Pure-native pipeline",
      titleTop: "A systems language",
      titleAccent: "built from first principles.",
      description:
        "li is a statically typed, compiled systems language with its own lexer, parser, type checker, optimizer, native backends, assembler, object files and linker. No LLVM. No third-party compiler libraries.",
      primary: "Start building",
      secondary: "Read the docs",
      note: "Linux x86-64 · Rust 1.101.0 · MIT OR Apache-2.0",
      chips: ["ELF64", "Mach-O", "Zero LLVM deps"],
      terminal: [
        {
          prompt: "$",
          text: "bash install.sh --from-source",
          kind: "cmd",
        },
        {
          text: "installing li 0.3.0-dev → ~/.local/bin/li",
          kind: "muted",
        },
        {
          prompt: "$",
          text: "li run examples/hello.li",
          kind: "cmd",
        },
        { text: "你好，li 语言！", kind: "out" },
      ],
      statusTitle: "Native pipeline",
      statusItems: ["Frontend", "LIR optimizer", "Native codegen", "Linker"],
    },
    stats: [
      { value: "0", label: "external compiler dependencies" },
      { value: "2", label: "native object formats" },
      { value: "80", label: "registered targets" },
      { value: "1", label: "language, all the way down" },
    ],
    pipeline: {
      eyebrow: "THE PIPELINE",
      title: "One language. Every layer owned.",
      description:
        "From source text to machine code, li keeps the whole compiler in one repository — so every optimization, error message and binary format stays under our control.",
      steps: [
        { name: "Source", detail: ".li modules" },
        { name: "Lexer", detail: "UTF-8 tokens" },
        { name: "Parser", detail: "AST + items" },
        { name: "Sema", detail: "types + ownership" },
        { name: "LIR", detail: "-O1 optimizer" },
        { name: "Codegen", detail: "x86-64 / AArch64" },
        { name: "Linker", detail: "ELF64 / Mach-O" },
      ],
      note: "Pure-native compilation from source to ELF64/Mach-O executable, with in-house codegen, object writers and linkers.",
    },
    features: {
      eyebrow: "WHY LI",
      title: "Small surface. Serious foundations.",
      description:
        "li focuses on a clear systems language with explicit ownership, predictable code generation and a toolchain that can explain every step.",
      items: [
        {
          index: "01",
          title: "Self-contained by design",
          body: "Lexer, parser, type checker, LIR optimizer, assembler, object writers and linkers all live in this repository. No LLVM or MLIR.",
        },
        {
          index: "02",
          title: "Native backends",
          body: "x86-64 ELF64 on Linux and AArch64 Mach-O on Apple silicon, emitted by in-house encoders and linked by an in-house linker.",
        },
        {
          index: "03",
          title: "Ownership, checked",
          body: "Move semantics, borrow checking and explicit unsafe(id, reason, invariant) contracts keep low-level intent visible.",
        },
        {
          index: "04",
          title: "Written in li",
          body: "A frontend written in li at compiler/li-front, with a native stage1 ELF archive and seed-driven lexer differentials. Full native stage2 is next.",
        },
        {
          index: "05",
          title: "Optimized as it grows",
          body: "LIR v1 ships constant folding, algebraic simplification, jump simplification and dead-code elimination. SSA and register allocation are next.",
        },
        {
          index: "06",
          title: "Honest boundaries",
          body: "Unsupported targets and features fail at compile time with clear diagnostics — never a silent fallback or hidden runtime.",
        },
      ],
    },
    code: {
      eyebrow: "THE LANGUAGE",
      title: "Readable, static, direct.",
      description:
        "A compact syntax with familiar systems primitives, explicit mutability and zero-cost abstractions built into the type system.",
      tabLabels: ["Hello", "Fibonacci", "Structs"],
      notes: [
        "The smallest li program: one function, one string, one native executable.",
        "Integer arithmetic, loops and recursion with no runtime overhead hidden behind the syntax.",
        "Structs, &self methods and associated functions with move-by-default semantics.",
      ],
      runLabel: "Run",
      outputLabel: "Output",
    },
    docsTeaser: {
      eyebrow: "DOCUMENTATION",
      title: "Everything you need to build with li.",
      description:
        "The official docs cover installation, the language tour, compiler architecture, native targets, bootstrapping and the performance roadmap.",
      cards: [
        {
          title: "Quick start",
          body: "Install a release, build from source and run your first native binary in minutes.",
          href: "/docs/#quick-start",
          tag: "01 ·指南",
        },
        {
          title: "Language tour",
          body: "Types, ownership, structs, enums, impl blocks and explicit unsafe contracts.",
          href: "/docs/#language",
          tag: "02 · LANGUAGE",
        },
        {
          title: "Toolchain",
          body: "Follow a .li source file through lexer, parser, sema, LIR, codegen and linker.",
          href: "/docs/#toolchain",
          tag: "03 · ARCHITECTURE",
        },
        {
          title: "Native targets",
          body: "ELF64 and Mach-O support, target status and what fails honestly at compile time.",
          href: "/docs/#targets",
          tag: "04 · BACKENDS",
        },
      ],
      cta: "Browse the full documentation",
    },
    roadmap: {
      eyebrow: "ROADMAP",
      title: "The road to a fully native compiler",
      description:
        "li is being built in public, milestone by milestone. Here is what ships today and what is actively in progress.",
      milestones: [
        {
          phase: "M1",
          title: "Seed compiler & first native path",
          status: "Complete",
          state: "done",
          points: [
            "Rust seed compiler, type and ownership checks",
            "LIR optimizer v1 and native x86-64 ELF64 path",
            "AArch64 Mach-O assembler, object writer, linker and emulator",
          ],
        },
        {
          phase: "M2",
          title: "Language surface grows",
          status: "Complete",
          state: "done",
          points: [
            "Structs, arrays, enums, match and impl methods",
            "&mut local exclusive borrows and const items",
            "li frontend, multi-module package mode and native x86-64 runtime",
          ],
        },
        {
          phase: "M3",
          title: "Native completion & self-hosting",
          status: "In progress",
          state: "active",
          points: [
            "x86-64 native coverage complete: scalars, strings, arrays, structs, fs/time/TCP",
            "Native stage1 ELF archived; stage2/stage3 bootstrap pending native ELF emitter",
            "SSA IR, register allocation, content-hash check cache",
            "Performance gates: check ≤ 5s, compile ≤ 5s, beat C -O3 / Rust baselines",
          ],
        },
      ],
      targetsTitle: "Hard targets",
      targets: [
        { value: "≤ 5s", label: "Type-check large projects", status: "In progress" },
        { value: "≤ 5s", label: "Compile native stage2 itself", status: "In progress" },
        { value: "> C -O3", label: "Runtime benchmarks vs Rust", status: "In progress" },
      ],
      targetNote:
        "These are tracked as release gates in todo.md and CI. They are targets in progress, not measured claims.",
    },
    quickstart: {
      eyebrow: "QUICK START",
      title: "From clone to native binary in minutes.",
      description:
        "Requirements: Linux x86-64, Rust toolchain 1.101.0 and Python 3.12 for test scripts. No external compiler dependencies.",
      steps: [
        {
          title: "Install a release",
          body: "The installer fetches the latest fire package from GitHub Releases and installs under ~/.local.",
          code: `curl -fsSL https://raw.githubusercontent.com/LiStudioorg/li/main/install.sh -o install.sh
bash install.sh`,
        },
        {
          title: "Build and run",
          body: "Use li run for the one-step compile-and-execute flow, or li build to keep the native binary.",
          code: `li version
li run examples/hello.li
li build examples/hello.li --target x86_64-unknown-linux-gnu -o hello
./hello`,
        },
        {
          title: "Work from source",
          body: "Clone the repository and use the build script; output lands in compiler/bootstrap/target/release/li.",
          code: `git clone https://github.com/LiStudioorg/li.git
cd li
./build.sh
bash scripts/run_all_tests.sh`,
        },
      ],
      note:
        "li build emits a native ELF64 executable. li run is the convenience shortcut whose target behavior is: compile to a native temporary executable, then exec it directly.",
      readme: "Read the README",
      bootstrap: "Bootstrap & recovery",
    },
    footer: {
      tagline: "A systems language with its whole toolchain built in the open.",
      product: "Product",
      resources: "Resources",
      community: "Community",
      docs: "Documentation",
      language: "Language",
      toolchain: "Toolchain",
      roadmap: "Roadmap",
      quickstart: "Quick start",
      bootstrap: "Bootstrap",
      license: "License",
      issues: "Issues",
      rights: "LiStudioorg · MIT OR Apache-2.0",
    },
  },
  zh: {
    nav: {
      language: "语言",
      toolchain: "工具链",
      roadmap: "路线图",
      docs: "文档",
      github: "GitHub",
      homeLabel: "li 首页",
    },
    hero: {
      badge: "v0.3.0-dev · 纯原生编译链",
      titleTop: "一门从第一性原理",
      titleAccent: "写起的系统语言。",
      description:
        "li 是一门静态类型、编译型系统语言：自研词法/语法分析、类型与所有权检查、优化器、原生后端、汇编器、对象文件与链接器。不依赖 LLVM，也不依赖任何第三方编译器库。",
      primary: "开始构建",
      secondary: "阅读文档",
      note: "Linux x86-64 · Rust 1.101.0 · MIT OR Apache-2.0",
      chips: ["ELF64", "Mach-O", "零 LLVM 依赖"],
      terminal: [
        {
          prompt: "$",
          text: "bash install.sh --from-source",
          kind: "cmd",
        },
        {
          text: "installing li 0.3.0-dev → ~/.local/bin/li",
          kind: "muted",
        },
        {
          prompt: "$",
          text: "li run examples/hello.li",
          kind: "cmd",
        },
        { text: "你好，li 语言！", kind: "out" },
      ],
      statusTitle: "原生编译链",
      statusItems: ["前端", "LIR 优化器", "原生代码生成", "链接器"],
    },
    stats: [
      { value: "0", label: "第三方编译器依赖" },
      { value: "2", label: "原生对象格式" },
      { value: "80", label: "已登记目标" },
      { value: "1", label: "门语言，每一层自研" },
    ],
    pipeline: {
      eyebrow: "编译流水线",
      title: "一门语言，每一层都自己实现。",
      description:
        "从源码文本到机器码，li 把整条编译链放在同一个仓库里：每一次优化、每一条报错、每一种二进制格式都由我们掌控。",
      steps: [
        { name: "源码", detail: ".li 模块" },
        { name: "词法", detail: "UTF-8 token" },
        { name: "语法", detail: "AST + 条目" },
        { name: "语义", detail: "类型 + 所有权" },
        { name: "LIR", detail: "-O1 优化器" },
        { name: "代码生成", detail: "x86-64 / AArch64" },
        { name: "链接器", detail: "ELF64 / Mach-O" },
      ],
      note: "从源码到 ELF64/Mach-O 可执行文件全程原生：自研代码生成、对象写出器与链接器。",
    },
    features: {
      eyebrow: "为什么是 li",
      title: "语法克制，底层扎实。",
      description:
        "li 专注于清晰的系统语言、显式的所有权、可预测的代码生成，以及能解释每一步的自研工具链。",
      items: [
        {
          index: "01",
          title: "全链路自研",
          body: "词法、语法、类型检查、LIR 优化器、汇编器、对象文件写入器与链接器都在本仓库，不依赖 LLVM 或 MLIR。",
        },
        {
          index: "02",
          title: "原生后端",
          body: "Linux x86-64 ELF64 与 Apple silicon AArch64 Mach-O，由自研编码器生成目标文件，再交给自研链接器。",
        },
        {
          index: "03",
          title: "所有权检查",
          body: "移动语义、借用检查，以及显式 unsafe(id, reason, invariant) 契约，让底层意图清晰可见。",
        },
        {
          index: "04",
          title: "用 li 写 li",
          body: "compiler/li-front 是用 li 编写的前端，已归档原生 stage1 ELF 并通过词法差分；完整原生 stage2 是下一步。",
        },
        {
          index: "05",
          title: "持续优化",
          body: "LIR v1 已支持常量折叠、代数化简、跳转简化与死代码消除；下一步是 SSA IR 与寄存器分配。",
        },
        {
          index: "06",
          title: "诚实边界",
          body: "未支持的目标与特性会在编译期给出清晰报错，不做静默回退，也不藏运行时。",
        },
      ],
    },
    code: {
      eyebrow: "语言",
      title: "可读、静态、直接。",
      description:
        "紧凑的语法、熟悉的系统原语、显式可变性，以及内建在类型系统中的零成本抽象。",
      tabLabels: ["Hello", "斐波那契", "结构体"],
      notes: [
        "最小的 li 程序：一个函数、一段字符串、一个原生可执行文件。",
        "整数运算、循环与递归，语法背后没有隐藏的运行时开销。",
        "结构体、&self 方法与关联函数，默认移动语义。",
      ],
      runLabel: "运行",
      outputLabel: "输出",
    },
    docsTeaser: {
      eyebrow: "官方文档",
      title: "用 li 构建所需的一切，都在这里。",
      description:
        "官方文档覆盖安装、语言导览、编译器架构、原生目标、自举恢复与性能路线图。",
      cards: [
        {
          title: "快速开始",
          body: "安装发行版、从源码构建，并在几分钟内运行第一个原生二进制。",
          href: "/docs/#quick-start",
          tag: "01 · 指南",
        },
        {
          title: "语言导览",
          body: "类型、所有权、结构体、枚举、impl 块与显式 unsafe 契约。",
          href: "/docs/#language",
          tag: "02 · 语言",
        },
        {
          title: "工具链",
          body: "跟随一个 .li 源文件经过词法、语法、语义、LIR、代码生成与链接。",
          href: "/docs/#toolchain",
          tag: "03 · 架构",
        },
        {
          title: "原生目标",
          body: "ELF64 与 Mach-O 支持、目标状态，以及编译期诚实报错的边界。",
          href: "/docs/#targets",
          tag: "04 · 后端",
        },
      ],
      cta: "浏览完整文档",
    },
    roadmap: {
      eyebrow: "路线图",
      title: "通往全原生编译器的路线",
      description:
        "li 以里程碑为单位公开构建。下面是今天已经落地的能力，以及正在推进的工作。",
      milestones: [
        {
          phase: "M1",
          title: "种子编译器与首条原生路径",
          status: "已完成",
          state: "done",
          points: [
            "Rust 种子编译器、类型与所有权检查",
            "LIR 优化器 v1 与 x86-64 ELF64 原生路径",
            "AArch64 Mach-O 汇编器、对象写入器、链接器与模拟器",
          ],
        },
        {
          phase: "M2",
          title: "语言能力扩展",
          status: "已完成",
          state: "done",
          points: [
            "结构体、数组、枚举、match 与 impl 方法",
            "&mut 局部独占借用与 const 常量项",
            "li 前端、多模块包模式与 x86-64 原生运行时",
          ],
        },
        {
          phase: "M3",
          title: "原生完善与自举",
          status: "进行中",
          state: "active",
          points: [
            "x86-64 原生覆盖完成：标量、字符串、数组、结构体、文件/时间/TCP",
            "原生 stage1 ELF 已归档；stage2/stage3 待补原生 ELF 发射器",
            "SSA IR、寄存器分配、内容哈希检查缓存",
            "性能门禁：检查 ≤ 5 秒、编译 ≤ 5 秒、运行超过 C -O3 / Rust 基线",
          ],
        },
      ],
      targetsTitle: "硬指标",
      targets: [
        { value: "≤ 5s", label: "大型项目类型检查", status: "推进中" },
        { value: "≤ 5s", label: "原生 stage2 自编译", status: "推进中" },
        { value: "> C -O3", label: "运行基准对比 Rust", status: "推进中" },
      ],
      targetNote:
        "这些指标写入 todo.md 并纳入 CI 门禁跟踪；它们是正在推进的目标，不是已经达成的宣称。",
    },
    quickstart: {
      eyebrow: "快速开始",
      title: "从克隆仓库到原生二进制，只需几分钟。",
      description:
        "环境要求：Linux x86-64、Rust 工具链 1.101.0、Python 3.12（仅测试脚本）。零外部编译器依赖。",
      steps: [
        {
          title: "安装发行版",
          body: "安装脚本从 GitHub Releases 获取最新火种包，并安装到 ~/.local。",
          code: `curl -fsSL https://raw.githubusercontent.com/LiStudioorg/li/main/install.sh -o install.sh
bash install.sh`,
        },
        {
          title: "构建并运行",
          body: "li run 提供一步到位的编译与执行入口；li build 则保留原生二进制。",
          code: `li version
li run examples/hello.li
li build examples/hello.li --target x86_64-unknown-linux-gnu -o hello
./hello`,
        },
        {
          title: "从源码开发",
          body: "克隆仓库后运行构建脚本，产物位于 compiler/bootstrap/target/release/li。",
          code: `git clone https://github.com/LiStudioorg/li.git
cd li
./build.sh
bash scripts/run_all_tests.sh`,
        },
      ],
      note:
        "li build 直接产出原生 ELF64 可执行文件；li run 是便捷入口，目标行为是编译出临时原生可执行文件后直接 exec。",
      readme: "阅读 README",
      bootstrap: "自举与恢复",
    },
    footer: {
      tagline: "一门把整条工具链都公开构建的系统语言。",
      product: "产品",
      resources: "资源",
      community: "社区",
      docs: "文档",
      language: "语言",
      toolchain: "工具链",
      roadmap: "路线图",
      quickstart: "快速开始",
      bootstrap: "自举",
      license: "许可证",
      issues: "Issue",
      rights: "LiStudioorg · MIT OR Apache-2.0",
    },
  },
};
