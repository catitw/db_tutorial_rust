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

// -----------------------------------------------------------------------------
// B-Tree 节点类型与内存布局常量
// -----------------------------------------------------------------------------

/// B-Tree 节点类型
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum NodeType {
    /// 内部路由节点（Internal Node）
    Internal = 0,
    /// 叶子数据节点（Leaf Node）
    Leaf = 1,
}

// 节点通用头部（Common Node Header Layout）
/// 节点类型字段大小（1 字节）
pub const NODE_TYPE_SIZE: usize = std::mem::size_of::<u8>();
/// 节点类型字段偏移量（0 字节）
pub const NODE_TYPE_OFFSET: usize = 0;
/// 根节点标志字段大小（1 字节）
pub const IS_ROOT_SIZE: usize = std::mem::size_of::<u8>();
/// 根节点标志字段偏移量（1 字节）
pub const IS_ROOT_OFFSET: usize = NODE_TYPE_SIZE;
/// 父节点指针（页号）字段大小（4 字节，u32）
pub const PARENT_POINTER_SIZE: usize = std::mem::size_of::<u32>();
/// 父节点指针字段偏移量（2 字节）
pub const PARENT_POINTER_OFFSET: usize = IS_ROOT_OFFSET + IS_ROOT_SIZE;
/// 通用节点头部总大小（6 字节）
pub const COMMON_NODE_HEADER_SIZE: usize = NODE_TYPE_SIZE + IS_ROOT_SIZE + PARENT_POINTER_SIZE;

// 叶子节点头部（Leaf Node Header Layout）
/// 单元格（Cell）数量字段大小（4 字节，u32）
pub const LEAF_NODE_NUM_CELLS_SIZE: usize = std::mem::size_of::<u32>();
/// 单元格数量字段偏移量（6 字节）
pub const LEAF_NODE_NUM_CELLS_OFFSET: usize = COMMON_NODE_HEADER_SIZE;
/// 叶子节点头部总大小（10 字节）
pub const LEAF_NODE_HEADER_SIZE: usize = COMMON_NODE_HEADER_SIZE + LEAF_NODE_NUM_CELLS_SIZE;

// 叶子节点主体（Leaf Node Body Layout）
/// 键（Key，即 ID）字段大小（4 字节，u32）
pub const LEAF_NODE_KEY_SIZE: usize = std::mem::size_of::<u32>();
/// 键字段在单元格内的偏移量（0 字节）
pub const LEAF_NODE_KEY_OFFSET: usize = 0;
/// 值（Value，即序列化后的行）字段大小（291 字节）
pub const LEAF_NODE_VALUE_SIZE: usize = ROW_SIZE;
/// 值字段在单元格内的偏移量（4 字节）
pub const LEAF_NODE_VALUE_OFFSET: usize = LEAF_NODE_KEY_OFFSET + LEAF_NODE_KEY_SIZE;
/// 单个单元格总大小（4 + 291 = 295 字节）
pub const LEAF_NODE_CELL_SIZE: usize = LEAF_NODE_KEY_SIZE + LEAF_NODE_VALUE_SIZE;
/// 叶子节点用于存放单元格的总空间大小（4096 - 10 = 4086 字节）
pub const LEAF_NODE_SPACE_FOR_CELLS: usize = PAGE_SIZE - LEAF_NODE_HEADER_SIZE;
/// 叶子节点最大可容纳的单元格数量（4086 / 295 = 13 个）
pub const LEAF_NODE_MAX_CELLS: usize = LEAF_NODE_SPACE_FOR_CELLS / LEAF_NODE_CELL_SIZE;

// -----------------------------------------------------------------------------
// 叶子节点数据操作辅助函数
// -----------------------------------------------------------------------------

/// 读取叶子节点中的单元格数量
pub fn leaf_node_num_cells(node: &[u8]) -> u32 {
    let bytes: [u8; 4] = node[LEAF_NODE_NUM_CELLS_OFFSET..LEAF_NODE_NUM_CELLS_OFFSET + 4]
        .try_into()
        .unwrap();
    u32::from_le_bytes(bytes)
}

/// 设置叶子节点中的单元格数量
pub fn set_leaf_node_num_cells(node: &mut [u8], num_cells: u32) {
    node[LEAF_NODE_NUM_CELLS_OFFSET..LEAF_NODE_NUM_CELLS_OFFSET + 4]
        .copy_from_slice(&num_cells.to_le_bytes());
}

/// 获取叶子节点中指定单元格的只读字节切片（295 字节）
pub fn leaf_node_cell(node: &[u8], cell_num: usize) -> &[u8] {
    let offset = LEAF_NODE_HEADER_SIZE + cell_num * LEAF_NODE_CELL_SIZE;
    &node[offset..offset + LEAF_NODE_CELL_SIZE]
}

/// 获取叶子节点中指定单元格的可变字节切片（295 字节）
pub fn leaf_node_cell_mut(node: &mut [u8], cell_num: usize) -> &mut [u8] {
    let offset = LEAF_NODE_HEADER_SIZE + cell_num * LEAF_NODE_CELL_SIZE;
    &mut node[offset..offset + LEAF_NODE_CELL_SIZE]
}

/// 获取叶子节点中指定单元格的键（u32 ID）
pub fn leaf_node_key(node: &[u8], cell_num: usize) -> u32 {
    let cell = leaf_node_cell(node, cell_num);
    let bytes: [u8; 4] = cell[LEAF_NODE_KEY_OFFSET..LEAF_NODE_KEY_OFFSET + 4]
        .try_into()
        .unwrap();
    u32::from_le_bytes(bytes)
}

/// 设置叶子节点中指定单元格的键（u32 ID）
pub fn set_leaf_node_key(node: &mut [u8], cell_num: usize, key: u32) {
    let cell = leaf_node_cell_mut(node, cell_num);
    cell[LEAF_NODE_KEY_OFFSET..LEAF_NODE_KEY_OFFSET + 4].copy_from_slice(&key.to_le_bytes());
}

/// 获取叶子节点中指定单元格的值只读字节切片（291 字节）
pub fn leaf_node_value(node: &[u8], cell_num: usize) -> &[u8] {
    let cell = leaf_node_cell(node, cell_num);
    &cell[LEAF_NODE_VALUE_OFFSET..LEAF_NODE_VALUE_OFFSET + LEAF_NODE_VALUE_SIZE]
}

/// 获取叶子节点中指定单元格的值可变字节切片（291 字节）
pub fn leaf_node_value_mut(node: &mut [u8], cell_num: usize) -> &mut [u8] {
    let cell = leaf_node_cell_mut(node, cell_num);
    &mut cell[LEAF_NODE_VALUE_OFFSET..LEAF_NODE_VALUE_OFFSET + LEAF_NODE_VALUE_SIZE]
}

/// 初始化页面为叶子节点（单元格数量置 0，设置节点类型为 Leaf）
pub fn initialize_leaf_node(node: &mut [u8]) {
    node[NODE_TYPE_OFFSET] = NodeType::Leaf as u8;
    node[IS_ROOT_OFFSET] = 0;
    set_leaf_node_num_cells(node, 0);
}

/// 打印叶子节点结构（用于 .btree 元命令调试）
pub fn print_leaf_node<W: Write>(node: &[u8], writer: &mut W) -> io::Result<()> {
    let num_cells = leaf_node_num_cells(node);
    writeln!(writer, "leaf (size {num_cells})")?;
    for i in 0..num_cells as usize {
        let key = leaf_node_key(node, i);
        writeln!(writer, "  - {i} : {key}")?;
    }
    Ok(())
}

/// 打印系统常量（用于 .constants 元命令）
pub fn print_constants<W: Write>(writer: &mut W) -> io::Result<()> {
    writeln!(writer, "Constants:")?;
    writeln!(writer, "ROW_SIZE: {ROW_SIZE}")?;
    writeln!(writer, "COMMON_NODE_HEADER_SIZE: {COMMON_NODE_HEADER_SIZE}")?;
    writeln!(writer, "LEAF_NODE_HEADER_SIZE: {LEAF_NODE_HEADER_SIZE}")?;
    writeln!(writer, "LEAF_NODE_CELL_SIZE: {LEAF_NODE_CELL_SIZE}")?;
    writeln!(
        writer,
        "LEAF_NODE_SPACE_FOR_CELLS: {LEAF_NODE_SPACE_FOR_CELLS}"
    )?;
    writeln!(writer, "LEAF_NODE_MAX_CELLS: {LEAF_NODE_MAX_CELLS}")?;
    Ok(())
}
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
    num_pages: usize,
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

        if file_length % PAGE_SIZE as u64 != 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Db file is not a whole number of pages. Corrupt file.",
            ));
        }

        let num_pages = (file_length / PAGE_SIZE as u64) as usize;

        Ok(Self {
            file,
            file_length,
            num_pages,
            pages: (0..TABLE_MAX_PAGES).map(|_| None).collect(),
        })
    }

    /// 返回当前底层数据库文件的字节长度
    pub fn file_length(&self) -> u64 {
        self.file_length
    }

    /// 返回数据库文件中的页面总数
    pub fn num_pages(&self) -> usize {
        self.num_pages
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

            if page_num < self.num_pages {
                self.file
                    .seek(SeekFrom::Start((page_num * PAGE_SIZE) as u64))?;
                self.file.read_exact(&mut page[..])?;
            }

            self.pages[page_num] = Some(page);

            if page_num >= self.num_pages {
                self.num_pages = page_num + 1;
            }
        }

        Ok(self.pages[page_num].as_mut().unwrap())
    }

    /// 将指定页号的 4KB 完整页面刷写回磁盘文件
    pub fn flush(&mut self, page_num: usize) -> io::Result<()> {
        if let Some(page) = &self.pages[page_num] {
            self.file
                .seek(SeekFrom::Start((page_num * PAGE_SIZE) as u64))?;
            self.file.write_all(&page[..])?;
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
    root_page_num: usize,
}

impl Table {
    /// 打开或新建数据库表
    ///
    /// 若数据库文件为空（0 页），自动将第 0 页初始化为根叶子节点（Root Leaf Node）。
    pub fn open<P: AsRef<Path>>(path: P) -> io::Result<Self> {
        let mut pager = Pager::open(path)?;
        let root_page_num = 0;

        if pager.num_pages() == 0 {
            // 新建数据库文件：初始化 Page 0 为空叶子根节点
            let root_node = pager.get_page(root_page_num)?;
            initialize_leaf_node(root_node);
        }

        Ok(Self {
            pager,
            root_page_num,
        })
    }

    /// 获取根节点页号
    pub fn root_page_num(&self) -> usize {
        self.root_page_num
    }

    /// 获取当前单节点表中已存储的行数（读取根叶子节点单元格数）
    pub fn num_rows(&mut self) -> io::Result<usize> {
        let root_node = self.pager.get_page(self.root_page_num)?;
        Ok(leaf_node_num_cells(root_node) as usize)
    }

    /// 获取指向表起始位置的游标（指向根节点第 0 个单元格）
    pub fn start(&mut self) -> io::Result<Cursor<'_>> {
        Cursor::table_start(self)
    }

    /// 获取指向表末尾的游标（指向根节点插入追加位置）
    pub fn end(&mut self) -> io::Result<Cursor<'_>> {
        Cursor::table_end(self)
    }

    /// 将一行数据插入表中（向末尾叶子节点单元格追加）
    pub fn insert(&mut self, row: &Row) -> Result<(), ExecuteError> {
        let root_node = self
            .pager
            .get_page(self.root_page_num)
            .map_err(|_| ExecuteError::IoError)?;
        if leaf_node_num_cells(root_node) as usize >= LEAF_NODE_MAX_CELLS {
            return Err(ExecuteError::TableFull);
        }

        let mut cursor = self.end().map_err(|_| ExecuteError::IoError)?;
        leaf_node_insert(&mut cursor, row.id, row)
    }

    /// 查询并格式化打印表中所有行（使用 Cursor 顺序遍历）
    pub fn select_all<W: Write>(&mut self, writer: &mut W) -> io::Result<()> {
        let mut cursor = self.start()?;
        while !cursor.end_of_table {
            let slot = cursor.value()?;
            let row = Row::deserialize(slot);
            writeln!(writer, "({}, {}, {})", row.id, row.username, row.email)?;
            cursor.advance()?;
        }
        Ok(())
    }

    /// 打印 B-Tree 结构（用于 .btree 元命令）
    pub fn print_tree<W: Write>(&mut self, writer: &mut W) -> io::Result<()> {
        writeln!(writer, "Tree:")?;
        let root_node = self.pager.get_page(self.root_page_num)?;
        print_leaf_node(root_node, writer)?;
        Ok(())
    }

    /// 关闭数据库连接，将所有已分配页刷写回磁盘
    pub fn db_close(&mut self) -> io::Result<()> {
        for i in 0..self.pager.num_pages() {
            self.pager.flush(i)?;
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
    /// 当前指向的页面编号（Page Number）
    pub page_num: usize,
    /// 当前页面内的单元格编号（Cell Number）
    pub cell_num: usize,
    /// 是否已越过表末尾（One past the last element）
    pub end_of_table: bool,
}

impl<'a> Cursor<'a> {
    /// 在指定表起始位置创建新游标（指向根节点第 0 个单元格）
    pub fn table_start(table: &'a mut Table) -> io::Result<Self> {
        let root_page_num = table.root_page_num;
        let root_node = table.pager.get_page(root_page_num)?;
        let num_cells = leaf_node_num_cells(root_node);
        let end_of_table = num_cells == 0;
        Ok(Self {
            table,
            page_num: root_page_num,
            cell_num: 0,
            end_of_table,
        })
    }

    /// 在指定表末尾位置创建新游标（指向根节点追加单元格位置）
    pub fn table_end(table: &'a mut Table) -> io::Result<Self> {
        let root_page_num = table.root_page_num;
        let root_node = table.pager.get_page(root_page_num)?;
        let num_cells = leaf_node_num_cells(root_node) as usize;
        Ok(Self {
            table,
            page_num: root_page_num,
            cell_num: num_cells,
            end_of_table: true,
        })
    }

    /// 获取当前游标所指向单元格的值只读字节切片（291 字节）
    pub fn value(&mut self) -> io::Result<&[u8]> {
        let page = self.table.pager.get_page(self.page_num)?;
        Ok(leaf_node_value(page, self.cell_num))
    }

    /// 获取当前游标所指向单元格的值可变字节切片（291 字节）
    pub fn value_mut(&mut self) -> io::Result<&mut [u8]> {
        let page = self.table.pager.get_page(self.page_num)?;
        Ok(leaf_node_value_mut(page, self.cell_num))
    }

    /// 将游标前进到下一个单元格
    pub fn advance(&mut self) -> io::Result<()> {
        let page = self.table.pager.get_page(self.page_num)?;
        let num_cells = leaf_node_num_cells(page) as usize;
        self.cell_num += 1;
        if self.cell_num >= num_cells {
            self.end_of_table = true;
        }
        Ok(())
    }
}

/// 在叶子节点的指定游标位置插入键值对
pub fn leaf_node_insert(cursor: &mut Cursor, key: u32, value: &Row) -> Result<(), ExecuteError> {
    let node = cursor
        .table
        .pager
        .get_page(cursor.page_num)
        .map_err(|_| ExecuteError::IoError)?;

    let num_cells = leaf_node_num_cells(node) as usize;
    if num_cells >= LEAF_NODE_MAX_CELLS {
        // 节点已满（Part 8 尚未实现叶子节点分裂 Split）
        return Err(ExecuteError::TableFull);
    }

    if cursor.cell_num < num_cells {
        // 向右移动单元格为新单元格腾出空间
        let src_start = LEAF_NODE_HEADER_SIZE + cursor.cell_num * LEAF_NODE_CELL_SIZE;
        let src_end = LEAF_NODE_HEADER_SIZE + num_cells * LEAF_NODE_CELL_SIZE;
        let dst_start = LEAF_NODE_HEADER_SIZE + (cursor.cell_num + 1) * LEAF_NODE_CELL_SIZE;
        node.copy_within(src_start..src_end, dst_start);
    }

    set_leaf_node_num_cells(node, (num_cells + 1) as u32);
    set_leaf_node_key(node, cursor.cell_num, key);
    let val_slot = leaf_node_value_mut(node, cursor.cell_num);
    value.serialize(val_slot);

    Ok(())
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
