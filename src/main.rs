use db_tutorial_rust::Repl;
use std::io;

/// 数据库 CLI 入口点
///
/// 锁定标准输入 `stdin` 获取高效缓冲读取器，并连接标准输出 `stdout` 启动 REPL。
fn main() -> io::Result<()> {
    let stdin = io::stdin().lock();
    let stdout = io::stdout();
    let mut repl = Repl::new();
    repl.run(stdin, stdout)
}
