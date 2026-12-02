//! SSD1306 MP3 播放器的上位机：通过 USB CDC 给板子传文件、列目录、删文件。
//!
//! 两种用法：给一条命令直接执行（`mp3-desktop upload song.mp3`），或者进 REPL
//! （`mp3-desktop`）一行一条命令。板子那一侧的协议见固件 `src/link.rs`。

mod link;

use std::{
    io::{self, BufRead, Write},
    path::Path,
};

use clap::Parser;
use link::Link;

/// 默认波特率：原生 USB CDC 链路会忽略它，只有连 UART 时才需要改。
const DEFAULT_BAUD: u32 = 115_200;

/// SSD1306 MP3 播放器的上位机。
#[derive(Parser)]
#[command(version, about)]
struct Args {
    /// 串口设备（如 /dev/ttyACM0）；缺省自动挑第一个 USB 串口
    #[arg(short, long)]
    port: Option<String>,

    /// 波特率（原生 USB CDC 链路会忽略）
    #[arg(short, long, default_value_t = DEFAULT_BAUD)]
    baud: u32,

    /// 要给的一条命令：ls / cd / pwd / rm / mkdir / upload / download；不给就进 REPL
    #[arg(trailing_var_arg = true)]
    command: Vec<String>,
}

fn main() {
    let args = Args::parse();
    let mut link = match Link::open(args.port.as_deref(), args.baud) {
        Ok(link) => link,
        Err(error) => {
            eprintln!("error: {error}");
            std::process::exit(1);
        }
    };

    if args.command.is_empty() {
        repl(&mut link);
        return;
    }
    let line = args.command.join(" ");
    if let Err(error) = execute(&mut link, &line) {
        eprintln!("error: {error}");
        std::process::exit(1);
    }
}

/// REPL：一行一条命令，`quit` 退出。
fn repl(link: &mut Link) {
    let stdin = io::stdin();
    loop {
        print!("mp3> ");
        let _ = io::stdout().flush();
        let mut line = String::new();
        match stdin.lock().read_line(&mut line) {
            Ok(0) => break,
            Ok(_) => {}
            Err(error) => {
                eprintln!("error: {error}");
                break;
            }
        }
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        match execute(link, line) {
            Ok(true) => {}
            Ok(false) => break,
            Err(error) => eprintln!("error: {error}"),
        }
    }
}

/// 执行一行命令；返回 `false` 表示该退出了。
fn execute(link: &mut Link, line: &str) -> Result<bool, String> {
    let (command, rest) = match line.split_once(char::is_whitespace) {
        Some((command, rest)) => (command, rest.trim()),
        None => (line, ""),
    };
    match command {
        "ls" => link.ls().map(|()| true),
        "pwd" => link.pwd().map(|path| {
            println!("{path}");
            true
        }),
        "cd" => {
            if rest.is_empty() {
                return Err("usage: cd <name> | cd .. | cd /".to_string());
            }
            link.cd(rest).map(|()| true)
        }
        "rm" => {
            if rest.is_empty() {
                return Err("usage: rm <name>".to_string());
            }
            link.rm(rest).map(|()| true)
        }
        "mkdir" => {
            if rest.is_empty() {
                return Err("usage: mkdir <name>".to_string());
            }
            link.mkdir(rest).map(|()| true)
        }
        "upload" => {
            let (local, remote) = split_local(rest).ok_or("usage: upload <local> [remote]")?;
            link.upload(Path::new(local), remote).map(|()| true)
        }
        "download" => {
            let (remote, local) = split_local(rest).ok_or("usage: download <remote> [local]")?;
            let local = local.map(Path::new);
            link.download(remote, local).map(|()| true)
        }
        "help" | "?" => {
            println!(
                "ls | cd <name> | pwd | rm <name> | mkdir <name> | upload <local> [remote] | \
download <remote> [local] | quit"
            );
            Ok(true)
        }
        "quit" | "exit" => Ok(false),
        other => Err(format!("unknown command: {other}")),
    }
}

/// 第一个词与剩下的部分：`upload a.mp3 My Song.mp3` 拆成 (`a.mp3`, Some(`My Song.mp3`))。
fn split_local(rest: &str) -> Option<(&str, Option<&str>)> {
    let rest = rest.trim();
    if rest.is_empty() {
        return None;
    }
    match rest.split_once(char::is_whitespace) {
        Some((first, tail)) => {
            let tail = tail.trim();
            Some((first, if tail.is_empty() { None } else { Some(tail) }))
        }
        None => Some((rest, None)),
    }
}

#[cfg(test)]
mod tests {
    use super::split_local;

    #[test]
    fn splits_local_and_remote() {
        assert_eq!(split_local("a.mp3"), Some(("a.mp3", None)));
        assert_eq!(
            split_local("a.mp3 My Song.mp3"),
            Some(("a.mp3", Some("My Song.mp3")))
        );
        assert_eq!(split_local("   "), None);
    }
}
