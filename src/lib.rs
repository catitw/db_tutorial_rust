use std::fs::{File, OpenOptions};
use std::io::{self, BufRead, Read, Seek, SeekFrom, Write};
use std::path::Path;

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

// -----------------------------------------------------------------------------
// 数据行与紧凑二进制内存布局常量
// -----------------------------------------------------------------------------

/// 用户名字段的最大字节长度
pub const COLUMN_USERNAME_SIZE: usize = 32;
/// 邮箱字段的最大字节长度
pub const COLUMN_EMAIL_SIZE: usize = 255;
/// ID 字段的字节大小（u32 占 4 字节）
pub const ID_SIZE: usize = std::mem::size_of::<u32>();
/// 单行紧凑序列化后的总字节大小：4 + 32 + 255 = 291 字节
pub const ROW_SIZE: usize = ID_SIZE + COLUMN_USERNAME_SIZE + COLUMN_EMAIL_SIZE;

/// 单页（Page）大小：4KB（与操作系统虚拟内存页大小对齐）
pub const PAGE_SIZE: usize = 4096;
/// 数据库表最大允许分配的页数
pub const TABLE_MAX_PAGES: usize = 100;
/// 每页可容纳的完整行数：4096 / 291 = 14 行（不跨页存储）
pub const ROWS_PER_PAGE: usize = PAGE_SIZE / ROW_SIZE;
/// 表最大支持存储的总行数：14 * 100 = 1400 行
pub const TABLE_MAX_ROWS: usize = ROWS_PER_PAGE * TABLE_MAX_PAGES;

/// 数据行结构（硬编码的用户表 Schema）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub id: u32,
    pub username: String,
    pub email: String,
}

impl Row {
    /// 创建新的数据行
    pub fn new(id: u32, username: impl Into<String>, email: impl Into<String>) -> Self {
        Self {
            id,
            username: username.into(),
            email: email.into(),
        }
    }

    /// 将行序列化为紧凑的 291 字节二进制切片
    ///
    /// 布局格式：
    /// - 字节 [0..4]：`id`（u32，以小端序编码）
    /// - 字节 [4..36]：`username`（最多 32 字节，剩余补 0）
    /// - 字节 [36..291]：`email`（最多 255 字节，剩余补 0）
    pub fn serialize(&self, dest: &mut [u8]) {
        assert!(
            dest.len() >= ROW_SIZE,
            "目标缓冲区长度不足以存放序列化后的行"
        );

        // 1. 序列化 ID (4 字节)
        dest[0..4].copy_from_slice(&self.id.to_le_bytes());

        // 2. 序列化 username (32 字节，清零并拷贝)
        dest[4..36].fill(0);
        let username_bytes = self.username.as_bytes();
        let copy_len_user = username_bytes.len().min(COLUMN_USERNAME_SIZE);
        dest[4..4 + copy_len_user].copy_from_slice(&username_bytes[..copy_len_user]);

        // 3. 序列化 email (255 字节，清零并拷贝)
        dest[36..291].fill(0);
        let email_bytes = self.email.as_bytes();
        let copy_len_email = email_bytes.len().min(COLUMN_EMAIL_SIZE);
        dest[36..36 + copy_len_email].copy_from_slice(&email_bytes[..copy_len_email]);
    }

    /// 从紧凑二进制切片反序列化出 `Row` 实例
    pub fn deserialize(src: &[u8]) -> Self {
        assert!(src.len() >= ROW_SIZE, "源切片长度不足以反序列化行");

        // 1. 反序列化 ID
        let id = u32::from_le_bytes(src[0..4].try_into().unwrap());

        // 2. 反序列化 username（截取到首个 null 字节 0）
        let user_slice = &src[4..36];
        let user_len = user_slice
            .iter()
            .position(|&b| b == 0)
            .unwrap_or(COLUMN_USERNAME_SIZE);
        let username = String::from_utf8_lossy(&user_slice[..user_len]).into_owned();

        // 3. 反序列化 email（截取到首个 null 字节 0）
        let email_slice = &src[36..291];
        let email_len = email_slice
            .iter()
            .position(|&b| b == 0)
            .unwrap_or(COLUMN_EMAIL_SIZE);
        let email = String::from_utf8_lossy(&email_slice[..email_len]).into_owned();

        Self {
            id,
            username,
            email,
        }
    }
}

// -----------------------------------------------------------------------------
// Pager（页面管理器与磁盘 I/O 缓存）
// -----------------------------------------------------------------------------

/// 页面管理器（Pager）
///
/// 负责直接与数据库文件打交道，维护内存页缓存。
/// 当发生缓存未命中（Cache Miss）时从磁盘读取 4KB 页；
/// 当数据库关闭或显式同步时将脏页刷写（Flush）回磁盘。
pub struct Pager {
    file: File,
    file_length: u64,
    pages: Vec<Option<Box<[u8; PAGE_SIZE]>>>,
}

impl Pager {
    /// 打开或创建指定路径的数据库文件并初始化 Pager
    pub fn open<P: AsRef<Path>>(path: P) -> io::Result<Self> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)?;

        let file_length = file.metadata()?.len();

        Ok(Self {
            file,
            file_length,
            pages: (0..TABLE_MAX_PAGES).map(|_| None).collect(),
        })
    }

    /// 返回当前底层数据库文件的字节长度
    pub fn file_length(&self) -> u64 {
        self.file_length
    }

    /// 获取指定页号的 4KB 页面切片
    ///
    /// 遵循惰性缓存策略：
    /// 1. 若内存中已缓存，直接返回；
    /// 2. 若未缓存（Cache Miss），分配 4KB 内存，并尝试从磁盘文件对应偏移量读取已有数据；
    /// 3. 将加载后的页写入缓存并返回可变引用。
    pub fn get_page(&mut self, page_num: usize) -> io::Result<&mut [u8; PAGE_SIZE]> {
        if page_num >= TABLE_MAX_PAGES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("请求的页号超出上限: {page_num} >= {TABLE_MAX_PAGES}"),
            ));
        }

        if self.pages[page_num].is_none() {
            // Cache miss: 分配 4KB 堆内存
            let mut page = Box::new([0u8; PAGE_SIZE]);
            let total_pages_in_file = self.file_length.div_ceil(PAGE_SIZE as u64);

            if (page_num as u64) < total_pages_in_file {
                self.file
                    .seek(SeekFrom::Start((page_num * PAGE_SIZE) as u64))?;
                let bytes_read = self.file.read(&mut page[..])?;
                // 剩余未填满部分保持 0
                if bytes_read < PAGE_SIZE {
                    page[bytes_read..].fill(0);
                }
            }

            self.pages[page_num] = Some(page);
        }

        Ok(self.pages[page_num].as_mut().unwrap())
    }

    /// 将指定页号的前 `size` 字节刷写回磁盘文件
    pub fn flush(&mut self, page_num: usize, size: usize) -> io::Result<()> {
        if let Some(page) = &self.pages[page_num] {
            self.file
                .seek(SeekFrom::Start((page_num * PAGE_SIZE) as u64))?;
            self.file.write_all(&page[..size])?;
            self.file.flush()?;
        }
        Ok(())
    }
}

// -----------------------------------------------------------------------------
// Table（数据表与持久化连接）
// -----------------------------------------------------------------------------

/// 虚拟机执行错误
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExecuteError {
    /// 表已达到最大容量（1400 行）
    TableFull,
    /// 磁盘 I/O 错误
    IoError,
}

/// 持久化单表结构
pub struct Table {
    pager: Pager,
    num_rows: usize,
}

impl Table {
    /// 打开或新建数据库表
    ///
    /// 打开文件并根据现有文件大小自动计算行数（`file_length / ROW_SIZE`）。
    pub fn open<P: AsRef<Path>>(path: P) -> io::Result<Self> {
        let pager = Pager::open(path)?;
        let num_rows = (pager.file_length() as usize) / ROW_SIZE;
        Ok(Self { pager, num_rows })
    }

    /// 当前表中已存储的总行数
    pub fn num_rows(&self) -> usize {
        self.num_rows
    }

    /// 获取指向表起始位置的游标（指向第 0 行）
    pub fn start(&mut self) -> Cursor<'_> {
        Cursor::table_start(self)
    }

    /// 获取指向表末尾的游标（指向插入追加位置）
    pub fn end(&mut self) -> Cursor<'_> {
        Cursor::table_end(self)
    }

    /// 将一行数据插入表中（追加模式，使用 Cursor 定位并写入）
    pub fn insert(&mut self, row: &Row) -> Result<(), ExecuteError> {
        if self.num_rows >= TABLE_MAX_ROWS {
            return Err(ExecuteError::TableFull);
        }

        {
            let mut cursor = self.end();
            let slot = cursor.value_mut().map_err(|_| ExecuteError::IoError)?;
            row.serialize(slot);
        }
        self.num_rows += 1;
        Ok(())
    }

    /// 查询并格式化打印表中所有行（使用 Cursor 顺序遍历）
    pub fn select_all<W: Write>(&mut self, writer: &mut W) -> io::Result<()> {
        let mut cursor = self.start();
        while !cursor.end_of_table {
            let slot = cursor.value()?;
            let row = Row::deserialize(slot);
            writeln!(writer, "({}, {}, {})", row.id, row.username, row.email)?;
            cursor.advance();
        }
        Ok(())
    }

    /// 关闭数据库连接，将所有完整页及末尾部分页刷写回磁盘
    pub fn db_close(&mut self) -> io::Result<()> {
        let num_full_pages = self.num_rows / ROWS_PER_PAGE;
        for i in 0..num_full_pages {
            self.pager.flush(i, PAGE_SIZE)?;
        }

        // 末尾可能存在不满一整页的剩余行，将其按实际占用字节数刷盘
        let num_additional_rows = self.num_rows % ROWS_PER_PAGE;
        if num_additional_rows > 0 {
            self.pager
                .flush(num_full_pages, num_additional_rows * ROW_SIZE)?;
        }

        Ok(())
    }
}

impl Drop for Table {
    fn drop(&mut self) {
        let _ = self.db_close();
    }
}

// -----------------------------------------------------------------------------
// Cursor（游标抽象：位置定位与遍历器）
// -----------------------------------------------------------------------------

/// 数据表游标（Cursor）
///
/// 代表表中某个具体数据行的访问位置。
/// 通过将数据定位逻辑从虚拟机与上层逻辑中解耦，为后续平滑迁移至 B-Tree 索引树奠定基础。
pub struct Cursor<'a> {
    /// 借用的数据表可变引用
    pub table: &'a mut Table,
    /// 当前指向的逻辑行号
    pub row_num: usize,
    /// 是否已越过表末尾（One past the last element）
    pub end_of_table: bool,
}

impl<'a> Cursor<'a> {
    /// 在指定表起始位置创建新游标（指向第 0 行）
    pub fn table_start(table: &'a mut Table) -> Self {
        let end_of_table = table.num_rows == 0;
        Self {
            table,
            row_num: 0,
            end_of_table,
        }
    }

    /// 在指定表末尾位置创建新游标（指向表末尾追加位置）
    pub fn table_end(table: &'a mut Table) -> Self {
        let num_rows = table.num_rows;
        Self {
            table,
            row_num: num_rows,
            end_of_table: true,
        }
    }

    /// 获取当前游标所指向槽位的只读字节切片（291 字节）
    pub fn value(&mut self) -> io::Result<&[u8]> {
        let page_num = self.row_num / ROWS_PER_PAGE;
        let page = self.table.pager.get_page(page_num)?;
        let row_offset = self.row_num % ROWS_PER_PAGE;
        let byte_offset = row_offset * ROW_SIZE;
        Ok(&page[byte_offset..byte_offset + ROW_SIZE])
    }

    /// 获取当前游标所指向槽位的可变字节切片（291 字节）
    pub fn value_mut(&mut self) -> io::Result<&mut [u8]> {
        let page_num = self.row_num / ROWS_PER_PAGE;
        let page = self.table.pager.get_page(page_num)?;
        let row_offset = self.row_num % ROWS_PER_PAGE;
        let byte_offset = row_offset * ROW_SIZE;
        Ok(&mut page[byte_offset..byte_offset + ROW_SIZE])
    }

    /// 将游标前进到下一行
    pub fn advance(&mut self) {
        self.row_num += 1;
        if self.row_num >= self.table.num_rows {
            self.end_of_table = true;
        }
    }
}

// -----------------------------------------------------------------------------
// SQL 编译器（Parser / SQL Compiler）
// -----------------------------------------------------------------------------

/// SQL 语句的内部表示（AST / 编译后的指令结构）
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Statement {
    /// 插入行指令（携带待插入的具体行数据）
    Insert(Row),
    /// 查询全部行指令
    Select,
}

/// SQL 编译器可能出现的解析错误
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PrepareError {
    /// 语句语法错误（如参数缺失或非数字 ID）
    SyntaxError,
    /// 字符串长度超出列定义限制（username > 32 字节或 email > 255 字节）
    StringTooLong,
    /// ID 为负数
    NegativeId,
    /// 语句开头的关键字未被识别
    UnrecognizedStatement(String),
}

impl Statement {
    /// SQL 编译器前端（Parser / SQL Compiler）
    pub fn parse(input: &str) -> Result<Self, PrepareError> {
        let trimmed = input.trim();
        if trimmed.starts_with("insert") {
            let mut parts = trimmed.split_whitespace();
            let _keyword = parts.next(); // "insert"

            let id_str = parts.next().ok_or(PrepareError::SyntaxError)?;
            let username = parts.next().ok_or(PrepareError::SyntaxError)?;
            let email = parts.next().ok_or(PrepareError::SyntaxError)?;

            // 若后续还有多余的参数，判定为语法错误
            if parts.next().is_some() {
                return Err(PrepareError::SyntaxError);
            }

            // 检查 ID 是否为负数
            if id_str.parse::<i64>().is_ok_and(|signed_id| signed_id < 0) {
                return Err(PrepareError::NegativeId);
            }

            // 解析 u32 ID
            let id: u32 = id_str.parse().map_err(|_| PrepareError::SyntaxError)?;

            // 校验字符串字段长度
            if username.len() > COLUMN_USERNAME_SIZE || email.len() > COLUMN_EMAIL_SIZE {
                return Err(PrepareError::StringTooLong);
            }

            Ok(Statement::Insert(Row::new(id, username, email)))
        } else if trimmed == "select" {
            Ok(Statement::Select)
        } else {
            Err(PrepareError::UnrecognizedStatement(input.to_string()))
        }
    }
}

// -----------------------------------------------------------------------------
// 输入缓冲区（InputBuffer）与 REPL 管理器
// -----------------------------------------------------------------------------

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
