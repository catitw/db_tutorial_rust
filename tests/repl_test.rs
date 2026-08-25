use db_tutorial_rust::Repl;
use std::io::Cursor;

/// 测试正常发送 `.exit` 元命令时的行为
///
/// 期望：只输出一次提示符 `db > ` 并干净退出
#[test]
fn test_exit_command() {
    let mut repl = Repl::new();
    let input = Cursor::new(".exit\n");
    let mut output = Vec::new();

    repl.run(input, &mut output).expect("REPL 运行不应失败");

    let output_str = String::from_utf8(output).expect("输出应为合法的 UTF-8 字符串");
    assert_eq!(output_str, "db > ");
}

/// 测试输入未识别的命令（如 `.tables`）
///
/// 期望：
/// 1. 输出首个 `db > `
/// 2. 输出 `Unrecognized command '.tables'.\n`
/// 3. 输出后续 `db > ` 提示符等待下一个输入
#[test]
fn test_unrecognized_command() {
    let mut repl = Repl::new();
    let input = Cursor::new(".tables\n.exit\n");
    let mut output = Vec::new();

    repl.run(input, &mut output).expect("REPL 运行不应失败");

    let output_str = String::from_utf8(output).expect("输出应为合法的 UTF-8 字符串");
    assert_eq!(output_str, "db > Unrecognized command '.tables'.\ndb > ");
}

/// 测试连续多条未识别命令与退出命令交互
#[test]
fn test_multiple_unrecognized_commands() {
    let mut repl = Repl::new();
    let input = Cursor::new("foo\nbar\n.exit\n");
    let mut output = Vec::new();

    repl.run(input, &mut output).expect("REPL 运行不应失败");

    let output_str = String::from_utf8(output).expect("输出应为合法的 UTF-8 字符串");
    assert_eq!(
        output_str,
        "db > Unrecognized command 'foo'.\ndb > Unrecognized command 'bar'.\ndb > "
    );
}

/// 测试当直接遇到输入流结束（EOF，如 Ctrl+D / 空管道）时的优雅退出
///
/// 期望：打印首个提示符后，由于 read_line 读到 0 字节，正常结束循环而不报错
#[test]
fn test_eof_handling() {
    let mut repl = Repl::new();
    let input = Cursor::new("");
    let mut output = Vec::new();

    repl.run(input, &mut output).expect("REPL 运行不应失败");

    let output_str = String::from_utf8(output).expect("输出应为合法的 UTF-8 字符串");
    assert_eq!(output_str, "db > ");
}

/// 测试 CRLF (\r\n) 换行符的兼容性
#[test]
fn test_crlf_line_endings() {
    let mut repl = Repl::new();
    let input = Cursor::new("hello\r\n.exit\r\n");
    let mut output = Vec::new();

    repl.run(input, &mut output).expect("REPL 运行不应失败");

    let output_str = String::from_utf8(output).expect("输出应为合法的 UTF-8 字符串");
    assert_eq!(output_str, "db > Unrecognized command 'hello'.\ndb > ");
}
