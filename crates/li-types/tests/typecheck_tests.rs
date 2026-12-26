//! li-types 集成测试：类型推断、返回规则、调用与内建宏校验。

use li_hir::{HirExprKind, HirStmt, Ty};
use li_parser::parse;
use li_types::type_check;

fn check(source: &str) -> (li_hir::HirProgram, Vec<li_types::TypeError>) {
    let (program, parse_errors) = parse(source, 0);
    assert!(parse_errors.is_empty(), "解析不应失败: {parse_errors:?}");
    type_check(&program)
}

fn check_ok(source: &str) -> li_hir::HirProgram {
    let (hir, errors) = check(source);
    assert!(errors.is_empty(), "不应有类型错误: {errors:?}");
    hir
}

fn check_err(source: &str) -> Vec<li_types::TypeError> {
    let (_, errors) = check(source);
    assert!(!errors.is_empty(), "应报告类型错误");
    errors
}

fn assert_bilingual(errors: &[li_types::TypeError], zh: &str, en: &str) {
    assert!(
        errors.iter().any(|e| e.message_zh.contains(zh)),
        "中文消息应包含 {zh:?}: {errors:?}"
    );
    assert!(
        errors.iter().any(|e| e.message_en.contains(en)),
        "英文消息应包含 {en:?}: {errors:?}"
    );
    assert!(errors.iter().all(|e| e.span.start_line >= 1));
}

#[test]
fn infers_let_type_and_accepts_annotation_and_const() {
    let hir = check_ok(
        "函数 主() -> 整数 {\n    定义 a = 1 + 2 * 3;\n    定义 b: 整数 = a - 1;\n    常量 C: 整数 = b * 2;\n    a + b + C\n}",
    );
    assert_eq!(hir.funcs.len(), 1);
    let func = &hir.funcs[0];
    assert_eq!(func.ret, Ty::I64);
    assert_eq!(func.locals.len(), 3);
    assert_eq!(func.locals[0].ty, Ty::I64);
    assert_eq!(func.locals[1].ty, Ty::I64);
    assert_eq!(func.locals[2].ty, Ty::I64);
    assert!(matches!(func.body.tail.as_deref(), Some(expr) if expr.ty == Ty::I64));
}

#[test]
fn annotation_mismatch_and_void_initializer_are_rejected() {
    let errors = check_err("函数 主() -> 整数 { 定义 x: 布尔 = 1; 0 }");
    assert_bilingual(&errors, "类型标注", "annotated");

    let errors = check_err("函数 f() -> 空 { 返回; }\n函数 主() -> 整数 { 定义 x = f(); 0 }");
    assert_bilingual(&errors, "空类型", "void expression");
}

#[test]
fn undefined_variable_and_duplicate_definition_are_reported() {
    let errors = check_err("函数 主() -> 整数 {\n    定义 x = x + 1;\n    y\n}");
    assert_bilingual(&errors, "未定义变量 'x'", "undefined variable 'x'");
    assert_bilingual(&errors, "未定义变量 'y'", "undefined variable 'y'");

    let errors = check_err("函数 主() -> 整数 { 定义 x = 1; 定义 x = 2; x }");
    assert_bilingual(
        &errors,
        "重复定义变量 'x'",
        "duplicate definition of variable 'x'",
    );

    // 函数参数与函数体顶层共享作用域：重定义参数也应报重复定义。
    let errors = check_err("函数 f(x: 整数) -> 整数 { 定义 x = 1; x }\n函数 主() -> 整数 { 0 }");
    assert_bilingual(
        &errors,
        "重复定义变量 'x'",
        "duplicate definition of variable 'x'",
    );
}

#[test]
fn conditions_and_logical_operators_require_strict_bool() {
    let errors = check_err("函数 主() -> 整数 { 如果 1 { 返回 1; }; 0 }");
    assert_bilingual(
        &errors,
        "如果条件必须是布尔类型",
        "if condition must be bool",
    );

    let errors = check_err("函数 主() -> 整数 { 当 0 { 跳出; }; 0 }");
    assert_bilingual(
        &errors,
        "当循环的条件必须是布尔类型",
        "while loop condition must be bool",
    );

    let errors = check_err("函数 主() -> 整数 { 定义 x = 1 并且 真; 0 }");
    assert_bilingual(&errors, "需要两个布尔操作数", "requires two bool operands");

    let errors = check_err("函数 主() -> 整数 { 定义 x = 非 1; 0 }");
    assert_bilingual(&errors, "需要布尔类型", "requires bool");

    let errors = check_err("函数 主() -> 整数 { 定义 x = -真; 0 }");
    assert_bilingual(
        &errors,
        "一元 '-' 需要整数类型",
        "unary '-' requires an integer",
    );
}

#[test]
fn arithmetic_comparison_and_equality_rules() {
    let hir = check_ok(
        "函数 主() -> 整数 {\n    定义 a = 1 + 2 - 3 * 4 / 2 % 3;\n    定义 b = 1 << 2 & 3 | 4 ^ 1;\n    定义 c = 1 < 2 并且 3 >= 3;\n    定义 d = (1 == 1) == (2 != 3);\n    如果 c { a + b } 否则 { 0 }\n}",
    );
    let func = &hir.funcs[0];
    assert_eq!(func.locals[0].ty, Ty::I64);
    assert_eq!(func.locals[1].ty, Ty::I64);
    assert_eq!(func.locals[2].ty, Ty::Bool);
    assert_eq!(func.locals[3].ty, Ty::Bool);

    let errors = check_err("函数 主() -> 整数 { 定义 x = 1 + 真; 0 }");
    assert_bilingual(
        &errors,
        "需要两个整数操作数",
        "requires two integer operands",
    );

    let errors = check_err("函数 主() -> 整数 { 定义 x = 1 < 真; 0 }");
    assert_bilingual(
        &errors,
        "比较运算符 '<' 需要两个整数",
        "comparison operator '<' requires two integers",
    );

    let errors = check_err("函数 主() -> 整数 { 定义 x = 1 == 真; 0 }");
    assert_bilingual(&errors, "运算符 '=='", "operator '=='");
}

#[test]
fn function_calls_check_unknown_arity_and_argument_types() {
    let errors = check_err("函数 主() -> 整数 { 不存在(1) }");
    assert_bilingual(
        &errors,
        "未定义函数 '不存在'",
        "undefined function '不存在'",
    );

    let source = "函数 加(a: 整数, b: 整数) -> 整数 { a + b }\n函数 主() -> 整数 { 加(1) }";
    let errors = check_err(source);
    assert_bilingual(&errors, "需要 2 个参数", "expects 2 arguments");

    let source = "函数 加(a: 整数, b: 整数) -> 整数 { a + b }\n函数 主() -> 整数 { 加(1, 真) }";
    let errors = check_err(source);
    assert_bilingual(&errors, "第 2 个参数类型不匹配", "argument 2 of function");

    // 前向调用与递归调用都应通过签名预收集工作。
    check_ok(
        "函数 主() -> 整数 { 辅助(3) }\n函数 辅助(n: 整数) -> 整数 { 如果 n <= 0 { 0 } 否则 { 辅助(n - 1) } }",
    );

    // 函数当作变量使用属于未定义变量。
    let errors = check_err("函数 f() -> 整数 { 1 }\n函数 主() -> 整数 { f }");
    assert_bilingual(&errors, "未定义变量 'f'", "undefined variable 'f'");
}

#[test]
fn return_statements_and_body_tail_must_match_declared_type() {
    let errors = check_err("函数 f() -> 整数 { 返回 真; }\n函数 主() -> 整数 { 0 }");
    assert_bilingual(&errors, "返回类型不匹配", "return type mismatch");

    let errors = check_err("函数 f() -> 布尔 { 1 }\n函数 主() -> 整数 { 0 }");
    assert_bilingual(
        &errors,
        "函数 'f' 的返回类型为 '布尔'",
        "body tail expression has type 'integer'",
    );

    let errors = check_err("函数 f() -> 空 { 返回 1; }\n函数 主() -> 整数 { 0 }");
    assert_bilingual(&errors, "返回类型为 空", "returns void");

    let errors = check_err("函数 f() -> 空 { 1 }\n函数 主() -> 整数 { 0 }");
    assert_bilingual(&errors, "函数 'f' 返回类型为 空", "returns void");

    let errors = check_err("函数 f(x: 整数) -> 整数 { 打印!(\"x\"); }\n函数 主() -> 整数 { 0 }");
    assert_bilingual(
        &errors,
        "未返回值的执行路径",
        "fall through without a return value",
    );

    // 发散分支与值分支合并，且所有路径返回时不再要求尾表达式。
    check_ok(
        "函数 f(b: 布尔, x: 整数) -> 整数 {\n    如果 b { 返回 x; } 否则 { x + 1 }\n}\n函数 g(b: 布尔) -> 整数 {\n    如果 b { 返回 1; } 否则 { 返回 2; };\n}\n函数 主() -> 整数 { f(真, 1) + g(假) }",
    );

    // 没有 else 的 if 作为非空函数尾表达式必须报错。
    let errors = check_err("函数 f(b: 布尔) -> 整数 { 如果 b { 1 } }\n函数 主() -> 整数 { 0 }");
    assert!(!errors.is_empty());
}

#[test]
fn main_signature_rules_and_default_return() {
    // 主可省略返回类型；声明为整数时也允许无显式返回（默认 0）。
    check_ok("函数 主() { 打印!(\"hi\"); }");
    check_ok("函数 主() -> 整数 { 打印!(\"hi\"); }");

    let errors = check_err("函数 主() -> 布尔 { 真 }");
    assert_bilingual(
        &errors,
        "主函数只能返回 '整数' 或省略返回类型",
        "main function must return",
    );

    let errors = check_err("函数 主(x: 整数) -> 整数 { x }");
    assert_bilingual(
        &errors,
        "主函数不能带参数",
        "main function cannot take parameters",
    );
}

#[test]
fn loop_control_and_range_rules() {
    let hir = check_ok(
        "函数 主() -> 整数 {\n    对于 i 在 范围(0, 10) {\n        如果 i == 3 { 继续; };\n        如果 i == 5 { 跳出; };\n        打印!(\"{}\", i);\n    };\n    当 假 { 跳出; };\n    0\n}",
    );
    let func = &hir.funcs[0];
    // 循环变量 i 注册为一个局部变量。
    assert_eq!(func.locals.len(), 1);

    let errors = check_err("函数 主() -> 整数 { 跳出; 0 }");
    assert_bilingual(
        &errors,
        "跳出 只能在循环内使用",
        "break can only be used inside a loop",
    );

    let errors = check_err("函数 主() -> 整数 { 继续; 0 }");
    assert_bilingual(
        &errors,
        "继续 只能在循环内使用",
        "continue can only be used inside a loop",
    );

    let errors = check_err("函数 主() -> 整数 { 对于 x 在 5 { }; 0 }");
    assert_bilingual(
        &errors,
        "仅支持 范围(起始, 结束)",
        "only support 范围(start, end)",
    );

    let errors = check_err("函数 主() -> 整数 { 对于 x 在 范围(1) { }; 0 }");
    assert_bilingual(&errors, "需要恰好 2 个参数", "expects exactly 2 arguments");

    let errors = check_err("函数 主() -> 整数 { 对于 x 在 范围(1, 真) { }; 0 }");
    assert_bilingual(
        &errors,
        "结束值必须是整数类型",
        "end of 范围(...) must be an integer",
    );

    let errors = check_err("函数 主() -> 整数 { 范围(1, 2); 0 }");
    assert_bilingual(
        &errors,
        "只能用于 对于 循环",
        "can only be used in a 对于/for loop",
    );
}

#[test]
fn print_and_format_macros_validate_placeholders_and_arguments() {
    let hir = check_ok(
        "函数 主() -> 整数 {\n    打印!(\"你好 {} / {} / {}\\n\", 1, -2, \"文本\");\n    print!(\"plain\");\n    格式!(\"x=1\");\n    0\n}",
    );
    let func = &hir.funcs[0];
    match &func.body.stmts[0] {
        HirStmt::Expr(expr) => match &expr.kind {
            HirExprKind::Print { args, .. } => assert_eq!(args.len(), 3),
            other => panic!("期望 Print 节点，实际 {other:?}"),
        },
        other => panic!("期望表达式语句，实际 {other:?}"),
    }
    check_ok("函数 主() -> 整数 { 格式!(\"x={}\", 1); 0 }");

    let errors = check_err("函数 主() -> 整数 { 打印!(\"{} {}\", 1); 0 }");
    assert_bilingual(&errors, "占位符数量为 2", "2 '{}' placeholders");

    let errors = check_err("函数 主() -> 整数 { 打印!(\"{}\", 1, 2); 0 }");
    assert_bilingual(&errors, "提供了 2 个参数", "arguments were provided");

    let errors = check_err("函数 主() -> 整数 { 打印!(\"{}\", (1, 2)); 0 }");
    assert_bilingual(
        &errors,
        "仅支持整数、浮点、布尔、字符或字符串",
        "support only integers, floats, bools, chars, or strings",
    );
    check_ok("函数 主() -> 整数 { 打印!(\"{}\", 真); 0 }");

    let errors = check_err("函数 主() -> 整数 { 打印!(123); 0 }");
    assert_bilingual(
        &errors,
        "打印! 的第一个参数必须是字符串字面量",
        "first argument of print! must be a string literal",
    );

    let errors = check_err("函数 主() -> 整数 { 打印!(); 0 }");
    assert_bilingual(
        &errors,
        "至少需要一个格式字符串字面量参数",
        "requires at least one format string",
    );

    let errors = check_err("函数 主() -> 整数 { 格式!(\"x\", 真); 0 }");
    assert_bilingual(
        &errors,
        "格式! 的格式占位符数量为 0",
        "format! has 0 '{}' placeholders",
    );

    let errors = check_err("函数 主() -> 整数 { 未知!(1); 0 }");
    assert_bilingual(
        &errors,
        "M1 暂不支持宏 '未知!'",
        "M1 does not yet support macro '未知!'",
    );
}

#[test]
fn assert_macro_requires_bool_condition_and_literal_message() {
    check_ok("函数 主() -> 整数 { 断言!(1 == 1); 断言!(真, \"消息\"); 0 }");

    let errors = check_err("函数 主() -> 整数 { 断言!(); 0 }");
    assert_bilingual(
        &errors,
        "断言! 需要至少一个布尔条件参数",
        "assert! requires at least one bool condition",
    );

    let errors = check_err("函数 主() -> 整数 { 断言!(1); 0 }");
    assert_bilingual(
        &errors,
        "断言! 的条件必须是布尔类型",
        "assert! condition must be bool",
    );

    let errors = check_err("函数 主() -> 整数 { 断言!(真, 1); 0 }");
    assert_bilingual(
        &errors,
        "第二个参数必须是字符串字面量",
        "second argument of assert! must be a string literal",
    );

    let errors = check_err("函数 主() -> 整数 { 断言!(真, \"a\", \"b\"); 0 }");
    assert_bilingual(&errors, "最多接受 2 个参数", "accepts at most 2 arguments");
}

#[test]
fn unsupported_m1_features_have_clear_bilingual_errors() {
    check_ok(
        "函数 主() -> 整数 { 定义 x: 浮点 = 1.5; 定义 s = \"hi\"; 定义 c = 'a'; 定义 r = &x; 0 }",
    );

    let errors = check_err("函数 主() -> 整数 { 定义 x = &1; 0 }");
    assert_bilingual(
        &errors,
        "只能对变量、字段或解引用取引用",
        "can only borrow a variable, field, or dereference",
    );

    let errors = check_err("函数 主() -> 整数 { 定义 x: 列表 = 0; 0 }");
    let _ = &errors;

    let errors = check_err("函数 主() -> 整数 { 定义 x = 分配(8); 0 }");
    assert_bilingual(&errors, "分配库", "allocation library");

    let errors = check_err("函数 主() -> 整数 { 定义 x: 未知类型 = 0; 0 }");
    assert_bilingual(&errors, "未知类型 '未知类型'", "unknown type '未知类型'");
}

#[test]
fn duplicate_functions_and_too_many_params_are_reported() {
    let errors =
        check_err("函数 f() -> 整数 { 1 }\n函数 f() -> 整数 { 2 }\n函数 主() -> 整数 { 0 }");
    assert_bilingual(
        &errors,
        "重复定义函数 'f'",
        "duplicate definition of function 'f'",
    );

    let errors = check_err(
        "函数 f(a: 整数, b: 整数, c: 整数, d: 整数, e: 整数, g: 整数, h: 整数) -> 整数 { a }\n函数 主() -> 整数 { 0 }",
    );
    assert_bilingual(&errors, "最多支持 6 个参数", "at most 6 parameters");

    let errors = check_err("函数 f(a: 整数, a: 整数) -> 整数 { a }\n函数 主() -> 整数 { 0 }");
    assert_bilingual(&errors, "重复定义参数 'a'", "duplicate parameter 'a'");
}

#[test]
fn error_spans_point_at_offending_lines_and_columns() {
    let (_, errors) = check("函数 主() -> 整数 {\n    定义 x = 1;\n    x + 未定义\n}");
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].span.start_line, 3);
    assert_eq!(errors[0].span.start_col, 5);
}

#[test]
fn error_display_includes_location_and_bilingual_messages() {
    let (_, errors) = check("函数 主() -> 整数 {\n    nope + 1\n}");
    assert_eq!(errors.len(), 1);
    let display = format!("{}", errors[0]);
    assert!(display.contains("2:5"), "Display 应包含行列: {display}");
    assert!(display.contains("未定义变量") && display.contains("undefined variable"));
}
