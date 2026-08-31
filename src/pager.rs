use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;

use crate::btree::{PAGE_SIZE, TABLE_MAX_PAGES};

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
