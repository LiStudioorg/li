//! 确定性测试骨架：同一输入编译两次，输出字节必须一致

use std::process::Command;

#[test]
#[ignore = "M1 批次 0 仅骨架，编译器尚未实现"]
fn 同一输入两次编译输出字节一致() {
    let 根目录 = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
    let 输入 = format!("{根目录}/examples/m1_minimal.li");
    let 输出甲 = std::env::temp_dir().join("li_deterministic_a");
    let 输出乙 = std::env::temp_dir().join("li_deterministic_b");
    for 输出 in [&输出甲, &输出乙] {
        let 编译 = Command::new(env!("CARGO_BIN_EXE_li"))
            .args(["构建", &输入, "-o"])
            .arg(输出)
            .status()
            .expect("无法启动 li 命令");
        assert!(编译.success(), "编译失败");
    }
    let 甲 = std::fs::read(&输出甲).expect("无法读取第一次编译产物");
    let 乙 = std::fs::read(&输出乙).expect("无法读取第二次编译产物");
    assert_eq!(甲, 乙, "同一输入两次编译输出字节不一致");
}
