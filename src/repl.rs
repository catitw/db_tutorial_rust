use std::io::{self, BufRead, Write};
use std::path::Path;

use crate::btree::print_constants;
use crate::parser::{MetaCommand, MetaCommandError, PrepareError, Statement};
use crate::table::{ExecuteError, Table};

// -----------------------------------------------------------------------------
// 输入缓冲区（InputBuffer）与 REPL 管理器
// -----------------------------------------------------------------------------

/// 执行 REPL 命令后的控制动作
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplAction {
    /// 继续运行 REPL 循环
    Continue,
    /// 退出 REPL 会话
    Exit,
}

/// 输入缓冲区管理器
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
pub struct Repl {
    table: Table,
}

impl Repl {
    /// 基于给定的已打开数据表创建 REPL 实例
    pub fn new(table: Table) -> Self {
        Self { table }
    }

    /// 根据指定数据库文件路径打开并初始化持久化 REPL 实例
    pub fn open<P: AsRef<Path>>(path: P) -> io::Result<Self> {
        let table = Table::open(path)?;
        Ok(Self::new(table))
    }

    /// 获取内部数据表的只读引用（方便测试检查状态）
    pub fn table(&self) -> &Table {
        &self.table
    }

    /// 获取内部数据表的可变引用（方便测试与高级数据操作）
    pub fn table_mut(&mut self) -> &mut Table {
        &mut self.table
    }

    /// 打印提示符（`db > `）并立即刷新输出流
    pub fn print_prompt<W: Write>(&self, writer: &mut W) -> io::Result<()> {
        write!(writer, "db > ")?;
        writer.flush()
    }

    /// 虚拟机后端执行器（Virtual Machine Executor）
    pub fn execute_statement<W: Write>(
        &mut self,
        statement: &Statement,
        writer: &mut W,
    ) -> io::Result<()> {
        match statement {
            Statement::Insert(row) => match self.table.insert(row) {
                Ok(()) => {
                    writeln!(writer, "Executed.")?;
                }
                Err(ExecuteError::TableFull) => {
                    writeln!(writer, "Error: Table full.")?;
                }
                Err(ExecuteError::IoError) => {
                    writeln!(writer, "Error: I/O error.")?;
                }
            },
            Statement::Select => {
                self.table.select_all(writer)?;
                writeln!(writer, "Executed.")?;
            }
        }
        Ok(())
    }

    /// 执行单行输入命令（分发元命令与 SQL 语句）
    pub fn execute_command<W: Write>(
        &mut self,
        command: &str,
        writer: &mut W,
    ) -> io::Result<ReplAction> {
        if command.starts_with('.') {
            match MetaCommand::parse(command) {
                Ok(MetaCommand::Exit) => {
                    self.table.db_close()?;
                    Ok(ReplAction::Exit)
                }
                Ok(MetaCommand::Constants) => {
                    print_constants(writer)?;
                    writer.flush()?;
                    Ok(ReplAction::Continue)
                }
                Ok(MetaCommand::BTree) => {
                    self.table.print_tree(writer)?;
                    writer.flush()?;
                    Ok(ReplAction::Continue)
                }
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
                    writer.flush()?;
                    Ok(ReplAction::Continue)
                }
                Err(PrepareError::SyntaxError) => {
                    writeln!(writer, "Syntax error. Could not parse statement.")?;
                    writer.flush()?;
                    Ok(ReplAction::Continue)
                }
                Err(PrepareError::StringTooLong) => {
                    writeln!(writer, "String is too long.")?;
                    writer.flush()?;
                    Ok(ReplAction::Continue)
                }
                Err(PrepareError::NegativeId) => {
                    writeln!(writer, "ID must be positive.")?;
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
    pub fn run<R: BufRead, W: Write>(&mut self, mut reader: R, mut writer: W) -> io::Result<()> {
        let mut input_buffer = InputBuffer::new();

        loop {
            self.print_prompt(&mut writer)?;

            let bytes_read = input_buffer.read_line(&mut reader)?;
            if bytes_read == 0 {
                // 遇到 EOF（如 Ctrl+D 或管道输入结束），刷盘并退出
                self.table.db_close()?;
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
