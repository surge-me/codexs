//! codexs：Codex 客户端设置控制台（CLI 入口；逻辑在 codexs-ctl 库，供 codexs-ui 复用）。

use std::process::ExitCode;

use clap::Parser;
use codexs_ctl::Cli;

fn main() -> ExitCode {
    let cli = Cli::parse();
    match codexs_ctl::commands::run(cli) {
        Ok(code) => ExitCode::from(code),
        Err(err) => {
            eprintln!("错误：{err}");
            ExitCode::from(err.exit_code())
        }
    }
}
