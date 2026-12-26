//! li-parser 集成测试：覆盖 M1 示例、声明与语句、控制流、运算符优先级、
//! 宏调用、Span、双语错误、错误恢复以及词法/语法错误混合场景。

use li_parser::{parse, BinaryOp, Block, Expr, FuncDecl, Item, ParseError, Program, Stmt};

// ----------------------------------------------------------------------
// 测试辅助
// ----------------------------------------------------------------------

/// 断言源码无任何错误（包括词法错误）并返回 AST。
fn parse_ok(source: &str) -> Program {
    let (program, errors) = parse(source, 0);
    assert!(
        errors.is_empty(),
        "源码应无错误解析，但得到错误: {errors:#?}\n源码:\n{source}"
    );
    program
}

/// 断言源码存在错误并返回 AST 与错误列表。
fn parse_err(source: &str) -> (Program, Vec<ParseError>) {
    let (program, errors) = parse(source, 0);
    assert!(
        !errors.is_empty(),
        "源码应报错，但未返回任何错误:\n{source}"
    );
    (program, errors)
}

/// 取出唯一的函数声明。
fn single_func(program: Program) -> FuncDecl {
    assert_eq!(program.items.len(), 1, "应恰好有一个顶层函数");
    match program.items.into_iter().next().unwrap() {
        Item::Func(func) => func,
        other => panic!("期望函数项，实际为 {other:?}"),
    }
}

/// 解析只包含单个函数的源码并返回函数声明。
fn parse_single_func(source: &str) -> FuncDecl {
    single_func(parse_ok(source))
}

/// 解析函数体内的单个尾表达式。
fn tail_expr(expr_source: &str) -> Expr {
    let source = format!("函数 f() {{ {expr_source} }}");
    let func = parse_single_func(&source);
    assert!(
        func.body.stmts.is_empty(),
        "{} 应只包含尾表达式，但产生了普通语句",
        expr_source
    );
    *func.body.tail.expect("应解析出尾表达式")
}

/// 生成忽略 Span 的 AST 形状字符串，便于断言优先级与结合性。
fn shape(expr: &Expr) -> String {
    match expr {
        Expr::IntLit(v) => v.to_string(),
        Expr::FloatLit(v) => format!("{v:?}"),
        Expr::StringLit(s) => format!("{s:?}"),
        Expr::CharLit(c) => format!("{c:?}"),
        Expr::BoolLit(b) => b.to_string(),
        Expr::Null => "空".to_string(),
        Expr::Ident(name) => name.clone(),
        Expr::Unary { op, expr, .. } => format!("({:?} {})", op, shape(expr)),
        Expr::Binary { op, lhs, rhs, .. } => {
            format!("({:?} {} {})", op, shape(lhs), shape(rhs))
        }
        Expr::Call { callee, args, .. } => format!(
            "call({}, [{}])",
            shape(callee),
            args.iter().map(shape).collect::<Vec<_>>().join(", ")
        ),
        Expr::MacroCall { name, args, .. } => format!(
            "{}({})",
            name,
            args.iter().map(shape).collect::<Vec<_>>().join(", ")
        ),
        Expr::Paren { inner, .. } => format!("paren({})", shape(inner)),
        Expr::Block(block) => format!("block({})", shape_block_tail(block)),
        Expr::If {
            cond, else_branch, ..
        } => format!(
            "if({}, else={})",
            shape(cond),
            else_branch
                .as_ref()
                .map_or_else(|| "none".to_string(), |e| shape(e))
        ),
        Expr::While { cond, .. } => format!("while({})", shape(cond)),
        Expr::For { var, iter, .. } => format!("for({var} in {})", shape(iter)),
        Expr::Return { value, .. } => format!(
            "return({})",
            value
                .as_ref()
                .map_or_else(|| "none".to_string(), |e| shape(e))
        ),
        Expr::Break { value, .. } => format!(
            "break({})",
            value
                .as_ref()
                .map_or_else(|| "none".to_string(), |e| shape(e))
        ),
        Expr::Continue { .. } => "continue".to_string(),
        Expr::Path { segments, .. } => format!("path({})", segments.join("::")),
        Expr::MethodCall {
            receiver,
            method,
            args,
            ..
        } => format!(
            "method({}.{}([{}]))",
            shape(receiver),
            method,
            args.iter().map(shape).collect::<Vec<_>>().join(", ")
        ),
        Expr::Field { base, field, .. } => format!("field({}.{field})", shape(base)),
        Expr::TupleIndex { base, index, .. } => format!("tuple_index({}.{index})", shape(base)),
        Expr::Tuple { elems, .. } => format!(
            "tuple([{}])",
            elems.iter().map(shape).collect::<Vec<_>>().join(", ")
        ),
        Expr::StructLit { name, fields, .. } => format!(
            "struct({name} {{{}}})",
            fields
                .iter()
                .map(|f| format!("{}: {}", f.name, shape(&f.value)))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        Expr::Match {
            scrutinee, arms, ..
        } => format!("match({}, {} arms)", shape(scrutinee), arms.len()),
        other => format!("unsupported({other:?})"),
    }
}

fn shape_block_tail(block: &Block) -> String {
    block
        .tail
        .as_ref()
        .map_or_else(|| "none".to_string(), |e| shape(e))
}

/// 取出二进制表达式的运算符、左右子表达式；非二元表达式直接 panic。
fn as_binary(expr: &Expr) -> (BinaryOp, &Expr, &Expr) {
    match expr {
        Expr::Binary { op, lhs, rhs, .. } => (*op, lhs, rhs),
        other => panic!("期望二元表达式，实际为 {other:?}"),
    }
}

// ----------------------------------------------------------------------
// 一、M1 示例程序
// ----------------------------------------------------------------------

#[test]
fn parse_m1_example_program() {
    let source = "\
函数 主() -> 整数 {
    打印!(\"你好，世界\");
    定义 x = 1 + 2 * 3;
    打印!(\"x = {}\", x);
    返回 0;
}";

    let program = parse_ok(source);

    // 顶层 Program span 覆盖整个源码
    assert_eq!(program.span.start_line, 1);
    assert_eq!(program.span.start_col, 1);
    assert_eq!(program.span.start, 0);
    assert_eq!(program.span.end, source.len() as u32);
    assert_eq!(program.span.end_line, 6);
    assert_eq!(program.span.end_col, 2);

    let func = single_func(program);

    // 函数名、参数、返回类型
    assert_eq!(func.name, "主");
    assert!(func.params.is_empty());
    let ret_type = func.ret_type.as_ref().expect("应有返回类型");
    assert_eq!(ret_type.path, vec!["整数".to_string()]);
    assert_eq!(
        &source[ret_type.span.start as usize..ret_type.span.end as usize],
        "整数"
    );

    // 函数 span 覆盖整个声明
    assert_eq!(func.span.start, 0);
    assert_eq!(func.span.end, source.len() as u32);
    assert_eq!(func.span.start_line, 1);
    assert_eq!(func.span.start_col, 1);
    assert_eq!(func.span.end_line, 6);
    assert_eq!(func.span.end_col, 2);

    // 函数体：4 条普通语句，无尾表达式
    assert_eq!(func.body.stmts.len(), 4);
    assert!(func.body.tail.is_none());

    // 语句 1：打印!("你好，世界");
    match &func.body.stmts[0] {
        Stmt::Expr(Expr::MacroCall { name, args, span }) => {
            assert_eq!(name, "打印");
            assert_eq!(args, &vec![Expr::StringLit("你好，世界".to_string())]);
            assert_eq!(span.start_line, 2);
            assert_eq!(span.start_col, 5);
        }
        other => panic!("第 1 条语句应为宏调用，实际为 {other:?}"),
    }

    // 语句 2：定义 x = 1 + 2 * 3;  -> 优先级必须是 1 + (2 * 3)
    match &func.body.stmts[1] {
        Stmt::Let {
            name,
            ty,
            init,
            span,
            ..
        } => {
            assert_eq!(name, "x");
            assert!(ty.is_none());
            assert_eq!(
                &source[span.start as usize..span.end as usize],
                "定义 x = 1 + 2 * 3;"
            );
            assert_eq!(span.start_line, 3);
            assert_eq!(span.start_col, 5);
            assert_eq!(span.end_line, 3);
            assert_eq!(span.end_col, 22);

            let (op, lhs, rhs) = as_binary(init);
            assert_eq!(op, BinaryOp::Add);
            assert_eq!(lhs, &Expr::IntLit(1));

            match rhs {
                Expr::Binary {
                    op: mul_op,
                    lhs: mul_lhs,
                    rhs: mul_rhs,
                    ..
                } => {
                    assert_eq!(*mul_op, BinaryOp::Mul);
                    assert_eq!(**mul_lhs, Expr::IntLit(2));
                    assert_eq!(**mul_rhs, Expr::IntLit(3));
                }
                other => panic!("1 + 2 * 3 的右操作数应为乘法，实际为 {other:?}"),
            }
        }
        other => panic!("第 2 条语句应为定义，实际为 {other:?}"),
    }

    // 语句 3：打印!("x = {}", x);
    match &func.body.stmts[2] {
        Stmt::Expr(Expr::MacroCall { name, args, .. }) => {
            assert_eq!(name, "打印");
            assert_eq!(
                args,
                &vec![
                    Expr::StringLit("x = {}".to_string()),
                    Expr::Ident("x".to_string())
                ]
            );
        }
        other => panic!("第 3 条语句应为宏调用，实际为 {other:?}"),
    }

    // 语句 4：返回 0;（作为带分号的表达式语句）
    match &func.body.stmts[3] {
        Stmt::Expr(Expr::Return { value, .. }) => {
            assert_eq!(value.as_deref(), Some(&Expr::IntLit(0)));
        }
        other => panic!("第 4 条语句应为返回表达式，实际为 {other:?}"),
    }
}

#[test]
fn parse_bilingual_mixed_keywords() {
    let source = "func 主() -> 整数 { let x = 1; return x; }";
    let func = parse_single_func(source);

    assert_eq!(func.name, "主");
    assert_eq!(func.ret_type.as_ref().unwrap().path, vec!["整数"]);
    assert_eq!(func.body.stmts.len(), 2);
    assert!(func.body.tail.is_none());

    match &func.body.stmts[0] {
        Stmt::Let { name, init, .. } => {
            assert_eq!(name, "x");
            assert_eq!(*init, Expr::IntLit(1));
        }
        other => panic!("第 1 条语句应为 let，实际为 {other:?}"),
    }
    match &func.body.stmts[1] {
        Stmt::Expr(Expr::Return { value, .. }) => {
            assert_eq!(value.as_deref(), Some(&Expr::Ident("x".to_string())));
        }
        other => panic!("第 2 条语句应为 return，实际为 {other:?}"),
    }
}

// ----------------------------------------------------------------------
// 二、块、尾表达式与分号规则
// ----------------------------------------------------------------------

#[test]
fn tail_expression_without_semicolon_becomes_block_value() {
    let func = parse_single_func("函数 f() -> 整数 { 定义 a = 1; a + 2 }");

    assert_eq!(func.ret_type.as_ref().unwrap().path, vec!["整数"]);
    assert_eq!(func.body.stmts.len(), 1);
    assert!(matches!(func.body.stmts[0], Stmt::Let { .. }));

    let tail = func.body.tail.as_ref().expect("应有尾表达式");
    assert_eq!(shape(tail), "(Add a 2)");
}

#[test]
fn block_with_trailing_semicolon_has_no_tail() {
    // 尾表达式带分号后成为普通语句，块值为空（tail=None）
    let func = parse_single_func("函数 f() -> 空 { 定义 a = 1; }");
    assert_eq!(func.ret_type.as_ref().unwrap().path, vec!["空"]);
    assert_eq!(func.body.stmts.len(), 1);
    assert!(func.body.tail.is_none());

    // 显式带分号的表达式也属于普通语句
    let func = parse_single_func("函数 f() -> 空 { a + 2; }");
    assert_eq!(func.body.stmts.len(), 1);
    assert!(func.body.tail.is_none());
    match &func.body.stmts[0] {
        Stmt::Expr(expr) => assert_eq!(shape(expr), "(Add a 2)"),
        other => panic!("应为表达式语句，实际为 {other:?}"),
    }

    // 空块 tail=None
    let func = parse_single_func("函数 f() -> 空 { }");
    assert!(func.body.stmts.is_empty());
    assert!(func.body.tail.is_none());
}

#[test]
fn function_without_return_type_has_no_ret_type() {
    let func = parse_single_func("函数 f() { 定义 a = 1; }");
    assert!(func.ret_type.is_none());
    assert_eq!(func.body.stmts.len(), 1);
    assert!(func.body.tail.is_none());
}

#[test]
fn missing_semicolon_reports_error() {
    // 定义语句缺分号
    let (program, errors) = parse_err("函数 f() { 定义 a = 1 }");
    assert_eq!(errors.len(), 1);
    assert!(
        errors[0].message_zh.contains("期望 ';'"),
        "中文错误应指出期望 ';': {}",
        errors[0].message_zh
    );
    assert!(
        errors[0].message_en.contains("expected ';'"),
        "英文错误应指出期望 ';': {}",
        errors[0].message_en
    );
    assert_eq!(errors[0].span.start_line, 1);

    // 虽然缺分号，函数与定义语句仍尽量保留在 AST 中
    let func = single_func(program);
    assert_eq!(func.body.stmts.len(), 1);

    // 表达式语句缺分号：下一条语句仍应被解析
    let (program, errors) = parse_err("函数 f() { 1 + 2 返回 3; }");
    assert_eq!(errors.len(), 1);
    assert!(errors[0].message_zh.contains("期望 ';'"));
    let func = single_func(program);
    assert_eq!(func.body.stmts.len(), 2);
    match &func.body.stmts[1] {
        Stmt::Expr(Expr::Return { value, .. }) => {
            assert_eq!(value.as_deref(), Some(&Expr::IntLit(3)));
        }
        other => panic!("第二条语句应为返回表达式，实际为 {other:?}"),
    }

    // 两个宏调用之间缺分号
    let (_, errors) = parse_err("函数 f() { 打印!(\"a\") 打印!(\"b\"); }");
    assert_eq!(errors.len(), 1);
    assert!(errors[0].message_zh.contains("期望 ';'"));
}

#[test]
fn control_flow_expression_as_statement_requires_semicolon() {
    // 单独位于块末尾时，控制流表达式可不带分号而作为尾表达式
    let func = parse_single_func("函数 f() { 如果 真 { 1 } }");
    assert!(func.body.stmts.is_empty());
    assert!(func.body.tail.is_some());

    // 后面还有语句时必须用分号
    let (_, errors) = parse_err("函数 f() { 如果 真 { 1 } 返回 2; }");
    assert_eq!(errors.len(), 1);
    assert!(errors[0].message_zh.contains("期望 ';'"));

    let func = parse_single_func("函数 f() { 如果 真 { 1 }; 返回 2; }");
    assert_eq!(func.body.stmts.len(), 2);
    assert!(func.body.tail.is_none());
}

// ----------------------------------------------------------------------
// 三、字面量、定义与常量
// ----------------------------------------------------------------------

#[test]
fn parse_literal_expressions() {
    let func = parse_single_func(
        "函数 f() {\n\
         1;\n\
         1.5;\n\
         \"你好\";\n\
         'x';\n\
         真;\n\
         假;\n\
         true;\n\
         false;\n\
         空;\n\
         null;\n\
         42\n\
         }",
    );

    assert_eq!(func.body.stmts.len(), 10);
    let expected = [
        Expr::IntLit(1),
        Expr::FloatLit(1.5),
        Expr::StringLit("你好".to_string()),
        Expr::CharLit('x'),
        Expr::BoolLit(true),
        Expr::BoolLit(false),
        Expr::BoolLit(true),
        Expr::BoolLit(false),
        Expr::Null,
        Expr::Null,
    ];
    for (index, want) in expected.iter().enumerate() {
        match &func.body.stmts[index] {
            Stmt::Expr(expr) => assert_eq!(expr, want),
            other => panic!("第 {index} 条语句应为字面量表达式，实际为 {other:?}"),
        }
    }
    assert_eq!(
        func.body.tail.as_deref(),
        Some(&Expr::IntLit(42)),
        "末尾 42 应为尾表达式"
    );
}

#[test]
fn let_with_optional_type_and_const_require_type() {
    let func = parse_single_func(
        "函数 f() {\n\
         定义 x: 整数 = 1;\n\
         常量 Y: 整数 = 2;\n\
         定义 z = 3;\n\
         常量 N: 空 = 空;\n\
         定义 p: 核心::整数 = x;\n\
         }",
    );

    assert_eq!(func.body.stmts.len(), 5);

    match &func.body.stmts[0] {
        Stmt::Let { name, ty, init, .. } => {
            assert_eq!(name, "x");
            let ty = ty.as_ref().expect("应带类型标注");
            assert_eq!(ty.path, vec!["整数"]);
            assert_eq!(*init, Expr::IntLit(1));
        }
        other => panic!("应为定义语句，实际为 {other:?}"),
    }

    match &func.body.stmts[1] {
        Stmt::Const { name, ty, init, .. } => {
            assert_eq!(name, "Y");
            assert_eq!(ty.path, vec!["整数"]);
            assert_eq!(*init, Expr::IntLit(2));
        }
        other => panic!("应为常量语句，实际为 {other:?}"),
    }

    match &func.body.stmts[2] {
        Stmt::Let { name, ty, .. } => {
            assert_eq!(name, "z");
            assert!(ty.is_none());
        }
        other => panic!("应为定义语句，实际为 {other:?}"),
    }

    // 类型位置上的 `空`/`null` 关键字应被识别为类型名“空”
    match &func.body.stmts[3] {
        Stmt::Const { name, ty, init, .. } => {
            assert_eq!(name, "N");
            assert_eq!(ty.path, vec!["空"]);
            assert_eq!(*init, Expr::Null);
        }
        other => panic!("应为常量语句，实际为 {other:?}"),
    }

    // 类型路径支持 `::`
    match &func.body.stmts[4] {
        Stmt::Let { ty: Some(ty), .. } => {
            assert_eq!(ty.path, vec!["核心", "整数"]);
        }
        other => panic!("应为带路径类型的定义语句，实际为 {other:?}"),
    }
}

#[test]
fn const_without_type_annotation_is_rejected_and_recovers() {
    let (program, errors) = parse_err(
        "函数 f() {\n\
         常量 Y = 2;\n\
         定义 x = 1;\n\
         }",
    );

    assert_eq!(errors.len(), 1, "应只报告常量缺少类型标注: {errors:?}");
    assert!(
        errors[0].message_zh.contains("常量声明必须带类型标注"),
        "{}",
        errors[0].message_zh
    );
    assert!(
        errors[0].message_en.contains("type annotation"),
        "{}",
        errors[0].message_en
    );

    // 错误恢复后，后面的定义语句仍应被解析
    let func = single_func(program);
    assert_eq!(func.body.stmts.len(), 1);
    assert!(matches!(
        &func.body.stmts[0],
        Stmt::Let { name, .. } if name == "x"
    ));
}

// ----------------------------------------------------------------------
// 四、控制流表达式
// ----------------------------------------------------------------------

#[test]
fn if_else_and_else_if_chain() {
    let source = "\
函数 分类(x: 整数) -> 整数 {
    如果 x > 0 {
        1
    } 否则 如果 x == 0 {
        0
    } 否则 {
        -1
    }
}";
    let func = parse_single_func(source);

    assert_eq!(func.params.len(), 1);
    assert_eq!(func.params[0].name, "x");
    assert_eq!(func.params[0].ty.path, vec!["整数"]);

    // 整个 如果 链是函数体的尾表达式
    assert!(func.body.stmts.is_empty());
    let tail = func.body.tail.as_ref().expect("应有尾表达式");

    let Expr::If {
        cond,
        then_block,
        else_branch,
        span,
    } = &**tail
    else {
        panic!("尾表达式应为 If，实际为 {tail:?}");
    };
    assert_eq!(shape(cond), "(Gt x 0)");
    assert_eq!(shape_block_tail(then_block), "1");
    assert_eq!(span.start_line, 2);
    assert_eq!(span.start_col, 5);
    assert_eq!(span.end_line, 8);
    assert_eq!(span.end_col, 6);

    // 否则 如果
    let else_if = else_branch.as_ref().expect("应有否则分支");
    let Expr::If {
        cond: cond2,
        then_block: then2,
        else_branch: else2,
        ..
    } = &**else_if
    else {
        panic!("否则分支应为嵌套 If，实际为 {else_if:?}");
    };
    assert_eq!(shape(cond2), "(Eq x 0)");
    assert_eq!(shape_block_tail(then2), "0");

    // 最后的 否则 块
    let else_block = else2.as_ref().expect("应有最终否则块");
    let Expr::Block(block) = &**else_block else {
        panic!("最终否则分支应为块表达式，实际为 {else_block:?}");
    };
    assert!(block.stmts.is_empty());
    assert_eq!(shape_block_tail(block), "(Neg 1)");
}

#[test]
fn if_else_without_else_and_without_parentheses_condition() {
    // 条件不要求括号；无 否则 分支时 else_branch 为 None
    let func = parse_single_func("函数 f(a: 布尔) { 如果 a { 打印!(\"是\"); }; }");
    assert_eq!(func.body.stmts.len(), 1);
    match &func.body.stmts[0] {
        Stmt::Expr(Expr::If {
            cond,
            then_block,
            else_branch,
            ..
        }) => {
            assert_eq!(**cond, Expr::Ident("a".to_string()));
            assert!(else_branch.is_none());
            assert_eq!(then_block.stmts.len(), 1);
            assert!(then_block.tail.is_none());
        }
        other => panic!("应为 If 语句，实际为 {other:?}"),
    }

    // 如果 作为定义初始化表达式（“一切皆表达式”）
    let func = parse_single_func("函数 f() { 定义 x = 如果 真 { 1 } 否则 { 2 }; }");
    match &func.body.stmts[0] {
        Stmt::Let { init, .. } => {
            assert_eq!(shape(init), "if(true, else=block(2))");
        }
        other => panic!("应为定义语句，实际为 {other:?}"),
    }
}

#[test]
fn nested_blocks_and_nested_if() {
    let source = "\
函数 g(a: 布尔) {
    如果 a {
        如果 真 {
            打印!(\"嵌套\");
        };
    } 否则 {
        打印!(\"否\");
    };
}";
    let func = parse_single_func(source);
    assert_eq!(func.body.stmts.len(), 1);
    assert!(func.body.tail.is_none());

    match &func.body.stmts[0] {
        Stmt::Expr(Expr::If {
            then_block,
            else_branch,
            ..
        }) => {
            assert_eq!(then_block.stmts.len(), 1);
            assert!(then_block.tail.is_none());
            match &then_block.stmts[0] {
                Stmt::Expr(Expr::If {
                    then_block: inner_then,
                    else_branch: inner_else,
                    ..
                }) => {
                    assert!(inner_else.is_none());
                    assert_eq!(inner_then.stmts.len(), 1);
                    assert!(matches!(
                        &inner_then.stmts[0],
                        Stmt::Expr(Expr::MacroCall { name, .. }) if name == "打印"
                    ));
                }
                other => panic!("外层分支块内应为嵌套 If，实际为 {other:?}"),
            }

            let else_block = else_branch.as_ref().expect("应有否则块");
            match &**else_block {
                Expr::Block(block) => {
                    assert_eq!(block.stmts.len(), 1);
                    assert!(matches!(
                        &block.stmts[0],
                        Stmt::Expr(Expr::MacroCall { name, .. }) if name == "打印"
                    ));
                }
                other => panic!("应解析为块表达式，实际为 {other:?}"),
            }
        }
        other => panic!("应为 If 语句，实际为 {other:?}"),
    }
}

#[test]
fn while_loop_and_break_continue_forms() {
    let source = "\
函数 loops(x: 整数) {
    当 x < 10 {
        继续;
    };
    对于 i 在 范围(0, 10) {
        如果 i == 5 {
            跳出 42;
        };
        跳出;
        继续;
    };
}";
    let func = parse_single_func(source);
    assert_eq!(func.body.stmts.len(), 2);
    assert!(func.body.tail.is_none());

    // 当 x < 10 { 继续; };
    match &func.body.stmts[0] {
        Stmt::Expr(Expr::While { cond, body, .. }) => {
            assert_eq!(shape(cond), "(Lt x 10)");
            assert_eq!(body.stmts.len(), 1);
            assert!(body.tail.is_none());
            assert!(matches!(&body.stmts[0], Stmt::Expr(Expr::Continue { .. })));
        }
        other => panic!("第 1 条语句应为 While，实际为 {other:?}"),
    }

    // 对于 i 在 范围(0, 10) { ... };
    match &func.body.stmts[1] {
        Stmt::Expr(Expr::For {
            var, iter, body, ..
        }) => {
            assert_eq!(var, "i");
            assert_eq!(shape(iter), "call(范围, [0, 10])");
            assert_eq!(body.stmts.len(), 3);
            assert!(body.tail.is_none());

            // 如果 i == 5 { 跳出 42; };
            match &body.stmts[0] {
                Stmt::Expr(Expr::If { then_block, .. }) => {
                    assert_eq!(then_block.stmts.len(), 1);
                    match &then_block.stmts[0] {
                        Stmt::Expr(Expr::Break { value, .. }) => {
                            assert_eq!(value.as_deref(), Some(&Expr::IntLit(42)));
                        }
                        other => panic!("内层应为跳出 42，实际为 {other:?}"),
                    }
                }
                other => panic!("循环体内第 1 条语句应为 If，实际为 {other:?}"),
            }

            // 跳出;
            match &body.stmts[1] {
                Stmt::Expr(Expr::Break { value, .. }) => assert!(value.is_none()),
                other => panic!("循环体内第 2 条语句应为不带值跳出，实际为 {other:?}"),
            }

            // 继续;
            assert!(matches!(&body.stmts[2], Stmt::Expr(Expr::Continue { .. })));
        }
        other => panic!("第 2 条语句应为 For，实际为 {other:?}"),
    }
}

#[test]
fn loop_and_return_as_tail_expressions() {
    // 当循环作为函数体尾表达式（不带分号）
    let func = parse_single_func("函数 f() -> 空 { 当 真 { 跳出; } }");
    let tail = func.body.tail.as_ref().expect("应有尾表达式");
    assert_eq!(shape(tail), "while(true)");

    // 返回不带表达式作为尾表达式
    let func = parse_single_func("函数 f() -> 空 { 返回 }");
    let tail = func.body.tail.as_ref().expect("应有尾表达式");
    assert_eq!(shape(tail), "return(none)");

    // 跳出带值作为尾表达式
    let func = parse_single_func("函数 f() -> 整数 { 跳出 42 }");
    let tail = func.body.tail.as_ref().expect("应有尾表达式");
    assert_eq!(shape(tail), "break(42)");
}

// ----------------------------------------------------------------------
// 五、运算符优先级与结合性
// ----------------------------------------------------------------------

#[test]
fn unary_and_binary_precedence_matches_spec() {
    assert_eq!(shape(&tail_expr("非 a 并且 b")), "(And (Not a) b)");
    assert_eq!(shape(&tail_expr("not a and b")), "(And (Not a) b)");
    assert_eq!(shape(&tail_expr("-x + y * z")), "(Add (Neg x) (Mul y z))");
    assert_eq!(shape(&tail_expr("a << b + 1")), "(Shl a (Add b 1))");
    assert_eq!(shape(&tail_expr("a - b - c")), "(Sub (Sub a b) c)");
    assert_eq!(shape(&tail_expr("a / b * c")), "(Mul (Div a b) c)");
    assert_eq!(shape(&tail_expr("a or b and c")), "(Or a (And b c))");
    assert_eq!(
        shape(&tail_expr("a | b ^ c & d")),
        "(BitOr a (BitXor b (BitAnd c d)))"
    );
    assert_eq!(
        shape(&tail_expr("a +% b +| c -% d -| e")),
        "(SubPipe (SubPercent (AddPipe (AddPercent a b) c) d) e)"
    );
    assert_eq!(
        shape(&tail_expr("a *% b *| c % d / e")),
        "(Div (Rem (MulPipe (MulPercent a b) c) d) e)"
    );
}

#[test]
fn unary_operators_and_parentheses() {
    assert_eq!(shape(&tail_expr("-a")), "(Neg a)");
    assert_eq!(shape(&tail_expr("非 a")), "(Not a)");
    assert_eq!(shape(&tail_expr("not a")), "(Not a)");
    assert_eq!(shape(&tail_expr("&a")), "(Ref a)");
    assert_eq!(shape(&tail_expr("*a")), "(Deref a)");
    assert_eq!(shape(&tail_expr("非 非 a")), "(Not (Not a))");
    assert_eq!(shape(&tail_expr("**p")), "(Deref (Deref p))");
    assert_eq!(shape(&tail_expr("&x + *p")), "(Add (Ref x) (Deref p))");
    assert_eq!(shape(&tail_expr("-x * y")), "(Mul (Neg x) y)");
    assert_eq!(shape(&tail_expr("(a + b) * c")), "(Mul paren((Add a b)) c)");
    assert_eq!(shape(&tail_expr("(a)")), "paren(a)");
    // 前缀引用与二元按位与使用同一个 & Token
    assert_eq!(shape(&tail_expr("&a & b")), "(BitAnd (Ref a) b)");
    assert_eq!(shape(&tail_expr("a & &b")), "(BitAnd a (Ref b))");
    // 前缀解引用与乘号使用同一个 * Token
    assert_eq!(shape(&tail_expr("*p * q")), "(Mul (Deref p) q)");
}

#[test]
fn all_binary_operators_map_to_expected_variants() {
    let cases = [
        ("a 或者 b", "Or"),
        ("a or b", "Or"),
        ("a 并且 b", "And"),
        ("a and b", "And"),
        ("a == b", "Eq"),
        ("a != b", "Ne"),
        ("a < b", "Lt"),
        ("a > b", "Gt"),
        ("a <= b", "Le"),
        ("a >= b", "Ge"),
        ("a | b", "BitOr"),
        ("a ^ b", "BitXor"),
        ("a & b", "BitAnd"),
        ("a << b", "Shl"),
        ("a >> b", "Shr"),
        ("a <<% b", "ShlPercent"),
        ("a + b", "Add"),
        ("a - b", "Sub"),
        ("a +% b", "AddPercent"),
        ("a +| b", "AddPipe"),
        ("a -% b", "SubPercent"),
        ("a -| b", "SubPipe"),
        ("a * b", "Mul"),
        ("a / b", "Div"),
        ("a % b", "Rem"),
        ("a *% b", "MulPercent"),
        ("a *| b", "MulPipe"),
    ];

    for (source, expected_op) in cases {
        let expr = tail_expr(source);
        assert_eq!(
            shape(&expr),
            format!("({expected_op} a b)"),
            "源码 {source:?} 应映射为 {expected_op}"
        );
    }
}

#[test]
fn comparison_and_bitwise_used_with_control_flow_conditions() {
    let func = parse_single_func(
        "函数 f(a: 整数, b: 整数) {
            如果 a <= b 并且 a != 0 {
                打印!(\"ok\");
            };
            当 a > 0 或者 b > 0 {
                跳出;
            };
        }",
    );
    assert_eq!(func.body.stmts.len(), 2);

    match &func.body.stmts[0] {
        Stmt::Expr(Expr::If { cond, .. }) => {
            assert_eq!(shape(cond), "(And (Le a b) (Ne a 0))");
        }
        other => panic!("第 1 条语句应为 If，实际为 {other:?}"),
    }

    match &func.body.stmts[1] {
        Stmt::Expr(Expr::While { cond, body, .. }) => {
            assert_eq!(shape(cond), "(Or (Gt a 0) (Gt b 0))");
            assert_eq!(body.stmts.len(), 1);
            assert!(matches!(&body.stmts[0], Stmt::Expr(Expr::Break { .. })));
        }
        other => panic!("第 2 条语句应为 While，实际为 {other:?}"),
    }
}

// ----------------------------------------------------------------------
// 六、函数调用与宏调用
// ----------------------------------------------------------------------

#[test]
fn function_calls_and_chained_calls() {
    let func = parse_single_func(
        "函数 f() {
            打印(x);
            范围(0, 10,);
            g()();
            h(1, 2 + 3);
        }",
    );

    assert_eq!(func.body.stmts.len(), 4);

    match &func.body.stmts[0] {
        Stmt::Expr(Expr::Call { callee, args, .. }) => {
            assert_eq!(**callee, Expr::Ident("打印".to_string()));
            assert_eq!(args, &vec![Expr::Ident("x".to_string())]);
        }
        other => panic!("第 1 条应为函数调用，实际为 {other:?}"),
    }

    match &func.body.stmts[1] {
        Stmt::Expr(Expr::Call { args, .. }) => {
            assert_eq!(args.len(), 2, "应允许尾随逗号");
            assert_eq!(args[0], Expr::IntLit(0));
            assert_eq!(args[1], Expr::IntLit(10));
        }
        other => panic!("第 2 条应为函数调用，实际为 {other:?}"),
    }

    match &func.body.stmts[2] {
        Stmt::Expr(Expr::Call { callee, args, .. }) => {
            assert!(args.is_empty());
            assert!(matches!(&**callee, Expr::Call { .. }), "应为链式调用");
            assert_eq!(shape(callee), "call(g, [])");
        }
        other => panic!("第 3 条应为链式调用，实际为 {other:?}"),
    }

    match &func.body.stmts[3] {
        Stmt::Expr(Expr::Call { args, .. }) => {
            assert_eq!(args.len(), 2);
            assert_eq!(shape(&args[1]), "(Add 2 3)");
        }
        other => panic!("第 4 条应为函数调用，实际为 {other:?}"),
    }
}

#[test]
fn macro_calls_print_format_assert_and_empty_args() {
    let func = parse_single_func(
        "函数 f(x: 整数) {
            打印!();
            格式!(\"{}\", x);
            断言!(x > 0, \"msg\");
            调试断言!(x >= 0);
        }",
    );

    assert_eq!(func.body.stmts.len(), 4);

    match &func.body.stmts[0] {
        Stmt::Expr(Expr::MacroCall { name, args, .. }) => {
            assert_eq!(name, "打印");
            assert!(args.is_empty());
        }
        other => panic!("第 1 条应为宏调用，实际为 {other:?}"),
    }

    match &func.body.stmts[1] {
        Stmt::Expr(Expr::MacroCall { name, args, .. }) => {
            assert_eq!(name, "格式");
            assert_eq!(
                args,
                &vec![
                    Expr::StringLit("{}".to_string()),
                    Expr::Ident("x".to_string())
                ]
            );
        }
        other => panic!("第 2 条应为宏调用，实际为 {other:?}"),
    }

    match &func.body.stmts[2] {
        Stmt::Expr(Expr::MacroCall { name, args, .. }) => {
            assert_eq!(name, "断言");
            assert_eq!(args.len(), 2);
            assert_eq!(shape(&args[0]), "(Gt x 0)");
            assert_eq!(args[1], Expr::StringLit("msg".to_string()));
        }
        other => panic!("第 3 条应为宏调用，实际为 {other:?}"),
    }

    match &func.body.stmts[3] {
        Stmt::Expr(Expr::MacroCall { name, args, .. }) => {
            assert_eq!(name, "调试断言");
            assert_eq!(args.len(), 1);
            assert_eq!(shape(&args[0]), "(Ge x 0)");
        }
        other => panic!("第 4 条应为宏调用，实际为 {other:?}"),
    }
}

#[test]
fn macro_call_without_parentheses_is_rejected() {
    let (_, errors) = parse_err("函数 f() { 打印!; }");
    assert_eq!(errors.len(), 1);
    assert!(
        errors[0].message_zh.contains("宏调用期望 '('"),
        "{}",
        errors[0].message_zh
    );
    assert!(errors[0].message_en.contains("macro call"));
}

// ----------------------------------------------------------------------
// 七、语法错误与错误恢复
// ----------------------------------------------------------------------

#[test]
fn missing_function_body_brace_is_reported() {
    let (program, errors) = parse_err("函数 f() 定义 x = 1;");
    assert!(!errors.is_empty());
    assert!(
        errors
            .iter()
            .any(|e| e.message_zh.contains("期望 '{' 开始函数体")),
        "应报告缺少函数体 '{{': {errors:?}"
    );
    assert!(
        errors.iter().any(|e| e
            .message_en
            .contains("expected '{' to start the function body")),
        "应提供英文错误: {errors:?}"
    );
    // 出错后不会 panic；该函数体缺失，顶层不产出完整函数
    assert!(program.items.is_empty());
}

#[test]
fn missing_closing_brace_is_reported() {
    let (program, errors) = parse_err("函数 f() { 定义 x = 1;");
    assert_eq!(errors.len(), 1);
    assert!(
        errors[0].message_zh.contains("期望 '}' 结束块"),
        "{}",
        errors[0].message_zh
    );
    assert!(
        errors[0].message_en.contains("expected '}' to close block"),
        "{}",
        errors[0].message_en
    );
    // 已解析出的部分仍然保留
    let func = single_func(program);
    assert_eq!(func.body.stmts.len(), 1);
    assert!(func.body.tail.is_none());
}

#[test]
fn missing_param_type_annotations_are_reported() {
    // 参数完全缺少 `: 类型`
    let (program, errors) = parse_err("函数 f(x) {}");
    assert_eq!(errors.len(), 1, "错误列表: {errors:?}");
    assert!(
        errors[0].message_zh.contains("期望 ':' 在参数名后"),
        "{}",
        errors[0].message_zh
    );
    assert!(errors[0].message_zh.contains("类型"));
    assert!(errors[0]
        .message_en
        .contains("expected ':' after parameter name"));
    let func = single_func(program);
    assert!(func.params.is_empty());

    // 有冒号但缺少类型名
    let (_, errors) = parse_err("函数 f(x: ) {}");
    assert!(!errors.is_empty());
    assert!(
        errors
            .iter()
            .any(|e| e.message_zh.contains("期望类型名（标识符）")),
        "应报告缺少类型名: {errors:?}"
    );

    // 前一参数合法、后一参数缺类型：合法参数保留，后续函数体继续解析
    let (program, errors) = parse_err("函数 f(x: 整数, y) { 返回 x; }");
    assert_eq!(errors.len(), 1);
    let func = single_func(program);
    assert_eq!(func.params.len(), 1);
    assert_eq!(func.params[0].name, "x");
    assert_eq!(func.body.stmts.len(), 1);
}

#[test]
fn m2_keywords_parse_and_remaining_unsupported_report_mx() {
    // M2 已支持的顶层项：应无错误解析。
    let supported = [
        "模块 m;",
        "静态 G: 整数 = 1;",
        "结构体 点 { x: 整数 }",
        "枚举 颜色 { 红 }",
        "实现 点 { }",
        "公开 函数 f() {}",
    ];
    for source in supported {
        let program = parse_ok(source);
        assert_eq!(program.items.len(), 1, "源码 {source:?} 应解析出一个顶层项");
    }
    // `接口` 在 M2 只解析为 Item::Trait，由类型检查报 `Mx 支持`。
    let program = parse_ok("接口 可比较 { }");
    assert!(matches!(program.items[0], Item::Trait(_)));

    // M2 仍未实现、由解析器直接报 `Mx 支持` 的关键字。
    let unsupported = ["不安全 块", "宏 名字", "类型 x", "外部 fn"];
    for source in unsupported {
        let (_program, errors) = parse_err(source);
        assert!(!errors.is_empty(), "源码 {source:?} 必须报错");
        assert!(
            errors.iter().any(|e| e.message_zh.contains("Mx 支持")),
            "源码 {source:?} 的错误应包含 “Mx 支持”: {errors:?}"
        );
        assert!(
            errors
                .iter()
                .any(|e| e.message_en.contains("supported in Mx")),
            "源码 {source:?} 应有英文 Mx 支持消息: {errors:?}"
        );
    }

    // 不支持的顶层项之后，下一个函数应继续被解析。
    let (program, errors) = parse_err("不安全 { }\n函数 f() {}");
    assert!(!errors.is_empty());
    let func = single_func(program);
    assert_eq!(func.name, "f");

    // 结构体体中的表达式不可直接出现 `结构体` 声明：报错后恢复，不陷入死循环。
    let (_, errors) = parse_err("函数 f() { 结构体 点 { x: 整数 }; }");
    assert!(!errors.is_empty());
}

#[test]
fn generics_parse_successfully_in_m3() {
    // 返回类型上的泛型参数
    let program = parse_ok("函数 f() -> 结果<整数> { 空 }");
    let func = single_func(program);
    assert_eq!(func.ret_type.as_ref().unwrap().path[0], "结果");
    assert_eq!(shape(func.body.tail.as_ref().unwrap()), "空");

    // 参数类型上的嵌套泛型
    let _ = parse_ok("函数 g(x: 列表<数组<整数>>) { 返回; }");

    // 函数名后的泛型参数
    let program = parse_ok("函数 h<T>() { }");
    let func = single_func(program);
    assert_eq!(func.name, "h");
}

#[test]
fn missing_closing_paren_and_comma_in_signature_recover() {
    // 缺 ')'：当前已在 '{'，直接继续解析函数体
    let (program, errors) = parse_err("函数 f(x: 整数 { 返回 x; }");
    assert_eq!(errors.len(), 1, "错误列表: {errors:?}");
    assert!(errors[0].message_zh.contains("期望 ')' 结束函数参数列表"));
    let func = single_func(program);
    assert_eq!(func.params.len(), 1);
    assert_eq!(func.body.stmts.len(), 1);

    // 参数之间缺逗号
    let (_, errors) = parse_err("函数 f(x: 整数 y: 整数) {}");
    assert!(!errors.is_empty());
    assert!(
        errors
            .iter()
            .any(|e| e.message_zh.contains("期望 ',' 或 ')' 分隔函数参数")),
        "应报告参数之间缺少逗号: {errors:?}"
    );
}

#[test]
fn missing_function_name_and_initializer_do_not_hang() {
    // 缺函数名
    let (program, errors) = parse_err("函数 () {}");
    assert!(!errors.is_empty());
    assert!(errors
        .iter()
        .any(|e| e.message_zh.contains("期望函数名（标识符）")));
    assert!(program.items.is_empty());

    // 缺初始化表达式
    let (_, errors) = parse_err("函数 f() { 定义 x = ; }");
    assert!(!errors.is_empty());
    assert!(errors.iter().any(|e| e.message_zh.contains("期望表达式")));

    // 缺 '='
    let (_, errors) = parse_err("函数 f() { 定义 x 1; }");
    assert!(!errors.is_empty());
    assert!(errors.iter().any(|e| e.message_zh.contains("期望 '='")));

    // 缺常量初始化
    let (_, errors) = parse_err("函数 f() { 常量 X: 整数 = ; }");
    assert!(!errors.is_empty());
    assert!(errors.iter().any(|e| e.message_zh.contains("期望表达式")));
}

#[test]
fn function_without_name_can_recover_to_next_function() {
    let (program, errors) = parse_err("函数 () {}\n函数 g() { 返回 1; }");
    assert!(!errors.is_empty());
    assert!(errors
        .iter()
        .any(|e| e.message_zh.contains("期望函数名（标识符）")));

    let func = single_func(program);
    assert_eq!(func.name, "g");
    assert_eq!(func.body.stmts.len(), 1);
}

// ----------------------------------------------------------------------
// 八、词法错误与语法错误混合
// ----------------------------------------------------------------------

#[test]
fn lexical_error_plus_syntax_error_returns_both_and_does_not_hang() {
    // `3.` 产生词法错误；其后的 `;` 导致 `定义 x = ;` 语法错误
    let (_, errors) = parse_err("函数 f() { 定义 x = 3.; }");

    assert!(
        errors.len() >= 2,
        "应同时包含词法错误与语法错误，实际: {errors:#?}"
    );
    assert!(
        errors
            .iter()
            .any(|e| e.message_zh.contains("词法错误") && e.message_zh.contains("浮点")),
        "应包含词法错误: {errors:#?}"
    );
    assert!(
        errors.iter().any(|e| e.message_zh.contains("期望表达式")),
        "应包含语法错误: {errors:#?}"
    );
    assert!(
        errors
            .iter()
            .any(|e| e.message_en.starts_with("lexical error:")),
        "词法错误应保留英文消息: {errors:#?}"
    );
}

#[test]
fn fullwidth_lex_error_plus_missing_semicolon_and_brace_recovers() {
    let source = "函数 f() { 定义 x = 1， 定义 y = 2;";
    let (program, errors) = parse_err(source);

    // 至少包含：全角逗号（词法）、缺分号（语法）、缺右花括号（语法）
    assert!(
        errors.len() >= 3,
        "应收集到词法+语法多个错误，实际: {errors:#?}"
    );
    assert!(
        errors
            .iter()
            .any(|e| e.message_zh.contains("全角 '，'") && e.message_zh.contains("半角")),
        "应包含全角逗号词法错误: {errors:#?}"
    );
    assert!(
        errors.iter().any(|e| e.message_zh.contains("期望 ';'")),
        "应包含缺分号错误: {errors:#?}"
    );
    assert!(
        errors
            .iter()
            .any(|e| e.message_zh.contains("期望 '}' 结束块")),
        "应包含缺右花括号错误: {errors:#?}"
    );

    // 恢复后两个定义语句都保留在 AST 中
    let func = single_func(program);
    assert_eq!(func.body.stmts.len(), 2);
    assert!(matches!(&func.body.stmts[0], Stmt::Let { name, .. } if name == "x"));
    assert!(matches!(&func.body.stmts[1], Stmt::Let { name, .. } if name == "y"));
}

#[test]
fn unterminated_string_lex_error_does_not_panic_parser() {
    // 未闭合字符串吞掉后续全部源码，只剩不完整的语法结构
    let (_, errors) = parse_err("函数 f() { 定义 x = \"abc; }");
    assert!(!errors.is_empty());
    assert!(
        errors
            .iter()
            .any(|e| e.message_zh.contains("词法错误") && e.message_zh.contains("字符串")),
        "应包含未闭合字符串词法错误: {errors:#?}"
    );
}

// ----------------------------------------------------------------------
// 九、Span 与公开 API 细节
// ----------------------------------------------------------------------

#[test]
fn spans_for_function_param_block_statements_and_tail() {
    let source = "\
函数 f(a: 整数) -> 整数 {
    定义 x = 1;
    x + 2
}";
    let program = parse_ok(source);
    let func = single_func(program);

    // 顶层函数覆盖整个源码
    assert_eq!(func.span.start, 0);
    assert_eq!(func.span.end, source.len() as u32);
    assert_eq!(func.span.start_line, 1);
    assert_eq!(func.span.start_col, 1);
    assert_eq!(func.span.end_line, 4);
    assert_eq!(func.span.end_col, 2);
    assert_eq!(
        &source[func.span.start as usize..func.span.end as usize],
        source
    );

    // 参数 span 覆盖 `a: 整数`
    let param = &func.params[0];
    assert_eq!(
        &source[param.span.start as usize..param.span.end as usize],
        "a: 整数"
    );
    assert_eq!(param.span.start_line, 1);
    assert_eq!(param.span.start_col, 6);

    // 返回类型 span 覆盖 `整数`
    let ret = func.ret_type.as_ref().unwrap();
    assert_eq!(
        &source[ret.span.start as usize..ret.span.end as usize],
        "整数"
    );

    // 函数体 span 覆盖 `{ ... }`
    assert_eq!(
        &source[func.body.span.start as usize..func.body.span.end as usize],
        "{\n    定义 x = 1;\n    x + 2\n}"
    );

    // 定义语句 span 覆盖 `定义 x = 1;`，并且含分号
    let Stmt::Let { span, .. } = &func.body.stmts[0] else {
        panic!("第一条应为定义语句");
    };
    assert_eq!(
        &source[span.start as usize..span.end as usize],
        "定义 x = 1;"
    );
    assert_eq!(span.start_line, 2);
    assert_eq!(span.start_col, 5);
    assert_eq!(span.end_line, 2);
    assert_eq!(span.end_col, 14);

    // 尾表达式 span 覆盖 `x + 2`
    let tail = func.body.tail.as_ref().unwrap();
    let Expr::Binary { span, .. } = &**tail else {
        panic!("尾表达式应为二元表达式");
    };
    assert_eq!(&source[span.start as usize..span.end as usize], "x + 2");
    assert_eq!(span.start_line, 3);
    assert_eq!(span.start_col, 5);
    assert_eq!(span.end_line, 3);
    assert_eq!(span.end_col, 10);
}

#[test]
fn span_for_macro_call_excludes_trailing_semicolon() {
    let source = "函数 f() {\n    打印!(\"x\");\n}";
    let func = parse_single_func(source);
    match &func.body.stmts[0] {
        Stmt::Expr(Expr::MacroCall { span, .. }) => {
            assert_eq!(
                &source[span.start as usize..span.end as usize],
                "打印!(\"x\")"
            );
            assert_eq!(span.start_line, 2);
            assert_eq!(span.start_col, 5);
            assert_eq!(span.end_line, 2);
            assert_eq!(span.end_col, 13);
        }
        other => panic!("应为宏调用，实际为 {other:?}"),
    }
}

#[test]
fn empty_source_and_span_basics() {
    let (program, errors) = parse("", 0);
    assert!(errors.is_empty());
    assert!(program.items.is_empty());
    assert_eq!(program.span.start, 0);
    assert_eq!(program.span.end, 0);
    assert_eq!(program.span.start_line, 1);
    assert_eq!(program.span.start_col, 1);
    assert_eq!(program.span.end_line, 1);
    assert_eq!(program.span.end_col, 1);

    // 前置注释与空白不影响 Program 覆盖整个文件
    let source = "// 文件头注释\n\n函数 f() {}\n";
    let (program, errors) = parse(source, 0);
    assert!(errors.is_empty());
    assert_eq!(program.span.start, 0);
    assert_eq!(program.span.end, source.len() as u32);
    assert_eq!(program.span.start_line, 1);
    assert_eq!(program.span.start_col, 1);
    assert_eq!(program.span.end_line, 4);
    assert_eq!(program.span.end_col, 1);

    let func = single_func(program);
    assert_eq!(func.span.start_line, 3);
    assert_eq!(func.span.start_col, 1);
}

#[test]
fn file_id_propagates_and_parse_error_traits_work() {
    let source = "函数 f() { 定义 x = 1 }";
    let (program, errors) = parse(source, 42);
    assert!(!errors.is_empty());

    // file_id 应透传到 Program/函数/错误 span
    assert_eq!(program.span.file_id, 42);
    assert!(errors.iter().all(|e| e.span.file_id == 42));
    let program_span = program.span;
    let func = single_func(program);
    assert_eq!(func.span.file_id, 42);

    fn assert_error_trait<E: std::error::Error + Send + Sync + 'static>() {}
    assert_error_trait::<ParseError>();

    let error = &errors[0];
    let shown = error.to_string();
    let prefix = format!("{}:{}", error.span.start_line, error.span.start_col);
    assert!(shown.starts_with(&prefix), "{shown}");
    assert!(shown.contains(&error.message_zh), "{shown}");
    assert!(shown.contains(&error.message_en), "{shown}");

    let custom = ParseError::new("中文", "English", program_span);
    assert_eq!(custom.message_zh, "中文");
    assert_eq!(custom.message_en, "English");

    // 所有错误均同时具有非空中文与英文消息
    for e in &errors {
        assert!(!e.message_zh.is_empty());
        assert!(!e.message_en.is_empty());
    }
}

#[test]
fn parser_struct_public_api_can_parse_lexer_tokens() {
    // 直接使用 li_lexer::tokenize + Parser::new + parse_program
    let (tokens, lex_errors) = li_lexer::tokenize("函数 f() { 返回 1; }", 3);
    assert!(lex_errors.is_empty());

    let mut parser = li_parser::Parser::new(tokens);
    let program = parser.parse_program();
    let errors = parser.into_errors();
    assert!(errors.is_empty());
    let func = single_func(program);
    assert_eq!(func.name, "f");
    assert_eq!(func.span.file_id, 3);

    // 便捷函数 parse_tokens
    let (tokens, _) = li_lexer::tokenize("函数 g() {}", 0);
    let (program, errors) = li_parser::parse_tokens(tokens);
    assert!(errors.is_empty());
    assert_eq!(single_func(program).name, "g");
}
