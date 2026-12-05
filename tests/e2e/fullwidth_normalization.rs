//! 全角归一化测试骨架：全角标点须归一化为半角，且幂等

#[test]
#[ignore = "M1 批次 0 仅骨架，归一化尚未实现"]
fn 全角括号归一化为半角() {
    let 归一化 = li_source::normalize_fullwidth("函数 主（）");
    assert_eq!(归一化, "函数 主()", "全角括号未归一化为半角括号");
}

#[test]
#[ignore = "M1 批次 0 仅骨架，归一化尚未实现"]
fn 全角归一化幂等() {
    let 一次 = li_source::normalize_fullwidth("函数 主（）－＞整数｛返回 42｝");
    let 二次 = li_source::normalize_fullwidth(&一次);
    assert_eq!(一次, 二次, "全角归一化不幂等");
}
