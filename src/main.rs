use db_tutorial_rust::Repl;
use std::env;
use std::io;
use std::process;

/// 数据库 CLI 入口点
///
/// 校验命令行参数是否包含数据库文件路径，打开持久化数据库表并驱动 REPL 运行。
fn main() -> io::Result<()> {
    let args: Vec<String> = env::args().collect();
    if args.len() < 2 {
        println!("Must supply a database filename.");
        process::exit(1);
    }

    let filename = &args[1];
    let stdin = io::stdin().lock();
    let stdout = io::stdout();
    let mut repl = Repl::open(filename)?;
    repl.run(stdin, stdout)
}
