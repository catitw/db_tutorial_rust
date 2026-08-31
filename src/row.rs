use std::mem;

// -----------------------------------------------------------------------------
// 数据行与紧凑二进制内存布局常量
// -----------------------------------------------------------------------------

/// 用户名字段的最大字节长度
pub const COLUMN_USERNAME_SIZE: usize = 32;
/// 邮箱字段的最大字节长度
pub const COLUMN_EMAIL_SIZE: usize = 255;
/// ID 字段的字节大小（u32 占 4 字节）
pub const ID_SIZE: usize = mem::size_of::<u32>();
/// 单行紧凑序列化后的总字节大小：4 + 32 + 255 = 291 字节
pub const ROW_SIZE: usize = ID_SIZE + COLUMN_USERNAME_SIZE + COLUMN_EMAIL_SIZE;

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
