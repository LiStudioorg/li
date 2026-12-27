#!/usr/bin/env bash
# =====================================================================
# li 语言 M2 全量质量门禁脚本（一键复现全部测试与验收数字）
# 用法：bash scripts/run_all_tests.sh
# 覆盖：Rust 构建与集成测试、li 单元/语言测试（含 TCP 回环）、
#       不安全策略门禁、负例测试、示例差分（VM 与原生 AArch64 模拟器）、
#       AI 数值 Python 差分、Mach-O/ELF 独立检查、x86-64 原生真机执行、端到端进程退出码。
# =====================================================================
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export PATH="$HOME/.cargo/bin:$PATH"
LI="$ROOT/compiler/bootstrap/target/release/li"
LOG="$ROOT/build/test-logs"
mkdir -p "$LOG" build
PASS=0; FAIL=0
ok()   { PASS=$((PASS+1)); echo "  [通过] $1"; }
bad()  { FAIL=$((FAIL+1)); echo "  [失败] $1"; }
check() { # check <描述> <命令...>
  local desc="$1"; shift
  if "$@" >"$LOG/last.out" 2>"$LOG/last.err"; then ok "$desc"; else bad "$desc（详见 $LOG/last.out / last.err）"; fi
}

echo "== 1/12 构建种子编译器（Rust，release）"
check "cargo build --release" bash -c "cd compiler/bootstrap && cargo build --release"
if [ "$("$LI" caps 2>/dev/null | grep -c '^- ')" = "3" ] && "$LI" caps | grep -q "x86_64-unknown-linux-gnu" && "$LI" caps | grep -q "aarch64-apple-darwin" && "$LI" caps | grep -q "bytecode"; then ok "后端能力声明表 li caps：3 个已实现后端（格式/架构/支持能力/最大实参）"; else bad "li caps 能力表输出异常"; fi

echo "== 2/12 Rust 集成测试"
check "cargo test --release（18 项集成测试 + 5 项模块内单元测试）" bash -c "cd compiler/bootstrap && cargo test --release"

echo "== 3/12 启动 TCP 回显服务并设置测试环境"
rm -f build/.tcp_port_all
python3 scripts/tcp_echo_server.py build/.tcp_port_all &
TCP_PID=$!
trap 'kill $TCP_PID 2>/dev/null; wait $TCP_PID 2>/dev/null' EXIT
for _ in $(seq 1 30); do [ -s build/.tcp_port_all ] && break; sleep 0.1; done
export LI_TEST_TCP_PORT="$(cat build/.tcp_port_all 2>/dev/null || echo 0)"
export LI_TEST_ENV_MARKER="li-ok"
echo "    回显端口=$LI_TEST_TCP_PORT"

echo "== 4/12 li test 全量测试（14 个官方库 + tests/lang）"
rm -rf .li-cache
if "$LI" test --json build/test-report.json >"$LOG/li_test.out" 2>"$LOG/li_test.err"; then
  ok "li test 全量通过：$(grep '测试汇总' "$LOG/li_test.out")"
else
  bad "li test 存在失败"; tail -20 "$LOG/li_test.out"
fi

echo "== 5/12 不安全审计与策略门禁"
UNSAFE_LIBS=("libs/sys/fs" "libs/sys/process" "libs/net/tcp")
SAFE_LIBS=("libs/core/base" "libs/core/error" "libs/core/mem" "libs/ai/tensor" "libs/ai/nn" "libs/ai/grad" "libs/io/console" "libs/test/unit" "libs/build/link" "libs/platform/abi" "libs/platform/target")
for d in "${SAFE_LIBS[@]}"; do
  if "$LI" audit "$d" --policy forbid >"$LOG/audit_safe.out" 2>&1; then ok "forbid 策略通过（零 unsafe）：$d"; else bad "forbid 策略失败：$d"; fi
done
for d in "${UNSAFE_LIBS[@]}"; do
  if "$LI" audit "$d" --policy allow >"$LOG/audit_allow.out" 2>&1; then ok "allow 策略通过并出报告：$d（$(head -1 "$LOG/audit_allow.out")）"; else bad "allow 审计失败：$d"; fi
  if "$LI" audit "$d" --policy forbid >"$LOG/audit_forbid.out" 2>&1; then bad "forbid 策略应拒绝：$d"; else ok "forbid 策略正确拒绝：$d"; fi
  if "$LI" audit "$d" --policy warn >"$LOG/audit_warn.out" 2>&1 && grep -q "警告：使用了 unsafe 块" "$LOG/audit_warn.out"; then ok "warn 策略给警告不阻断：$d"; else bad "warn 策略异常：$d"; fi
done
check "负例与安全门禁脚本（37 项）" python3 scripts/run_negative_tests.py
check "官方库元数据校验（audit/unsafe.toml ↔ 源码 ↔ 登记表 ↔ targets.toml 裁剪结构）" python3 scripts/check_libs_meta.py

echo "== 6/12 示例：控制台输出与 AI 数值差分"
if "$LI" run examples/console_demo.li >"$LOG/console.out" 2>"$LOG/console.err" && diff -u <(printf 'true\nfalse\n-42\n2.5\n语言 = li\n阶段 = 1\n==========\n1,2,3\n完整输出校验\n') "$LOG/console.out" >"$LOG/console.diff"; then
  ok "console_demo 输出逐行一致"
else bad "console_demo 输出不一致"; cat "$LOG/console.diff" 2>/dev/null; fi
check "AI 数值差分（Python 参考，26 项）" python3 scripts/diff_ai.py

echo "== 7/12 原生后端（aarch64-apple-darwin）：构建 + Mach-O 校验 + 模拟执行"
for ex in hello fib native_sum native_enum; do
  extra=""
  [ "$ex" = "native_sum" ] && extra="--emit-asm"
  if "$LI" build "examples/$ex.li" --target aarch64-apple-darwin -o "build/$ex.native" $extra >"$LOG/native_$ex.out" 2>&1; then ok "原生构建 $ex：$(tail -1 "$LOG/native_$ex.out")"; else bad "原生构建失败：$ex"; cat "$LOG/native_$ex.out"; fi
  check "macho_inspect 校验 $ex" python3 tools/macho_inspect.py "build/$ex.native"
  "$LI" emu "build/$ex.native" >"$LOG/emu_$ex.out" 2>"$LOG/emu_$ex.err"; rc=$?
  "$LI" run "examples/$ex.li" >"$LOG/vm_$ex.out" 2>"$LOG/vm_$ex.err"; vrc=$?
  if [ $rc -eq 0 ] && [ $vrc -eq 0 ] && diff -q "$LOG/emu_$ex.out" "$LOG/vm_$ex.out" >/dev/null; then
    ok "VM 与原生模拟器输出一致：$ex"
  else bad "VM/原生输出不一致：$ex（emu rc=$rc，vm rc=$vrc）"; fi
done
check "原生对象文件 macho_inspect" python3 tools/macho_inspect.py build/native_sum.o
if "$LI" objinfo build/native_sum.o | grep -q "格式: Mach-O 64 | 架构: aarch64" && "$LI" objinfo build/native_sum.o | grep -q "main::sum_to"; then ok "统一对象层解析 Mach-O 对象（native_sum.o：节/符号/重定位）"; else bad "统一对象层解析 Mach-O 对象失败"; fi
if "$LI" build examples/native_panic.li --target aarch64-apple-darwin -o build/native_panic.native >/dev/null 2>&1; then
  "$LI" emu build/native_panic.native >"$LOG/panic_native.out" 2>"$LOG/panic_native.err"; rc=$?
  if [ $rc -eq 101 ] && grep -q "native panic" "$LOG/panic_native.err" && ! grep -q "native panic" "$LOG/panic_native.out"; then ok "AArch64 原生 panic 退出码 101，信息写 stderr 不污染 stdout"; else bad "原生 panic 行为不符（rc=$rc）"; fi
else bad "原生 panic 示例构建失败"; fi

echo "== 8/12 原生后端（x86_64-unknown-linux-gnu）：构建 + ELF 校验 + 宿主机直接执行"
for ex in hello fib native_sum native_ctrl native_enum; do
  extra=""
  [ "$ex" = "native_sum" ] && extra="--emit-asm"
  if "$LI" build "examples/$ex.li" --target x86_64-unknown-linux-gnu -o "build/$ex.x86" $extra >"$LOG/x86_$ex.out" 2>&1; then ok "x86-64 原生构建 $ex：$(tail -1 "$LOG/x86_$ex.out")"; else bad "x86-64 原生构建失败：$ex"; cat "$LOG/x86_$ex.out"; fi
  check "elf_inspect 校验 ELF64 可执行文件 $ex" python3 tools/elf_inspect.py "build/$ex.x86"
  check "elf_inspect 校验 ELF64 对象文件 $ex.o" python3 tools/elf_inspect.py "build/$ex.o" --object
  "./build/$ex.x86" >"$LOG/x86run_$ex.out" 2>"$LOG/x86run_$ex.err"; rc=$?
  "$LI" run "examples/$ex.li" >"$LOG/x86vm_$ex.out" 2>"$LOG/x86vm_$ex.err"; vrc=$?
  if [ $rc -eq 0 ] && [ $vrc -eq 0 ] && diff -q "$LOG/x86run_$ex.out" "$LOG/x86vm_$ex.out" >/dev/null; then
    ok "VM 与 x86-64 原生执行输出一致：$ex"
  else bad "VM/x86-64 输出不一致：$ex（x86 rc=$rc，vm rc=$vrc）"; fi
done
if "$LI" objinfo build/native_enum.o | grep -q "格式: ELF64 | 架构: x86_64" && "$LI" objinfo build/native_enum.o | grep -q "main::main"; then ok "统一对象层解析 ELF64 对象（native_enum.o：节/符号/重定位）"; else bad "统一对象层解析 ELF64 对象失败"; fi
if "$LI" build tests/e2e/panic_exit.li --target x86_64-unknown-linux-gnu -o build/x86_panic >/dev/null 2>&1; then
  ./build/x86_panic >"$LOG/x86_panic.out" 2>"$LOG/x86_panic.err"; rc=$?
  if [ $rc -eq 101 ] && grep -q "panic 前输出" "$LOG/x86_panic.out" && grep -q "e2e 预期陷阱" "$LOG/x86_panic.err" && ! grep -q "e2e 预期陷阱" "$LOG/x86_panic.out"; then
    ok "x86-64 原生 panic 退出码 101，信息写 stderr 不污染 stdout"
  else bad "x86-64 原生 panic 行为不符（rc=$rc）"; fi
else bad "x86-64 panic 示例构建失败"; fi

echo "== 9/12 端到端：退出码 / panic / 文件系统 / TCP 回显"
"$LI" run tests/e2e/sys_exit.li >"$LOG/e2e_exit.out" 2>&1; rc=$?
[ $rc -eq 7 ] && ok "sys_exit 退出码=7" || bad "sys_exit 退出码=$rc（期望 7）"
"$LI" run tests/e2e/panic_exit.li >"$LOG/e2e_panic.out" 2>"$LOG/e2e_panic.err"; rc=$?
if [ $rc -eq 101 ] && grep -q "panic 前输出" "$LOG/e2e_panic.out" && grep -q "panic: e2e 预期陷阱" "$LOG/e2e_panic.err"; then
  ok "VM panic 退出码=101 且 stderr 带陷阱信息"
else bad "VM panic 行为不符（rc=$rc）"; fi
if "$LI" run tests/e2e/fs_roundtrip.li >"$LOG/e2e_fs.out" 2>&1 && diff -u <(printf 'fs 回读一致\n3\n99\n0\nabc\n\n') "$LOG/e2e_fs.out" >/dev/null; then
  ok "fs_roundtrip 写入/读回/行数/缺省值/追加换行 全部一致"
else bad "fs_roundtrip 输出不符"; cat "$LOG/e2e_fs.out"; fi

if "$LI" run tests/e2e/tcp_echo.li >"$LOG/e2e_tcp.out" 2>"$LOG/e2e_tcp.err" && diff -u <(printf 'true\n7\nping-li\ntrue\n') "$LOG/e2e_tcp.out" >/dev/null; then
  ok "tcp_echo 回显端到端（127.0.0.1:$LI_TEST_TCP_PORT）一致"
else bad "tcp_echo 输出不符"; cat "$LOG/e2e_tcp.out" "$LOG/e2e_tcp.err"; fi

echo "== 10/12 M3 自举前端：词法器（li tokens）与语法分析器（li ast）差分"
check "前端差分 compiler/li-front/corpus + tests/lang + examples 全量一致" python3 scripts/diff_front.py
check "前端自校验：lexer.li / main.li 自词法差分一致" python3 scripts/diff_front.py compiler/li-front/src/lexer.li compiler/li-front/src/main.li
check "语法分析差分 compiler/li-front/corpus + tests/lang + examples 全量一致" python3 scripts/diff_ast.py
check "字节码发射器差分 compiler/li-front/emit_corpus + hello 全量一致（-O0 反汇编口径）" python3 scripts/diff_emit.py
check "发射器可执行闭环 li lasm→li asm→li vm 与种子运行输出/退出码一致" python3 scripts/diff_emit_run.py
check "跨后端差分矩阵（bytecode VM / x86-64 原生 / AArch64 模拟）输出与退出码一致" python3 scripts/diff_backends.py
check "M3.5 基准套件（fib/sort/strings/ai，构建+运行+输出校验）" python3 scripts/bench.py

echo "== 11/12 M3.4 首次自举闭环（种子→stage1→stage2 样例级）"
check "自举 stage1 编译器镜像编译样例 → stage2 执行输出/退出码与种子一致" python3 scripts/selfhost_check.py

echo "== 12/12 全部完成汇总"
echo "通过 $PASS 项，失败 $FAIL 项；li test 报告：build/test-report.json；日志目录：$LOG"
if [ $FAIL -eq 0 ]; then echo "全部质量门禁通过。"; exit 0; else echo "存在失败项。"; exit 1; fi
