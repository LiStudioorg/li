#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""生成 li 编译器全量目标注册表 targets/<id>.toml（简体中文注释/描述）。
字段必须覆盖 compiler/bootstrap/src/target.rs::REQUIRED_KEYS：
  id arch family pointer_width endian object_format abi tier implemented
  features link.static std_profile packaging signing description
另含 os（供 #[cfg(target_os="...")]）与 [link] 表。
用法：python3 scripts/gen_targets.py   （在 li/ 根目录运行）
"""
import os

OUT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "targets")

T = []  # 每项为 dict

def add(id, arch, family, os_, ptr, endian, objfmt, abi, tier, implemented,
        features, std_profile, packaging, signing, desc, link_static=True):
    T.append(dict(id=id, arch=arch, family=family, os=os_, ptr=ptr,
                  endian=endian, objfmt=objfmt, abi=abi, tier=tier,
                  implemented=implemented, features=features,
                  std_profile=std_profile, packaging=packaging,
                  signing=signing, desc=desc, link_static=link_static))

# ============ M1：已实现后端 ============
add("aarch64-apple-darwin", "aarch64", "cpu", "darwin", 64, "little", "macho",
    "darwin-arm64", "M1", True, ["neon", "fp", "simd", "lp64"], "hosted", "zip",
    "codesign", "Apple Silicon macOS 原生后端：自研 AArch64 汇编器/对象生成器/链接器（M1 已实现）")
add("bytecode", "bytecode", "vm", "bytecode", 64, "little", "libc-image", "li-vm",
    "M1", True, ["vm", "refcount", "verifier", "crc32"], "vm", "libc", "crc32-sections",
    "li 字节码虚拟机（一等后端）：.libc 镜像 + 验证器 + 栈式 VM（M1 已实现）")

# ============ M2：第一批扩展后端 ============
add("x86_64-unknown-linux-gnu", "x86_64", "cpu", "linux", 64, "little", "elf",
    "sysv-lp64", "M2", True, ["sse2", "avx2", "lp64"], "hosted", "tar.gz", "none",
    "x86-64 Linux 原生后端：自研 x86-64 机器码编码器 + ELF64 对象生成 + 自研 ELF 链接器（静态可执行、syscall 直调，M2 已实现）")
add("x86_64-pc-windows-msvc", "x86_64", "cpu", "windows", 64, "little", "coff-pe",
    "win64", "M2", False, ["sse2", "avx2", "llp64"], "hosted", "zip", "authenticode",
    "x86-64 Windows（COFF/PE 原生后端）")
add("aarch64-unknown-linux-gnu", "aarch64", "cpu", "linux", 64, "little", "elf",
    "aapcs64", "M2", False, ["neon", "fp", "simd", "lp64"], "hosted", "tar.gz", "none",
    "AArch64 Linux（ELF 原生后端）")
add("riscv64gc-unknown-linux-gnu", "riscv64", "cpu", "linux", 64, "little", "elf",
    "lp64d", "M2", False, ["rv64gc", "f", "d", "lp64"], "hosted", "tar.gz", "none",
    "RISC-V 64 Linux（GC 扩展）")
add("wasm32-unknown-unknown", "wasm32", "wasm", "unknown", 32, "little", "wasm",
    "wasm32", "M2", False, ["simd128", "bulk-memory"], "core", "wasm", "none",
    "WebAssembly 32 位（浏览器/边缘沙箱）")
add("wasm32-wasi", "wasm32", "wasm", "wasi", 32, "little", "wasm", "wasi-preview1",
    "M2", False, ["simd128", "wasi-preview1"], "wasi", "wasm", "none",
    "WebAssembly WASI 32 位（系统接口预览 1）")
add("wasm64-unknown-unknown", "wasm64", "wasm", "unknown", 64, "little", "wasm",
    "wasm64", "M2", False, ["memory64"], "core", "wasm", "none",
    "WebAssembly 64 位（Memory64，实验）")
add("aarch64-linux-android", "aarch64", "cpu", "android", 64, "little", "elf",
    "android-arm64", "M2", False, ["neon", "fp", "lp64"], "hosted", "apk", "apksigner",
    "Android 端点（arm64-v8a）")
add("x86_64-unknown-freebsd", "x86_64", "cpu", "freebsd", 64, "little", "elf",
    "sysv-lp64", "M2", False, ["sse2", "lp64"], "hosted", "pkg", "none",
    "FreeBSD x86-64")

# ============ M3：桌面/移动/嵌入式主流矩阵 ============
add("x86_64-apple-darwin", "x86_64", "cpu", "darwin", 64, "little", "macho",
    "darwin-x86_64", "M3", False, ["sse2", "avx2", "lp64"], "hosted", "zip", "codesign",
    "Intel macOS 原生后端")
add("aarch64-unknown-linux-musl", "aarch64", "cpu", "linux", 64, "little", "elf",
    "aapcs64-musl", "M3", False, ["neon", "static-musl"], "hosted", "tar.gz", "none",
    "AArch64 静态链接 Linux（musl，嵌入式 Linux 端点）")
add("armv7-unknown-linux-musleabihf", "arm", "cpu", "linux", 32, "little", "elf",
    "aapcs-linux", "M3", False, ["neon", "vfp", "hardfp"], "hosted", "tar.gz", "none",
    "ARMv7 硬浮点静态 Linux（嵌入式 Linux 端点）")
add("armv7-unknown-linux-gnueabihf", "arm", "cpu", "linux", 32, "little", "elf",
    "aapcs-linux", "M3", False, ["neon", "vfp", "hardfp"], "hosted", "tar.gz", "none",
    "ARMv7 硬浮点 Linux")
add("i686-unknown-linux-gnu", "x86", "cpu", "linux", 32, "little", "elf",
    "sysv-ilp32", "M3", False, ["sse2"], "hosted", "tar.gz", "none",
    "x86-32 Linux")
add("loongarch64-unknown-linux-gnu", "loongarch64", "cpu", "linux", 64, "little", "elf",
    "lp64d", "M3", False, ["lsx", "lasx", "lp64"], "hosted", "tar.gz", "none",
    "龙芯 LoongArch64 Linux")
add("mips64el-unknown-linux-gnuabi64", "mips64", "cpu", "linux", 64, "little", "elf",
    "n64", "M3", False, ["mips64r2", "n64"], "hosted", "tar.gz", "none",
    "MIPS64 小端 Linux（n64 ABI）")
add("powerpc64le-unknown-linux-gnu", "powerpc64", "cpu", "linux", 64, "little", "elf",
    "ppc64le", "M3", False, ["vsx", "altivec", "lp64"], "hosted", "tar.gz", "none",
    "PowerPC64 小端 Linux（POWER8+）")
add("s390x-unknown-linux-gnu", "s390x", "cpu", "linux", 64, "big", "elf",
    "s390x-linux", "M3", False, ["z196", "vector", "lp64"], "hosted", "tar.gz", "none",
    "IBM Z s390x Linux（大端）")
add("sparc64-unknown-linux-gnu", "sparc64", "cpu", "linux", 64, "big", "elf",
    "sparc64-linux", "M3", False, ["vis", "lp64"], "hosted", "tar.gz", "none",
    "SPARC64 Linux（大端）")
add("m68k-unknown-linux-gnu", "m68k", "cpu", "linux", 32, "big", "elf",
    "m68k-sysv", "M3", False, ["m68881"], "hosted", "tar.gz", "none",
    "Motorola 68000 Linux（大端）")
add("sh4-unknown-linux-gnu", "sh4", "cpu", "linux", 32, "little", "elf",
    "sh4-linux", "M3", False, ["fpu"], "hosted", "tar.gz", "none",
    "SuperH SH-4 Linux")
add("alpha-unknown-linux-gnu", "alpha", "cpu", "linux", 64, "little", "elf",
    "alpha-linux", "M3", False, ["lp64"], "hosted", "tar.gz", "none",
    "DEC Alpha Linux（历史架构）")
add("hppa-unknown-linux-gnu", "hppa", "cpu", "linux", 32, "big", "elf",
    "hppa-linux", "M3", False, ["pa20"], "hosted", "tar.gz", "none",
    "PA-RISC Linux（大端）")
add("ia64-unknown-linux-gnu", "ia64", "cpu", "linux", 64, "little", "elf",
    "ia64-linux", "M3", False, ["epic", "lp64"], "hosted", "tar.gz", "none",
    "Intel IA-64 Linux（历史架构）")
add("armv7-unknown-linux-androideabi", "arm", "cpu", "android", 32, "little", "elf",
    "android-arm", "M3", False, ["neon", "vfp"], "hosted", "apk", "apksigner",
    "Android 端点（armeabi-v7a）")
add("i686-linux-android", "x86", "cpu", "android", 32, "little", "elf",
    "android-x86", "M3", False, ["sse2"], "hosted", "apk", "apksigner",
    "Android 端点（x86）")
add("x86_64-linux-android", "x86_64", "cpu", "android", 64, "little", "elf",
    "android-x86_64", "M3", False, ["sse2", "ssse3"], "hosted", "apk", "apksigner",
    "Android 端点（x86_64）")
add("aarch64-apple-ios", "aarch64", "cpu", "ios", 64, "little", "macho",
    "ios-arm64", "M3", False, ["neon", "fp"], "hosted", "ipa", "provisioning-profile",
    "iOS 真机端点（arm64）")
add("aarch64-apple-ios-simulator", "aarch64", "cpu", "ios", 64, "little", "macho",
    "ios-sim-arm64", "M3", False, ["neon", "fp"], "hosted", "app", "provisioning-profile",
    "iOS 模拟器端点（Apple Silicon）")
add("x86_64-apple-ios-simulator", "x86_64", "cpu", "ios", 64, "little", "macho",
    "ios-sim-x86_64", "M3", False, ["sse2"], "hosted", "app", "provisioning-profile",
    "iOS 模拟器端点（Intel）")
add("aarch64-apple-ipados", "aarch64", "cpu", "ipados", 64, "little", "macho",
    "ipados-arm64", "M3", False, ["neon", "fp"], "hosted", "ipa", "provisioning-profile",
    "iPadOS 端点（arm64）")
add("aarch64-unknown-linux-ohos", "aarch64", "cpu", "openharmony", 64, "little", "elf",
    "ohos-arm64", "M3", False, ["neon", "lp64"], "hosted", "happ", "huawei-profile",
    "鸿蒙 OpenHarmony / HarmonyOS NEXT 端点（arm64-v8a）")
add("armv7-unknown-linux-ohos", "arm", "cpu", "openharmony", 32, "little", "elf",
    "ohos-arm", "M3", False, ["neon", "vfp"], "hosted", "happ", "huawei-profile",
    "鸿蒙 OpenHarmony 端点（armeabi-v7a）")
add("x86_64-unknown-linux-ohos", "x86_64", "cpu", "openharmony", 64, "little", "elf",
    "ohos-x86_64", "M3", False, ["sse2"], "hosted", "happ", "huawei-profile",
    "鸿蒙 OpenHarmony 端点（x86_64 模拟器）")
add("armv7m-unknown-liteos-m", "arm", "cpu", "liteos-m", 32, "little", "elf",
    "arm-none-eabi", "M3", False, ["thumb2", "no-fpu"], "no_std", "bin", "none",
    "鸿蒙 LiteOS-M 内核（Cortex-M 微控制器，无 std）")
add("aarch64-unknown-liteos-a", "aarch64", "cpu", "liteos-a", 64, "little", "elf",
    "aapcs64", "M3", False, ["fp", "lp64"], "no_std", "bin", "none",
    "鸿蒙 LiteOS-A 内核（应用处理器，无 std）")
add("x86_64-unknown-netbsd", "x86_64", "cpu", "netbsd", 64, "little", "elf",
    "sysv-lp64", "M3", False, ["sse2"], "hosted", "pkg", "none",
    "NetBSD x86-64")
add("x86_64-unknown-openbsd", "x86_64", "cpu", "openbsd", 64, "little", "elf",
    "sysv-lp64", "M3", False, ["sse2"], "hosted", "pkg", "none",
    "OpenBSD x86-64")
add("x86_64-unknown-uefi", "x86_64", "cpu", "uefi", 64, "little", "pe-coff",
    "uefi-msabi", "M3", False, ["sse2"], "uefi", "efi", "secure-boot-sign",
    "UEFI 固件应用（x86-64，无 std）")
add("aarch64-unknown-uefi", "aarch64", "cpu", "uefi", 64, "little", "pe-coff",
    "uefi-aapcs64", "M3", False, ["neon"], "uefi", "efi", "secure-boot-sign",
    "UEFI 固件应用（AArch64，无 std）")
add("armv7m-unknown-freertos", "arm", "cpu", "freertos", 32, "little", "elf",
    "arm-none-eabi", "M3", False, ["thumb2"], "no_std", "hex", "none",
    "FreeRTOS 嵌入式端点（Cortex-M，无 std）")
add("riscv32imac-unknown-freertos", "riscv32", "cpu", "freertos", 32, "little", "elf",
    "ilp32", "M3", False, ["rv32imac"], "no_std", "hex", "none",
    "FreeRTOS 嵌入式端点（RISC-V 32，无 std）")
add("armv7m-unknown-zephyr", "arm", "cpu", "zephyr", 32, "little", "elf",
    "arm-none-eabi", "M3", False, ["thumb2"], "no_std", "bin", "none",
    "Zephyr RTOS 嵌入式端点（Cortex-M，无 std）")
add("riscv32imac-unknown-zephyr", "riscv32", "cpu", "zephyr", 32, "little", "elf",
    "ilp32", "M3", False, ["rv32imac"], "no_std", "bin", "none",
    "Zephyr RTOS 嵌入式端点（RISC-V 32，无 std）")
add("riscv32imac-unknown-none-elf", "riscv32", "cpu", "none", 32, "little", "elf",
    "ilp32", "M3", False, ["rv32imac"], "baremetal", "bin", "none",
    "裸机 RISC-V 32（无 std）")
add("riscv64gc-unknown-none-elf", "riscv64", "cpu", "none", 64, "little", "elf",
    "lp64d", "M3", False, ["rv64gc"], "baremetal", "bin", "none",
    "裸机 RISC-V 64（无 std）")
add("aarch64-unknown-none", "aarch64", "cpu", "none", 64, "little", "elf",
    "aapcs64", "M3", False, ["neon", "fp"], "baremetal", "bin", "none",
    "AArch64 裸机（无 std）")
add("x86_64-unknown-none", "x86_64", "cpu", "none", 64, "little", "elf",
    "sysv-lp64", "M3", False, ["sse2"], "baremetal", "bin", "none",
    "x86-64 裸机/内核（无 std）")
add("aarch64-unknown-none-kernel", "aarch64", "cpu", "kernel", 64, "little", "elf",
    "aapcs64", "M3", False, ["neon", "fp"], "kernel", "raw", "none",
    "AArch64 内核目标（无 std，自定义链接脚本）")
add("x86_64-pc-windows-gnu", "x86_64", "cpu", "windows", 64, "little", "coff-pe",
    "win64", "M3", False, ["sse2", "llp64"], "hosted", "zip", "authenticode",
    "x86-64 Windows（MinGW 工具链布局）")

# ============ M4：实验/遗留/嵌入式小架构 ============
add("riscv32i-unknown-none-elf", "riscv32", "cpu", "none", 32, "little", "elf",
    "ilp32", "M4", False, ["rv32i"], "baremetal", "bin", "none", "RISC-V 32 最小整数指令集（裸机）")
add("powerpc-unknown-linux-gnu", "powerpc", "cpu", "linux", 32, "big", "elf",
    "ppc32", "M4", False, ["altivec"], "hosted", "tar.gz", "none", "PowerPC 32 位大端 Linux")
add("mipsel-unknown-linux-gnu", "mips", "cpu", "linux", 32, "little", "elf",
    "o32", "M4", False, ["mips32r2"], "hosted", "tar.gz", "none", "MIPS32 小端 Linux")
add("arc-unknown-linux-gnu", "arc", "cpu", "linux", 32, "little", "elf",
    "arc-linux", "M4", False, ["arcv2"], "hosted", "tar.gz", "none", "Synopsys ARC Linux")
add("nios2-unknown-linux-gnu", "nios2", "cpu", "linux", 32, "little", "elf",
    "nios2-linux", "M4", False, ["nios2"], "hosted", "tar.gz", "none", "Altera/Intel Nios II Linux")
add("or1k-unknown-linux-gnu", "or1k", "cpu", "linux", 32, "big", "elf",
    "or1k", "M4", False, ["or1200"], "hosted", "tar.gz", "none", "OpenRISC 1000 Linux")
add("xtensa-unknown-linux-gnu", "xtensa", "cpu", "linux", 32, "little", "elf",
    "xtensa", "M4", False, ["windowed-abi"], "hosted", "tar.gz", "none", "Tensilica Xtensa Linux")
add("mcs51-unknown-none", "mcs51", "cpu", "none", 16, "little", "intel-hex",
    "mcs51", "M4", False, ["8051", "no-stack-heap"], "baremetal", "hex", "none",
    "8051 8 位微控制器（裸机，16 位指针）")
add("avr-unknown-none-elf", "avr", "cpu", "none", 16, "little", "elf",
    "avr", "M4", False, ["avr5"], "baremetal", "hex", "none", "AVR 8 位微控制器（裸机，16 位指针）")
add("pic-unknown-none", "pic", "cpu", "none", 16, "little", "intel-hex",
    "pic14", "M4", False, ["pic14", "pic16"], "baremetal", "hex", "none", "PIC 微控制器（裸机，哈佛架构）")

# GPU 目标
add("nvptx64-nvidia-cuda", "nvptx64", "gpu", "none", 64, "little", "cubin-ptx",
    "ptx-isa", "M4", False, ["ptx", "sm_80+", "simt"], "gpu-kernel", "cubin", "nvprune-codesign",
    "NVIDIA GPU（CUDA PTX/CUBIN 代码生成目标）")
add("amdgcn-amd-amdhsa", "amdgcn", "gpu", "none", 64, "little", "amdgpu-hsa",
    "hsa", "M4", False, ["gcn", "wave64"], "gpu-kernel", "hsaco", "none",
    "AMD GPU · GCN 架构（HSA 代码对象）")
add("amdgcn-amd-cdna", "amdgcn", "gpu", "none", 64, "little", "amdgpu-hsa",
    "hsa", "M4", False, ["cdna", "mfma"], "gpu-kernel", "hsaco", "none",
    "AMD GPU · CDNA 计算架构（MI 系列）")
add("amdgcn-amd-rdna", "amdgcn", "gpu", "none", 64, "little", "amdgpu-hsa",
    "hsa", "M4", False, ["rdna", "wave32"], "gpu-kernel", "hsaco", "none",
    "AMD GPU · RDNA 图形架构")
add("spir64-intel-gen-xe-arc", "spir64", "gpu", "none", 64, "little", "spirv",
    "spirv-1.6", "M4", False, ["intel-gen", "xe", "arc", "simd8/16/32"], "gpu-kernel", "spv", "none",
    "Intel GPU（Gen / Xe / Arc）SPIR-V 目标")
add("apple-gpu-metal", "apple-gpu", "gpu", "none", 64, "little", "metallib",
    "metal", "M4", False, ["metal", "simdgroup"], "gpu-kernel", "metallib", "codesign",
    "Apple GPU（Metal 着色语言内核目标）")
add("mali-valhall", "mali", "gpu", "none", 64, "little", "mali-binary",
    "valhall", "M4", False, ["valhall", "midgard"], "gpu-kernel", "bin", "none",
    "Arm Mali GPU（Valhall 架构）")
add("adreno-unknown-none", "adreno", "gpu", "none", 64, "little", "adreno-elf",
    "opencl-adreno", "M4", False, ["a6xx", "a7xx"], "gpu-kernel", "elf", "none",
    "Qualcomm Adreno GPU（OpenCL 内核）")
add("powervr-rogue-none", "powervr", "gpu", "none", 64, "little", "powervr-elf",
    "rogue", "M4", False, ["rogue", "series6-9"], "gpu-kernel", "elf", "none",
    "Imagination PowerVR GPU（Rogue 架构）")

# NPU / DSP / FPGA
add("apple-ane", "apple-ane", "npu", "none", 64, "little", "ane-model",
    "ane", "M4", False, ["neural-engine"], "npu-kernel", "mlmodelc", "codesign",
    "Apple Neural Engine（ANE 神经网络加速器）")
add("hexagon-unknown-none", "hexagon", "dsp", "none", 32, "little", "elf",
    "hexagon", "M4", False, ["hvx", "q6"], "dsp-kernel", "elf", "none",
    "Qualcomm Hexagon DSP/NPU")
add("tpu-unknown-none", "tpu", "npu", "none", 64, "little", "tpu-binary",
    "tpu-v5", "M4", False, ["systolic-array"], "npu-kernel", "bin", "none",
    "Google TPU 张量处理器")
add("ascend-unknown-none", "ascend", "npu", "none", 64, "little", "ascend-kernel",
    "davinci", "M4", False, ["davinci", "cube", "vector"], "npu-kernel", "om", "huawei-profile",
    "华为昇腾 Ascend NPU（达芬奇架构）")
add("cambricon-unknown-none", "cambricon", "npu", "none", 64, "little", "cambricon-binary",
    "mlu", "M4", False, ["mlu", "bangs"], "npu-kernel", "cnbin", "none",
    "寒武纪 Cambricon MLU NPU")
add("rockchip-npu-unknown-none", "rockchip-npu", "npu", "none", 64, "little", "rknn-model",
    "rknpu", "M4", False, ["rknn", "int8"], "npu-kernel", "rknn", "none",
    "瑞芯微 Rockchip NPU（RKNN 模型）")
add("fpga-unknown-none", "fpga", "fpga", "none", 32, "little", "raw-bitstream",
    "hls", "M4", False, ["hls", "soft-core"], "fpga-kernel", "bitstream", "none",
    "通用 FPGA（高层次综合/软核目标，工具链相关）")
add("ti-c6000-unknown-none", "ti-c6000", "dsp", "none", 64, "little", "elf",
    "c6000", "M4", False, ["c66x", "c7x"], "dsp-kernel", "elf", "none",
    "TI C6000 DSP 数字信号处理器")
add("ceva-dsp-unknown-none", "ceva", "dsp", "none", 32, "little", "ceva-elf",
    "ceva-x", "M4", False, ["ceva-xc"], "dsp-kernel", "elf", "none",
    "CEVA DSP 数字信号处理器")
add("synopsys-ev-unknown-none", "synopsys-ev", "dsp", "none", 32, "little", "elf",
    "arc-ev", "M4", False, ["vision-ev"], "dsp-kernel", "elf", "none",
    "Synopsys DesignWare EV 视觉 DSP/NPU")

def esc(s):
    return s.replace("\\", "\\\\").replace('"', '\\"')

def emit():
    os.makedirs(OUT, exist_ok=True)
    for old in os.listdir(OUT):
        if old.endswith(".toml"):
            os.remove(os.path.join(OUT, old))
    for t in T:
        feat = ", ".join('"%s"' % esc(f) for f in t["features"])
        body = f'''# li 目标注册表条目：{t["id"]}
# 由 scripts/gen_targets.py 生成；请勿手工修改（修改脚本后重新生成）。
id = "{t["id"]}"
arch = "{t["arch"]}"
family = "{t["family"]}"
os = "{t["os"]}"
pointer_width = {t["ptr"]}
endian = "{t["endian"]}"
object_format = "{t["objfmt"]}"
abi = "{t["abi"]}"
tier = "{t["tier"]}"
implemented = {"true" if t["implemented"] else "false"}
features = [{feat}]
std_profile = "{t["std_profile"]}"
packaging = "{t["packaging"]}"
signing = "{t["signing"]}"
description = "{esc(t["desc"])}"

[link]
static = {"true" if t["link_static"] else "false"}
'''
        with open(os.path.join(OUT, t["id"] + ".toml"), "w", encoding="utf-8") as f:
            f.write(body)
    print(f"已生成 {len(T)} 个目标描述文件到 {os.path.normpath(OUT)}")

if __name__ == "__main__":
    emit()
