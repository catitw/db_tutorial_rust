use db_tutorial_rust::{COLUMN_EMAIL_SIZE, COLUMN_USERNAME_SIZE, Repl, TABLE_MAX_ROWS};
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

/// 测试基础插入与查询功能（Part 3 / Part 4 基础用例）
#[test]
fn test_insert_and_select() {
    let mut repl = Repl::new();
    let input = Cursor::new("insert 1 user1 person1@example.com\nselect\n.exit\n");
    let mut output = Vec::new();

    repl.run(input, &mut output).expect("REPL 运行不应失败");

    let output_str = String::from_utf8(output).expect("输出应为合法的 UTF-8 字符串");
    let expected = "\
db > Executed.
db > (1, user1, person1@example.com)
Executed.
db > ";
    assert_eq!(output_str, expected);
}

/// 测试允许插入达到最大长度限制的字符串（32 字节 username，255 字节 email）
///
/// 验证紧凑存储与反序列化时不会发生越界或 UTF-8 截断破坏。
#[test]
fn test_insert_max_length_strings() {
    let long_username = "a".repeat(COLUMN_USERNAME_SIZE);
    let long_email = "a".repeat(COLUMN_EMAIL_SIZE);

    let script = format!("insert 1 {long_username} {long_email}\nselect\n.exit\n");

    let mut repl = Repl::new();
    let input = Cursor::new(script);
    let mut output = Vec::new();

    repl.run(input, &mut output).expect("REPL 运行不应失败");

    let output_str = String::from_utf8(output).expect("输出应为合法的 UTF-8 字符串");
    let expected =
        format!("db > Executed.\ndb > (1, {long_username}, {long_email})\nExecuted.\ndb > ");
    assert_eq!(output_str, expected);
}

/// 测试当插入的字符串超出最大长度（33 字节 username 或 256 字节 email）时报错
///
/// 期望：输出 `String is too long.` 且不执行插入
#[test]
fn test_insert_string_too_long() {
    let too_long_username = "a".repeat(COLUMN_USERNAME_SIZE + 1);
    let too_long_email = "a".repeat(COLUMN_EMAIL_SIZE + 1);

    let script = format!("insert 1 {too_long_username} {too_long_email}\nselect\n.exit\n");

    let mut repl = Repl::new();
    let input = Cursor::new(script);
    let mut output = Vec::new();

    repl.run(input, &mut output).expect("REPL 运行不应失败");

    let output_str = String::from_utf8(output).expect("输出应为合法的 UTF-8 字符串");
    let expected = "\
db > String is too long.
db > Executed.
db > ";
    assert_eq!(output_str, expected);
}

/// 测试当插入的 ID 为负数时报错
///
/// 期望：输出 `ID must be positive.` 且不执行插入
#[test]
fn test_insert_negative_id() {
    let script = "insert -1 cstack foo@bar.com\nselect\n.exit\n";

    let mut repl = Repl::new();
    let input = Cursor::new(script);
    let mut output = Vec::new();

    repl.run(input, &mut output).expect("REPL 运行不应失败");

    let output_str = String::from_utf8(output).expect("输出应为合法的 UTF-8 字符串");
    let expected = "\
db > ID must be positive.
db > Executed.
db > ";
    assert_eq!(output_str, expected);
}

/// 测试非法 insert 语法（非数字 ID 或缺少参数）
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

    // 检查是否有 Table full 提示
    assert!(
        lines
            .iter()
            .any(|&line| line.contains("Error: Table full."))
    );
    assert_eq!(repl.table().num_rows(), TABLE_MAX_ROWS);
}
