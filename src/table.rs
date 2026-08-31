use std::io::{self, Write};
use std::path::Path;

use crate::btree::{
    LEAF_NODE_MAX_CELLS, initialize_leaf_node, leaf_node_insert, leaf_node_num_cells,
    print_leaf_node,
};
use crate::cursor::Cursor;
use crate::pager::Pager;
use crate::row::Row;

// -----------------------------------------------------------------------------
// Table（数据表与持久化连接）
// -----------------------------------------------------------------------------

/// 虚拟机执行错误
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExecuteError {
    /// 表已达到最大容量（单叶子节点 13 行）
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

    /// 获取底层 Pager 的只读引用
    pub fn pager(&self) -> &Pager {
        &self.pager
    }

    /// 获取底层 Pager 的可变引用
    pub fn pager_mut(&mut self) -> &mut Pager {
        &mut self.pager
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
