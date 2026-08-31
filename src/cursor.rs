use std::io;

use crate::btree::{leaf_node_num_cells, leaf_node_value, leaf_node_value_mut};
use crate::table::Table;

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
        let root_page_num = table.root_page_num();
        let root_node = table.pager_mut().get_page(root_page_num)?;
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
        let root_page_num = table.root_page_num();
        let root_node = table.pager_mut().get_page(root_page_num)?;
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
        let page = self.table.pager_mut().get_page(self.page_num)?;
        Ok(leaf_node_value(page, self.cell_num))
    }

    /// 获取当前游标所指向单元格的值可变字节切片（291 字节）
    pub fn value_mut(&mut self) -> io::Result<&mut [u8]> {
        let page = self.table.pager_mut().get_page(self.page_num)?;
        Ok(leaf_node_value_mut(page, self.cell_num))
    }

    /// 将游标前进到下一个单元格
    pub fn advance(&mut self) -> io::Result<()> {
        let page = self.table.pager_mut().get_page(self.page_num)?;
        let num_cells = leaf_node_num_cells(page) as usize;
        self.cell_num += 1;
        if self.cell_num >= num_cells {
            self.end_of_table = true;
        }
        Ok(())
    }
}
