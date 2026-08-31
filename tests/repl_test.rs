use db_tutorial_rust::{
    COLUMN_EMAIL_SIZE, COLUMN_USERNAME_SIZE, Cursor as DbCursor, ROWS_PER_PAGE, Repl, Row,
    TABLE_MAX_ROWS, Table,
};
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

static TEST_COUNTER: AtomicUsize = AtomicUsize::new(0);

/// 创建一个唯一的临时数据库文件路径辅助结构（并在 Drop 时清理）
struct TempDb {
    path: PathBuf,
}

impl TempDb {
    fn new() -> Self {
        let count = TEST_COUNTER.fetch_add(1, Ordering::SeqCst);
        let path = std::env::temp_dir().join(format!(
            "db_tutorial_test_{}_{}_{}.db",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
            count
        ));
        let _ = fs::remove_file(&path);
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDb {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

/// 测试正常发送 `.exit` 元命令时的行为
#[test]
fn test_meta_command_exit() {
    let db = TempDb::new();
    let mut repl = Repl::open(db.path()).expect("打开数据库失败");
    let input = Cursor::new(".exit\n");
    let mut output = Vec::new();

    repl.run(input, &mut output).expect("REPL 运行不应失败");

    let output_str = String::from_utf8(output).expect("输出应为合法的 UTF-8 字符串");
    assert_eq!(output_str, "db > ");
}

/// 测试输入未识别的元命令（如 `.tables`）
#[test]
fn test_meta_command_unrecognized() {
    let db = TempDb::new();
    let mut repl = Repl::open(db.path()).expect("打开数据库失败");
    let input = Cursor::new(".tables\n.exit\n");
    let mut output = Vec::new();

    repl.run(input, &mut output).expect("REPL 运行不应失败");

    let output_str = String::from_utf8(output).expect("输出应为合法的 UTF-8 字符串");
    assert_eq!(output_str, "db > Unrecognized command '.tables'\ndb > ");
}

/// 测试单次会话中的插入与查询功能
#[test]
fn test_insert_and_select() {
    let db = TempDb::new();
    let mut repl = Repl::open(db.path()).expect("打开数据库失败");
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

/// 测试跨会话磁盘持久化（Part 5 核心测试）
///
/// 场景：
/// 1. 第一个会话插入一行数据并 `.exit` 退出（触发落盘）；
/// 2. 第二个会话重新打开同一数据库文件并执行 `select`，验证数据依然存在。
#[test]
fn test_keeps_data_after_closing_connection() {
    let db = TempDb::new();

    // 第一次会话：插入数据
    {
        let mut repl1 = Repl::open(db.path()).expect("第一次打开数据库失败");
        let input1 = Cursor::new("insert 1 user1 person1@example.com\n.exit\n");
        let mut output1 = Vec::new();
        repl1.run(input1, &mut output1).expect("第一次运行失败");

        let output1_str = String::from_utf8(output1).unwrap();
        assert_eq!(output1_str, "db > Executed.\ndb > ");
    }

    // 第二次会话：查询数据
    {
        let mut repl2 = Repl::open(db.path()).expect("第二次打开数据库失败");
        let input2 = Cursor::new("select\n.exit\n");
        let mut output2 = Vec::new();
        repl2.run(input2, &mut output2).expect("第二次运行失败");

        let output2_str = String::from_utf8(output2).unwrap();
        assert_eq!(
            output2_str,
            "db > (1, user1, person1@example.com)\nExecuted.\ndb > "
        );
    }
}

/// 测试跨页数据的持久化（多页连续写入与重连恢复）
#[test]
fn test_multi_page_persistence() {
    let db = TempDb::new();
    let total_test_rows = ROWS_PER_PAGE * 2 + 5; // 超过 2 页，跨 3 页

    // 会话 1：插入多页数据
    {
        let mut repl1 = Repl::open(db.path()).expect("打开数据库失败");
        let mut script = String::new();
        for i in 1..=total_test_rows {
            script.push_str(&format!("insert {i} user{i} person{i}@example.com\n"));
        }
        script.push_str(".exit\n");

        let input = Cursor::new(script);
        let mut output = Vec::new();
        repl1.run(input, &mut output).expect("运行失败");
    }

    // 会话 2：重新连接并查询
    {
        let mut repl2 = Repl::open(db.path()).expect("打开数据库失败");
        assert_eq!(repl2.table().num_rows(), total_test_rows);

        let input = Cursor::new("select\n.exit\n");
        let mut output = Vec::new();
        repl2.run(input, &mut output).expect("运行失败");

        let output_str = String::from_utf8(output).unwrap();
        assert!(output_str.contains(&format!(
            "({total_test_rows}, user{total_test_rows}, person{total_test_rows}@example.com)"
        )));
        assert!(output_str.contains("(1, user1, person1@example.com)"));
    }
}

/// 测试允许插入达到最大长度限制的字符串（32 字节 username，255 字节 email）
#[test]
fn test_insert_max_length_strings() {
    let db = TempDb::new();
    let long_username = "a".repeat(COLUMN_USERNAME_SIZE);
    let long_email = "a".repeat(COLUMN_EMAIL_SIZE);

    let script = format!("insert 1 {long_username} {long_email}\nselect\n.exit\n");

    let mut repl = Repl::open(db.path()).expect("打开数据库失败");
    let input = Cursor::new(script);
    let mut output = Vec::new();

    repl.run(input, &mut output).expect("REPL 运行不应失败");

    let output_str = String::from_utf8(output).expect("输出应为合法的 UTF-8 字符串");
    let expected =
        format!("db > Executed.\ndb > (1, {long_username}, {long_email})\nExecuted.\ndb > ");
    assert_eq!(output_str, expected);
}

/// 测试当插入的字符串超出最大长度时报错
#[test]
fn test_insert_string_too_long() {
    let db = TempDb::new();
    let too_long_username = "a".repeat(COLUMN_USERNAME_SIZE + 1);
    let too_long_email = "a".repeat(COLUMN_EMAIL_SIZE + 1);

    let script = format!("insert 1 {too_long_username} {too_long_email}\nselect\n.exit\n");

    let mut repl = Repl::open(db.path()).expect("打开数据库失败");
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
#[test]
fn test_insert_negative_id() {
    let db = TempDb::new();
    let script = "insert -1 cstack foo@bar.com\nselect\n.exit\n";

    let mut repl = Repl::open(db.path()).expect("打开数据库失败");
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
    let db = TempDb::new();
    let mut repl = Repl::open(db.path()).expect("打开数据库失败");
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
    let db = TempDb::new();
    let mut repl = Repl::open(db.path()).expect("打开数据库失败");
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
    let db = TempDb::new();
    let mut script = String::new();
    for i in 1..=(TABLE_MAX_ROWS + 1) {
        script.push_str(&format!("insert {i} user{i} person{i}@example.com\n"));
    }
    script.push_str(".exit\n");

    let mut repl = Repl::open(db.path()).expect("打开数据库失败");
    let input = Cursor::new(script);
    let mut output = Vec::new();

    repl.run(input, &mut output).expect("REPL 运行不应失败");

    let output_str = String::from_utf8(output).expect("输出应为合法的 UTF-8 字符串");
    let lines: Vec<&str> = output_str.lines().collect();

    assert!(
        lines
            .iter()
            .any(|&line| line.contains("Error: Table full."))
    );
    assert_eq!(repl.table().num_rows(), TABLE_MAX_ROWS);
}

/// 测试空表上的 Cursor 起始状态与边界标记
#[test]
fn test_cursor_empty_table() {
    let db = TempDb::new();
    let mut table = Table::open(db.path()).expect("打开数据库失败");

    let start_cursor = DbCursor::table_start(&mut table);
    assert_eq!(start_cursor.row_num, 0);
    assert!(start_cursor.end_of_table);

    let end_cursor = DbCursor::table_end(&mut table);
    assert_eq!(end_cursor.row_num, 0);
    assert!(end_cursor.end_of_table);
}
/// 测试使用 Cursor 顺序遍历多行数据及 advance 状态推进
#[test]
fn test_cursor_traversal_and_advance() {
    let db = TempDb::new();
    let mut table = Table::open(db.path()).expect("打开数据库失败");
    let rows = vec![
        Row::new(1, "alice", "alice@example.com"),
        Row::new(2, "bob", "bob@example.com"),
        Row::new(3, "charlie", "charlie@example.com"),
    ];
    for row in &rows {
        table.insert(row).expect("插入行应成功");
    }
    assert_eq!(table.num_rows(), 3);

    // 使用 Cursor 逐行遍历并验证每一行数据与状态
    let mut cursor = table.start();
    for (i, expected_row) in rows.iter().enumerate() {
        assert_eq!(cursor.row_num, i);
        assert!(!cursor.end_of_table);

        let slot = cursor.value().expect("读取槽位数据应成功");
        let actual_row = Row::deserialize(slot);
        assert_eq!(&actual_row, expected_row);

        cursor.advance();
    }

    // 遍历完毕后，游标应处于表末尾状态
    assert_eq!(cursor.row_num, 3);
    assert!(cursor.end_of_table);
}

/// 测试通过 Cursor::value_mut 修改行数据
#[test]
fn test_cursor_value_mut_modification() {
    let db = TempDb::new();
    let mut table = Table::open(db.path()).expect("打开数据库失败");

    let initial_row = Row::new(1, "alice", "alice@example.com");
    table.insert(&initial_row).expect("插入初始行成功");

    // 使用 Cursor 获得可变槽位并写入新数据
    let updated_row = Row::new(1, "alice_updated", "alice_new@example.com");
    {
        let mut cursor = table.start();
        assert!(!cursor.end_of_table);
        let slot = cursor.value_mut().expect("获取可变槽位成功");
        updated_row.serialize(slot);
    }

    // 再次读回验证修改已生效
    let mut cursor = table.start();
    let slot = cursor.value().expect("读取槽位成功");
    let row = Row::deserialize(slot);
    assert_eq!(row, updated_row);
}

/// 测试 table.end() 返回正确的末尾追加位置
#[test]
fn test_cursor_end_position() {
    let db = TempDb::new();
    let mut table = Table::open(db.path()).expect("打开数据库失败");

    for i in 1..=5 {
        let row = Row::new(i, format!("user{i}"), format!("user{i}@example.com"));
        table.insert(&row).expect("插入成功");
    }

    let end_cursor = table.end();
    assert_eq!(end_cursor.row_num, 5);
    assert!(end_cursor.end_of_table);
}
