//! M1 最小可执行程序端到端骨架：编译 examples/m1_minimal.li 后运行，断言退出码为 42

use std::process::Command;

#[test]
#[ignore = "M1 批次 0 仅骨架，编译器尚未实现"]
fn m1_minimal_exit_code_is_42() {
    let 根目录 = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
    let 输出 = std::env::temp_dir().join("li_m1_minimal_exit_code");
    let 编译 = Command::new(env!("CARGO_BIN_EXE_li"))
        .args(["构建", &format!("{根目录}/examples/m1_minimal.li"), "-o"])
        .arg(&输出)
        .status()
        .expect("无法启动 li 命令");
    assert!(编译.success(), "编译 examples/m1_minimal.li 失败");
    let 运行 = Command::new(&输出).status().expect("无法运行编译产物");
    assert_eq!(运行.code(), Some(42), "退出码应为 42");
}
