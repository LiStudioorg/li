//! li-lir 集成测试：HIR→LIR 降级结构、短路、控制流与内建宏。

use li_hir::HirBinaryOp;
use li_lir::{lower_program, LirBinOp, LirFunc, LirInstr, LirProgram, LirUnOp, Operand};
use li_parser::parse;
use li_types::type_check;

fn lower(source: &str) -> LirProgram {
    let (program, parse_errors) = parse(source, 0);
    assert!(parse_errors.is_empty(), "解析失败: {parse_errors:?}");
    let (hir, type_errors) = type_check(&program);
    assert!(type_errors.is_empty(), "类型检查失败: {type_errors:?}");
    lower_program(&hir).expect("LIR 降级不应失败")
}

fn func<'a>(program: &'a LirProgram, name: &str) -> &'a LirFunc {
    program
        .funcs
        .iter()
        .find(|f| f.name == name)
        .unwrap_or_else(|| panic!("缺少函数 {name}"))
}

fn count_calls(func: &LirFunc, target: &str) -> usize {
    func.instrs
        .iter()
        .filter(|i| matches!(i, LirInstr::Call { func, .. } if func == target))
        .count()
}

#[test]
fn lowers_return_and_let_into_const_copy_return() {
    let program = lower("函数 主() -> 整数 { 定义 x = 1 + 2 * 3; x }");
    assert_eq!(program.funcs.len(), 1);
    let main = func(&program, "主");
    assert!(main.num_vregs > 0);
    // 末尾应把局部变量 %0 返回。
    assert!(matches!(
        main.instrs.last(),
        Some(LirInstr::Return(Some(Operand::Reg(0))))
    ));
    assert!(main.instrs.iter().any(|i| matches!(
        i,
        LirInstr::Bin {
            op: LirBinOp::Mul,
            ..
        } | LirInstr::CheckedBin {
            op: LirBinOp::Mul,
            ..
        }
    )));
    assert!(main.instrs.iter().any(|i| matches!(
        i,
        LirInstr::Bin {
            op: LirBinOp::Add,
            ..
        } | LirInstr::CheckedBin {
            op: LirBinOp::Add,
            ..
        }
    )));
    assert!(main
        .instrs
        .iter()
        .any(|i| matches!(i, LirInstr::Copy { dst: 0, .. })));
}

#[test]
fn unary_ops_and_comparisons_are_lowered() {
    let program =
        lower("函数 主() -> 整数 { 定义 a = -5; 定义 b = 非 真; 如果 1 < 2 { a } 否则 { 0 } }");
    let main = func(&program, "主");
    assert!(main.instrs.iter().any(|i| matches!(
        i,
        LirInstr::Un {
            op: LirUnOp::Neg,
            ..
        }
    )));
    assert!(main.instrs.iter().any(|i| matches!(
        i,
        LirInstr::Un {
            op: LirUnOp::Not,
            ..
        }
    )));
    assert!(main.instrs.iter().any(|i| matches!(
        i,
        LirInstr::Bin {
            op: LirBinOp::Lt,
            ..
        }
    )));
    assert!(main
        .instrs
        .iter()
        .any(|i| matches!(i, LirInstr::Branch { if_true: false, .. })));
}

#[test]
fn print_macro_interns_utf8_strings_and_calls_runtime_helpers() {
    let program =
        lower("函数 主() -> 整数 { 打印!(\"值 {} / {}\\n\", -7, 42); 打印!(\"纯文本\"); 0 }");
    // 相同字符串去重后应包含格式片段与文本。
    assert!(program.strings.iter().any(|s| s == "值 ".as_bytes()));
    assert!(program.strings.iter().any(|s| s == " / ".as_bytes()));
    assert!(program.strings.iter().any(|s| s == "\n".as_bytes()));
    assert!(program.strings.iter().any(|s| s == "纯文本".as_bytes()));

    let main = func(&program, "主");
    // 两个 -7 与 42 各一次整数打印；文本片段调用 write_str。
    assert_eq!(count_calls(main, "__li_print_i64"), 2);
    assert!(count_calls(main, "__li_write_str") >= 4);
    // 负数是 Unary Neg 后传入，不直接嵌入常量。
    assert!(main
        .instrs
        .iter()
        .any(|i| matches!(i, LirInstr::Const { value: 7, .. })));
}

#[test]
fn short_circuit_and_or_generate_branches_and_do_not_emit_bitwise_bin() {
    let program = lower(
        "函数 主() -> 整数 { 定义 a = 真 并且 假; 定义 b = 假 或者 真; 如果 a 或者 b { 1 } 否则 { 0 } }",
    );
    let main = func(&program, "主");
    // 逻辑 and/or 必须展开为分支；LIR Bin 中不应出现用于短路的逻辑算符。
    assert!(!main.instrs.iter().any(|i| matches!(
        i,
        LirInstr::Bin {
            op: LirBinOp::Or | LirBinOp::And,
            ..
        }
    )));
    let branches = main
        .instrs
        .iter()
        .filter(|i| matches!(i, LirInstr::Branch { .. }))
        .count();
    assert!(
        branches >= 3,
        "应有短路与 if 的至少 3 个分支，实际 {branches}"
    );
    let labels: Vec<_> = main
        .instrs
        .iter()
        .filter_map(|i| match i {
            LirInstr::Label(l) => Some(l.as_str()),
            _ => None,
        })
        .collect();
    assert!(labels.iter().any(|l| l.contains("andend")));
    assert!(labels.iter().any(|l| l.contains("orend")));
}

#[test]
fn for_range_lowers_to_condition_increment_and_jump() {
    let program = lower("函数 主() -> 整数 { 对于 i 在 范围(1, 5) { 打印!(\"{}\", i); }; 0 }");
    let main = func(&program, "主");
    let labels: Vec<&str> = main
        .instrs
        .iter()
        .filter_map(|i| match i {
            LirInstr::Label(l) => Some(l.as_str()),
            _ => None,
        })
        .collect();
    assert!(labels.iter().any(|l| l.contains("forcond")));
    assert!(labels.iter().any(|l| l.contains("forcont")));
    assert!(labels.iter().any(|l| l.contains("forend")));
    assert!(main.instrs.iter().any(|i| matches!(
        i,
        LirInstr::Bin {
            op: LirBinOp::Lt,
            ..
        }
    )));
    assert!(main.instrs.iter().any(|i| matches!(
        i,
        LirInstr::Bin {
            op: LirBinOp::Add,
            rhs: Operand::Imm(1),
            ..
        }
    )));
    assert!(main
        .instrs
        .iter()
        .any(|i| matches!(i, LirInstr::Jump(l) if l.contains("forcond"))));
}

#[test]
fn while_break_and_continue_jump_to_expected_labels() {
    let program = lower("函数 主() -> 整数 { 当 真 { 如果 1 == 2 { 继续; }; 跳出; }; 0 }");
    let main = func(&program, "主");
    let labels: Vec<String> = main
        .instrs
        .iter()
        .filter_map(|i| match i {
            LirInstr::Label(l) => Some(l.clone()),
            _ => None,
        })
        .collect();
    let while_label = labels.iter().find(|l| l.contains("while")).unwrap();
    let end_label = labels.iter().find(|l| l.contains("wend")).unwrap();
    assert!(main
        .instrs
        .iter()
        .any(|i| matches!(i, LirInstr::Jump(l) if l == while_label)));
    assert!(main
        .instrs
        .iter()
        .any(|i| matches!(i, LirInstr::Jump(l) if l == end_label)));
    // 条件循环必须有回边跳转。
    assert!(
        main.instrs
            .iter()
            .filter(|i| matches!(i, LirInstr::Jump(_)))
            .count()
            >= 3
    );
}

#[test]
fn assert_macro_branches_on_condition_and_calls_fail_handler() {
    let program = lower("函数 主() -> 整数 { 断言!(1 == 1, \"失败消息\\n\"); 断言!(真); 0 }");
    let main = func(&program, "主");
    assert_eq!(count_calls(main, "__li_assert_fail"), 2);
    assert!(program.strings.iter().any(|s| s == "失败消息\n".as_bytes()));
    // 默认失败消息也应进入字符串表。
    assert!(program
        .strings
        .iter()
        .any(|s| s == "断言失败 (assertion failed)\n".as_bytes()));
    assert!(main
        .instrs
        .iter()
        .any(|i| matches!(i, LirInstr::Branch { if_true: true, .. })));
    let labels: Vec<_> = main
        .instrs
        .iter()
        .filter_map(|i| match i {
            LirInstr::Label(l) => Some(l.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(labels.iter().filter(|l| l.contains("assertok")).count(), 2);
}

#[test]
fn format_macro_static_folding_and_escape_braces() {
    // M2 仅支持无占位静态折叠；`{{`/`}}` 转义为字面大括号。
    let program = lower("函数 主() -> 整数 { 格式!(\"值={{}}\"); 0 }");
    let main = func(&program, "主");
    assert!(program
        .strings
        .iter()
        .any(|bytes| bytes == "值={}".as_bytes()));
    // 作为表达式语句后继续返回结尾的 0。
    assert!(main
        .instrs
        .iter()
        .any(|i| matches!(i, LirInstr::Const { value: 0, .. })));
    assert!(matches!(
        main.instrs.last(),
        Some(LirInstr::Return(Some(Operand::Reg(_))))
    ));
}

#[test]
fn main_without_values_returns_default_zero_and_void_returns_none() {
    let program = lower("函数 p() -> 空 { 打印!(\"x\"); }\n函数 主() { p(); }");
    let p = func(&program, "p");
    assert!(matches!(p.instrs.last(), Some(LirInstr::Return(None))));

    // 省略返回类型的 主 类型为 空，降级为无值返回（代码生成阶段约定返回 0）。
    let program = lower("函数 主() { 打印!(\"hi\"); }");
    let main = func(&program, "主");
    assert!(matches!(main.instrs.last(), Some(LirInstr::Return(None))));
}

#[test]
fn to_text_is_human_readable_and_lists_strings_and_labels() {
    let program = lower("函数 主() -> 整数 { 定义 x = 1 + 2; 打印!(\"a={}\\n\", x); x }");
    let text = program.to_text();
    assert!(text.starts_with("; li LIR v0.1"));
    assert!(text.contains("strings:"));
    assert!(text.contains("fn 主() {"));
    assert!(text.contains("add %"));
    assert!(text.contains("call __li_print_i64"));
    assert!(text.contains("call __li_write_str"));
    assert!(text.contains("return %0"));
}

#[test]
fn lower_preserves_original_logical_operator_in_binary_ast_mapping() {
    // 位运算 & 与 | 走整数 Bin 路径，且映射到 And/Or。
    let program = lower("函数 主() -> 整数 { 定义 x = 6 & 3; 定义 y = 6 | 1; x + y }");
    let main = func(&program, "主");
    assert!(main.instrs.iter().any(|i| matches!(
        i,
        LirInstr::Bin {
            op: LirBinOp::And,
            ..
        }
    )));
    assert!(main.instrs.iter().any(|i| matches!(
        i,
        LirInstr::Bin {
            op: LirBinOp::Or,
            ..
        }
    )));
    let _ = HirBinaryOp::Add;
}

#[test]
fn function_parameters_map_to_first_vregs_and_calls_pass_args_in_order() {
    let program = lower(
        "函数 求和(a: 整数, b: 整数, c: 整数, d: 整数, e: 整数, f: 整数) -> 整数 { a + b + c + d + e + f }\n函数 主() -> 整数 { 求和(1, 2, 3, 4, 5, 6) }",
    );
    let sum = func(&program, "求和");
    assert_eq!(sum.params, vec![0, 1, 2, 3, 4, 5]);
    let main = func(&program, "主");
    let call = main
        .instrs
        .iter()
        .find_map(|i| match i {
            LirInstr::Call { func, args, .. } if func == "求和" => Some(args),
            _ => None,
        })
        .expect("应调用 求和");
    assert_eq!(call.len(), 6);
    assert!(call.iter().all(|a| matches!(a, Operand::Reg(_))));
}
