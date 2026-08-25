use std::io::{self, BufRead, Write};

/// 执行 REPL 命令后的控制动作
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplAction {
    /// 继续运行 REPL 循环
    Continue,
    /// 退出 REPL 会话
    Exit,
}

/// 元命令（以 `.` 开头的非 SQL 操作指令，如 `.exit`）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MetaCommand {
    /// 退出数据库会话
    Exit,
}

/// 解析元命令时可能出现的错误
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MetaCommandError {
    /// 无法识别的元命令
    UnrecognizedCommand(String),
}

impl MetaCommand {
    /// 解析以 `.` 开头的元命令字符串
    pub fn parse(input: &str) -> Result<Self, MetaCommandError> {
        if input == ".exit" {
            Ok(MetaCommand::Exit)
        } else {
            Err(MetaCommandError::UnrecognizedCommand(input.to_string()))
        }
    }
}

/// SQL 语句的内部表示（AST / 编译后的指令结构）
///
/// 在 Part 2 阶段，仅支持无负载的 `Insert` 与 `Select`。
/// 后续章节将在此枚举变体中携带解析出的参数（如 `Insert(Row)`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Statement {
    /// 插入行指令
    Insert,
    /// 查询全部行指令
    Select,
}

/// SQL 编译器（准备语句）可能出现的解析错误
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PrepareError {
    /// 语句开头的关键字未被识别
    UnrecognizedStatement(String),
}

impl Statement {
    /// SQL 编译器前端（Parser / SQL Compiler）
    ///
    /// 将输入的原始字符串编译为内部的 `Statement` 指令表示。
    pub fn parse(input: &str) -> Result<Self, PrepareError> {
        if input.starts_with("insert") {
            Ok(Statement::Insert)
        } else if input == "select" {
            Ok(Statement::Select)
        } else {
            Err(PrepareError::UnrecognizedStatement(input.to_string()))
        }
    }
}

/// 输入缓冲区管理器
///
/// 封装底层 `String` 缓冲区，在多次读取循环中通过 `.clear()` 复用堆内存，
/// 避免类似 C 语言手动 `malloc`/`free` 的繁琐与内存泄漏风险，
/// 同时消除每次循环重复分配堆内存的开销。
#[derive(Debug, Default)]
pub struct InputBuffer {
    buffer: String,
}

impl InputBuffer {
    /// 创建一个空的 `InputBuffer`
    pub fn new() -> Self {
        Self {
            buffer: String::new(),
        }
    }

    /// 从指定的 reader 读取一行输入到缓冲区中
    ///
    /// 读取前会自动清空旧内容。返回读取的字节数，返回 `0` 表示遇到 EOF（输入流结束）。
    pub fn read_line<R: BufRead>(&mut self, reader: &mut R) -> io::Result<usize> {
        self.buffer.clear();
        reader.read_line(&mut self.buffer)
    }

    /// 获取去除末尾换行符（`\r\n` 或 `\n`）后的纯命令字符串切片
    pub fn text(&self) -> &str {
        self.buffer.trim_end_matches(&['\r', '\n'][..])
    }
}

/// 数据库 REPL（Read-Eval-Print Loop）管理器
#[derive(Debug, Default)]
pub struct Repl {}

impl Repl {
    /// 创建一个新的 `Repl` 实例
    pub fn new() -> Self {
        Self {}
    }

    /// 打印提示符（`db > `）并立即刷新输出流
    ///
    /// 在 Rust 中，标准输出通常是行缓冲的。由于提示符末尾没有换行符，
    /// 必须显式调用 `writer.flush()` 确保终端能立刻看到提示。
    pub fn print_prompt<W: Write>(&self, writer: &mut W) -> io::Result<()> {
        write!(writer, "db > ")?;
        writer.flush()
    }

    /// 虚拟机后端执行器（Virtual Machine Executor）
    ///
    /// 接收前端编译出的 `Statement`，执行具体的数据库操作。
    pub fn execute_statement<W: Write>(
        &mut self,
        statement: &Statement,
        writer: &mut W,
    ) -> io::Result<()> {
        match statement {
            Statement::Insert => {
                writeln!(writer, "This is where we would do an insert.")?;
            }
            Statement::Select => {
                writeln!(writer, "This is where we would do a select.")?;
            }
        }
        Ok(())
    }

    /// 执行单行输入命令
    ///
    /// 调度逻辑：
    /// 1. 若输入以 `.` 开头，按元命令（Meta-Command）解析与执行。
    /// 2. 否则，交由 SQL 编译器解析为 `Statement`，随后由虚拟机执行，执行完毕输出 `Executed.`。
    pub fn execute_command<W: Write>(
        &mut self,
        command: &str,
        writer: &mut W,
    ) -> io::Result<ReplAction> {
        if command.starts_with('.') {
            match MetaCommand::parse(command) {
                Ok(MetaCommand::Exit) => Ok(ReplAction::Exit),
                Err(MetaCommandError::UnrecognizedCommand(cmd)) => {
                    writeln!(writer, "Unrecognized command '{cmd}'")?;
                    writer.flush()?;
                    Ok(ReplAction::Continue)
                }
            }
        } else {
            match Statement::parse(command) {
                Ok(statement) => {
                    self.execute_statement(&statement, writer)?;
                    writeln!(writer, "Executed.")?;
                    writer.flush()?;
                    Ok(ReplAction::Continue)
                }
                Err(PrepareError::UnrecognizedStatement(cmd)) => {
                    writeln!(writer, "Unrecognized keyword at start of '{cmd}'.")?;
                    writer.flush()?;
                    Ok(ReplAction::Continue)
                }
            }
        }
    }

    /// 运行 REPL 循环，直到收到退出命令或遇到输入流结束（EOF）
    ///
    /// 通过泛型解耦 `BufRead` 与 `Write`，既可以在 `main` 中接入真实终端的 `stdin`/`stdout`，
    /// 又能在单元/集成测试中传入 `Cursor` 等内存流进行 100% 确定性的测试。
    pub fn run<R: BufRead, W: Write>(&mut self, mut reader: R, mut writer: W) -> io::Result<()> {
        let mut input_buffer = InputBuffer::new();

        loop {
            self.print_prompt(&mut writer)?;

            let bytes_read = input_buffer.read_line(&mut reader)?;
            if bytes_read == 0 {
                // 遇到 EOF（如 Ctrl+D 或管道输入结束），优雅退出
                break;
            }

            match self.execute_command(input_buffer.text(), &mut writer)? {
                ReplAction::Exit => break,
                ReplAction::Continue => {}
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn test_input_buffer_trim() {
        let mut buffer = InputBuffer::new();
        let mut input = Cursor::new("hello world\n");
        let bytes = buffer.read_line(&mut input).unwrap();
        assert_eq!(bytes, 12);
        assert_eq!(buffer.text(), "hello world");

        let mut input_crlf = Cursor::new("command\r\n");
        buffer.read_line(&mut input_crlf).unwrap();
        assert_eq!(buffer.text(), "command");
    }

    #[test]
    fn test_meta_command_exit() {
        let mut repl = Repl::new();
        let input = Cursor::new(".exit\n");
        let mut output = Vec::new();

        repl.run(input, &mut output).unwrap();

        let output_str = String::from_utf8(output).unwrap();
        assert_eq!(output_str, "db > ");
    }

    #[test]
    fn test_meta_command_unrecognized() {
        let mut repl = Repl::new();
        let input = Cursor::new(".tables\n.exit\n");
        let mut output = Vec::new();

        repl.run(input, &mut output).unwrap();

        let output_str = String::from_utf8(output).unwrap();
        assert_eq!(output_str, "db > Unrecognized command '.tables'\ndb > ");
    }

    #[test]
    fn test_statement_insert_and_select() {
        let mut repl = Repl::new();
        let input = Cursor::new("insert foo bar\nselect\n.exit\n");
        let mut output = Vec::new();

        repl.run(input, &mut output).unwrap();

        let output_str = String::from_utf8(output).unwrap();
        assert_eq!(
            output_str,
            "db > This is where we would do an insert.\nExecuted.\ndb > This is where we would do a select.\nExecuted.\ndb > "
        );
    }

    #[test]
    fn test_statement_unrecognized() {
        let mut repl = Repl::new();
        let input = Cursor::new("delete foo\n.exit\n");
        let mut output = Vec::new();

        repl.run(input, &mut output).unwrap();

        let output_str = String::from_utf8(output).unwrap();
        assert_eq!(
            output_str,
            "db > Unrecognized keyword at start of 'delete foo'.\ndb > "
        );
    }
}
