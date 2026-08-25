use std::io::{self, BufRead, Write};

/// 执行 REPL 命令后的控制动作
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplAction {
    /// 继续运行 REPL 循环
    Continue,
    /// 退出 REPL 会话
    Exit,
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

    /// 执行单条命令，并将输出写入 `writer`
    ///
    /// 在 Part 1 阶段：
    /// - `.exit` 元命令触发退出操作
    /// - 其他任何未识别的命令输出 `Unrecognized command '{command}'.\n`
    pub fn execute_command<W: Write>(
        &mut self,
        command: &str,
        writer: &mut W,
    ) -> io::Result<ReplAction> {
        if command == ".exit" {
            Ok(ReplAction::Exit)
        } else {
            writeln!(writer, "Unrecognized command '{command}'.")?;
            writer.flush()?;
            Ok(ReplAction::Continue)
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
    fn test_repl_exit() {
        let mut repl = Repl::new();
        let input = Cursor::new(".exit\n");
        let mut output = Vec::new();

        repl.run(input, &mut output).unwrap();

        let output_str = String::from_utf8(output).unwrap();
        assert_eq!(output_str, "db > ");
    }

    #[test]
    fn test_repl_unrecognized_command() {
        let mut repl = Repl::new();
        let input = Cursor::new(".tables\n.exit\n");
        let mut output = Vec::new();

        repl.run(input, &mut output).unwrap();

        let output_str = String::from_utf8(output).unwrap();
        assert_eq!(output_str, "db > Unrecognized command '.tables'.\ndb > ");
    }
}
