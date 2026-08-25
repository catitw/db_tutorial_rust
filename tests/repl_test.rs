use db_tutorial_rust::Repl;
use std::io::Cursor;

/// 测试正常发送 `.exit` 元命令时的行为
///
/// 期望：只输出一次提示符 `db > ` 并干净退出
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
///
/// 期望：
/// 1. 输出 `db > `
/// 2. 输出 `Unrecognized command '.tables'\n`
/// 3. 输出后续 `db > ` 等待下一个命令
#[test]
fn test_meta_command_unrecognized() {
    let mut repl = Repl::new();
    let input = Cursor::new(".tables\n.exit\n");
    let mut output = Vec::new();

    repl.run(input, &mut output).expect("REPL 运行不应失败");

    let output_str = String::from_utf8(output).expect("输出应为合法的 UTF-8 字符串");
    assert_eq!(output_str, "db > Unrecognized command '.tables'\ndb > ");
}

/// 测试 `insert` 语句的前端编译与虚拟机执行
///
/// 期望：
/// 1. 输出 `This is where we would do an insert.\n`
/// 2. 输出 `Executed.\n`
#[test]
fn test_statement_insert() {
    let mut repl = Repl::new();
    let input = Cursor::new("insert foo bar\n.exit\n");
    let mut output = Vec::new();

    repl.run(input, &mut output).expect("REPL 运行不应失败");

    let output_str = String::from_utf8(output).expect("输出应为合法的 UTF-8 字符串");
    assert_eq!(
        output_str,
        "db > This is where we would do an insert.\nExecuted.\ndb > "
    );
}

/// 测试 `select` 语句的前端编译与虚拟机执行
///
/// 期望：
/// 1. 输出 `This is where we would do a select.\n`
/// 2. 输出 `Executed.\n`
#[test]
fn test_statement_select() {
    let mut repl = Repl::new();
    let input = Cursor::new("select\n.exit\n");
    let mut output = Vec::new();

    repl.run(input, &mut output).expect("REPL 运行不应失败");

    let output_str = String::from_utf8(output).expect("输出应为合法的 UTF-8 字符串");
    assert_eq!(
        output_str,
        "db > This is where we would do a select.\nExecuted.\ndb > "
    );
}

/// 测试未识别的 SQL 语句（如 `delete foo`）
///
/// 期望：输出 `Unrecognized keyword at start of 'delete foo'.\n`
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

/// 测试教程 Part 2 中展示的完整综合会话场景
///
/// 交互流程：
/// - insert foo bar
/// - delete foo
/// - select
/// - .tables
/// - .exit
#[test]
fn test_part2_comprehensive_session() {
    let mut repl = Repl::new();
    let input = Cursor::new("insert foo bar\ndelete foo\nselect\n.tables\n.exit\n");
    let mut output = Vec::new();

    repl.run(input, &mut output).expect("REPL 运行不应失败");

    let output_str = String::from_utf8(output).expect("输出应为合法的 UTF-8 字符串");
    let expected = "\
db > This is where we would do an insert.
Executed.
db > Unrecognized keyword at start of 'delete foo'.
db > This is where we would do a select.
Executed.
db > Unrecognized command '.tables'
db > ";
    assert_eq!(output_str, expected);
}

/// 测试当直接遇到输入流结束（EOF）时的优雅退出
#[test]
fn test_eof_handling() {
    let mut repl = Repl::new();
    let input = Cursor::new("");
    let mut output = Vec::new();

    repl.run(input, &mut output).expect("REPL 运行不应失败");

    let output_str = String::from_utf8(output).expect("输出应为合法的 UTF-8 字符串");
    assert_eq!(output_str, "db > ");
}
