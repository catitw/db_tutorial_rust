use db_tutorial_rust::{Repl, TABLE_MAX_ROWS};
use std::io::Cursor;

/// 测试正常发送 `.exit` 元命令时的行为
#[test]
fn test_meta_command_exit() {
    let mut repl = Repl::new();
    let input = Cursor::new(".exit\n");
    let mut output = Vec::new();

    repl.run(input, &mut output).expect("REPL 运行不应失败");

    let output_str = String::from_utf8(output).expect("输出应为合法的 UTF-8 字符串");
    assert_eq!(output_str, "db > ");
}

/// 测试输入未识别的元命令（如 `.tables`）
#[test]
fn test_meta_command_unrecognized() {
    let mut repl = Repl::new();
    let input = Cursor::new(".tables\n.exit\n");
    let mut output = Vec::new();

    repl.run(input, &mut output).expect("REPL 运行不应失败");

    let output_str = String::from_utf8(output).expect("输出应为合法的 UTF-8 字符串");
    assert_eq!(output_str, "db > Unrecognized command '.tables'\ndb > ");
}

/// 测试基础插入与查询功能（Part 3 核心用例）
///
/// 插入两行数据后执行 `select` 查询，验证输出格式与顺序。
#[test]
fn test_insert_and_select() {
    let mut repl = Repl::new();
    let input =
        Cursor::new("insert 1 cstack foo@bar.com\ninsert 2 bob bob@example.com\nselect\n.exit\n");
    let mut output = Vec::new();

    repl.run(input, &mut output).expect("REPL 运行不应失败");

    let output_str = String::from_utf8(output).expect("输出应为合法的 UTF-8 字符串");
    let expected = "\
db > Executed.
db > Executed.
db > (1, cstack, foo@bar.com)
(2, bob, bob@example.com)
Executed.
db > ";
    assert_eq!(output_str, expected);
}

/// 测试非法 insert 语法（如参数类型不匹配、参数缺失）
#[test]
fn test_insert_syntax_error() {
    let mut repl = Repl::new();
    let input = Cursor::new("insert foo bar 1\ninsert 1 only_username\n.exit\n");
    let mut output = Vec::new();

    repl.run(input, &mut output).expect("REPL 运行不应失败");

    let output_str = String::from_utf8(output).expect("输出应为合法的 UTF-8 字符串");
    let expected = "\
db > Syntax error. Could not parse statement.
db > Syntax error. Could not parse statement.
db > ";
    assert_eq!(output_str, expected);
}

/// 测试未识别的 SQL 语句（如 `delete foo`）
#[test]
fn test_statement_unrecognized() {
    let mut repl = Repl::new();
    let input = Cursor::new("delete foo\n.exit\n");
    let mut output = Vec::new();

    repl.run(input, &mut output).expect("REPL 运行不应失败");

    let output_str = String::from_utf8(output).expect("输出应为合法的 UTF-8 字符串");
    assert_eq!(
        output_str,
        "db > Unrecognized keyword at start of 'delete foo'.\ndb > "
    );
}

/// 测试表格达到最大容量（1400 行）时的边界处理
///
/// 写入 1400 行均成功，第 1401 行应返回 `Error: Table full.`
#[test]
fn test_table_full_error() {
    let mut script = String::new();
    for i in 1..=(TABLE_MAX_ROWS + 1) {
        script.push_str(&format!("insert {i} user{i} person{i}@example.com\n"));
    }
    script.push_str(".exit\n");

    let mut repl = Repl::new();
    let input = Cursor::new(script);
    let mut output = Vec::new();

    repl.run(input, &mut output).expect("REPL 运行不应失败");

    let output_str = String::from_utf8(output).expect("输出应为合法的 UTF-8 字符串");
    let lines: Vec<&str> = output_str.lines().collect();

    // 检查末尾两行的报错与提示符
    assert!(
        lines
            .iter()
            .any(|&line| line.contains("Error: Table full."))
    );
    assert_eq!(repl.table().num_rows(), TABLE_MAX_ROWS);
}

/// 测试教程 Part 3 中展示的完整综合交互场景
#[test]
fn test_part3_comprehensive_session() {
    let mut repl = Repl::new();
    let input = Cursor::new(
        "insert 1 cstack foo@bar.com\ninsert 2 bob bob@example.com\nselect\ninsert foo bar 1\n.exit\n",
    );
    let mut output = Vec::new();

    repl.run(input, &mut output).expect("REPL 运行不应失败");

    let output_str = String::from_utf8(output).expect("输出应为合法的 UTF-8 字符串");
    let expected = "\
db > Executed.
db > Executed.
db > (1, cstack, foo@bar.com)
(2, bob, bob@example.com)
Executed.
db > Syntax error. Could not parse statement.
db > ";
    assert_eq!(output_str, expected);
}
