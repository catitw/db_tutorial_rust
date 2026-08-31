use crate::row::{COLUMN_EMAIL_SIZE, COLUMN_USERNAME_SIZE, Row};

// -----------------------------------------------------------------------------
// SQL 编译器（Parser / SQL Compiler）与元命令解析器
// -----------------------------------------------------------------------------

/// 元命令（以 `.` 开头的非 SQL 操作指令，如 `.exit`, `.constants`, `.btree`）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MetaCommand {
    /// 退出数据库会话
    Exit,
    /// 打印系统常量
    Constants,
    /// 打印 B-Tree 结构
    BTree,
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
        match input.trim() {
            ".exit" => Ok(MetaCommand::Exit),
            ".constants" => Ok(MetaCommand::Constants),
            ".btree" => Ok(MetaCommand::BTree),
            cmd => Err(MetaCommandError::UnrecognizedCommand(cmd.to_string())),
        }
    }
}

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
