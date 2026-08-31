use std::io::{self, Write};
use std::mem;

use crate::cursor::Cursor;
use crate::row::{ROW_SIZE, Row};
use crate::table::ExecuteError;

// -----------------------------------------------------------------------------
// B-Tree 节点类型与内存布局常量
// -----------------------------------------------------------------------------

/// 单页（Page）大小：4KB（与操作系统虚拟内存页大小对齐）
pub const PAGE_SIZE: usize = 4096;
/// 数据库表最大允许分配的页数
pub const TABLE_MAX_PAGES: usize = 100;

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
pub const NODE_TYPE_SIZE: usize = mem::size_of::<u8>();
/// 节点类型字段偏移量（0 字节）
pub const NODE_TYPE_OFFSET: usize = 0;
/// 根节点标志字段大小（1 字节）
pub const IS_ROOT_SIZE: usize = mem::size_of::<u8>();
/// 根节点标志字段偏移量（1 字节）
pub const IS_ROOT_OFFSET: usize = NODE_TYPE_SIZE;
/// 父节点指针（页号）字段大小（4 字节，u32）
pub const PARENT_POINTER_SIZE: usize = mem::size_of::<u32>();
/// 父节点指针字段偏移量（2 字节）
pub const PARENT_POINTER_OFFSET: usize = IS_ROOT_OFFSET + IS_ROOT_SIZE;
/// 通用节点头部总大小（6 字节）
pub const COMMON_NODE_HEADER_SIZE: usize = NODE_TYPE_SIZE + IS_ROOT_SIZE + PARENT_POINTER_SIZE;

// 叶子节点头部（Leaf Node Header Layout）
/// 单元格（Cell）数量字段大小（4 字节，u32）
pub const LEAF_NODE_NUM_CELLS_SIZE: usize = mem::size_of::<u32>();
/// 单元格数量字段偏移量（6 字节）
pub const LEAF_NODE_NUM_CELLS_OFFSET: usize = COMMON_NODE_HEADER_SIZE;
/// 叶子节点头部总大小（10 字节）
pub const LEAF_NODE_HEADER_SIZE: usize = COMMON_NODE_HEADER_SIZE + LEAF_NODE_NUM_CELLS_SIZE;

// 叶子节点主体（Leaf Node Body Layout）
/// 键（Key，即 ID）字段大小（4 字节，u32）
pub const LEAF_NODE_KEY_SIZE: usize = mem::size_of::<u32>();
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

/// 在叶子节点的指定游标位置插入键值对
pub fn leaf_node_insert(cursor: &mut Cursor, key: u32, value: &Row) -> Result<(), ExecuteError> {
    let node = cursor
        .table
        .pager_mut()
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
