//! CDC 串口上的文件传输协议（上位机是 `../mp3-desktop/`，两边常量一起改）。
//!
//! 一问一答的 ASCII 行，多字节文件名跟在行尾（所以文件名里可以有空格）：
//!
//! ```text
//! ls                    ->  D <size> <name> / F <size> <name> … 然后 OK <count>
//! cd <name> | cd .. | cd /
//!                       ->  OK
//! pwd                   ->  OK <path>
//! mkdir <name>          ->  OK
//! rm <name>             ->  OK
//! upload <name> <size>  ->  READY，之后跟 <size> 字节原始数据，收完回 OK
//! download <name>       ->  OK <size>，之后跟 <size> 字节原始数据
//! ```
//!
//! 出错一律回 `ERR <reason>`。

use defmt::{info, warn};
use embassy_futures::select::{Either, select};
use embassy_time::{Duration, Timer};
use embedded_io_async::{Read, Write};
use esp_hal::{Async, usb::usb_serial_jtag::UsbSerialJtag};
use static_cell::StaticCell;

use crate::{
    card::{self, Entry, NAME_LEN, Name},
    shared::Shared,
};

/// 串口读缓冲：一次 read 拿多少。
const BUF: usize = 4096;
/// 上传 / 下载一轮搬多少字节。
const BLOCK: usize = 4096;
/// 命令行缓冲长度。
const LINE_MAX: usize = 96;
/// 对端断开后隔多久再读。
const RETRY_MS: u64 = 200;
/// 上传时等一块数据的上限：主机掉线不会把链路卡死在这里。
const CHUNK_TIMEOUT: Duration = Duration::from_secs(5);
/// 在链路线程里跑一遍「建文件 → 写 4 KB → 关 → 删」，用来分离异步上下文与 CDC 的问题。
const LINK_PROBE: bool = false;

/// 串口读缓冲；放静态区——异步函数里的大数组会整个落进主任务的栈帧。
static IN_BUF: StaticCell<[u8; BUF]> = StaticCell::new();
/// 上传 / 下载的搬运缓冲（同上）。
static MOVE_BUF: Shared<[u8; BLOCK]> = Shared::new([0; BLOCK]);

/// 搬运缓冲；同一时刻只会有一条上传或下载在用。
fn move_buf() -> &'static mut [u8; BLOCK] {
    // SAFETY: 单线程，上传与下载不会并发。
    MOVE_BUF.with(|buf| unsafe { &mut *(buf as *mut [u8; BLOCK]) })
}

/// 一次上传 / 下载的进度，UI 的传输页读它。
#[derive(Clone, Copy, PartialEq)]
pub struct Progress {
    /// 文件名。
    pub name: Name,
    /// 是不是上传。
    pub up: bool,
    /// 已传字节。
    pub done: u32,
    /// 总字节。
    pub total: u32,
    /// 是否正在进行。
    pub active: bool,
}

impl Progress {
    /// 空闲。
    pub const IDLE: Self = Self {
        name: Name::EMPTY,
        up: false,
        done: 0,
        total: 0,
        active: false,
    };
}

/// 传输进度。
static PROGRESS: Shared<Progress> = Shared::new(Progress::IDLE);

/// 当前进度。
pub fn progress() -> Progress {
    PROGRESS.with(|progress| *progress)
}

/// 是不是正在传文件。
pub fn busy() -> bool {
    PROGRESS.with(|progress| progress.active)
}

/// 起一次传输，`up` 为真表示上传。
fn begin(name: Name, up: bool, total: u32) {
    PROGRESS.with(|progress| {
        *progress = Progress {
            name,
            up,
            done: 0,
            total,
            active: true,
        }
    });
}

/// 更新已传字节数。
fn sent(done: u32) {
    PROGRESS.with(|progress| progress.done = done);
}

/// 传输结束。
fn finish() {
    PROGRESS.with(|progress| *progress = Progress::IDLE);
}

/// 带缓冲的串口读端。
struct In<'a> {
    /// CDC 端口，读和写都走它。
    port: &'a mut UsbSerialJtag<'static, Async>,
    /// 读缓冲。
    buf: &'static mut [u8; BUF],
    /// 缓冲里有效字节数。
    len: usize,
    /// 下一次从缓冲的哪里读。
    pos: usize,
}

impl In<'_> {
    /// 再读一块进来。
    async fn fill(&mut self) -> Result<(), ()> {
        let n = self.port.read(&mut self.buf[..]).await.map_err(|_| ())?;
        if n == 0 {
            return Err(());
        }
        self.len = n;
        self.pos = 0;
        Ok(())
    }

    /// 丢到下一个字节边界。
    fn reset(&mut self) {
        self.len = 0;
        self.pos = 0;
    }

    /// 读一个字节。
    async fn byte(&mut self) -> Result<u8, ()> {
        if self.pos >= self.len {
            self.fill().await?;
        }
        let byte = self.buf[self.pos];
        self.pos += 1;
        Ok(byte)
    }

    /// 读一行（去掉 `\r`），返回长度；超长部分丢掉。
    async fn line(&mut self, out: &mut [u8; LINE_MAX]) -> Result<usize, ()> {
        let mut len = 0;
        loop {
            let byte = self.byte().await?;
            match byte {
                b'\n' => return Ok(len),
                b'\r' => {}
                _ => {
                    if len < out.len() {
                        out[len] = byte;
                        len += 1;
                    }
                }
            }
        }
    }

    /// 把 `dst` 读满。
    async fn read_full(&mut self, dst: &mut [u8]) -> Result<(), ()> {
        let mut done = 0;
        while done < dst.len() {
            if self.pos >= self.len {
                self.fill().await?;
            }
            let n = (self.len - self.pos).min(dst.len() - done);
            dst[done..done + n].copy_from_slice(&self.buf[self.pos..self.pos + n]);
            self.pos += n;
            done += n;
        }
        Ok(())
    }

    /// 写一段字节。
    async fn send(&mut self, bytes: &[u8]) -> Result<(), ()> {
        self.port.write_all(bytes).await.map_err(|_| ())
    }

    /// 回一条成功应答（不带参数）。
    async fn ok(&mut self) -> Result<(), ()> {
        self.send(b"OK\n").await
    }

    /// 回一条错误应答。
    async fn error(&mut self, reason: &str) -> Result<(), ()> {
        let mut buf = [0u8; 96];
        let text = card::fmt_str(&mut buf, format_args!("ERR {}", reason));
        self.send(text.as_bytes()).await?;
        self.send(b"\n").await
    }
}

/// 在链路线程里走一遍文件写入，结果打到 RTT。
fn probe() {
    let Some(name) = card::valid_name("PROBE.MP3") else {
        return;
    };
    info!("link probe: create");
    let Ok(file) = card::create(name) else {
        warn!("link probe: create failed");
        return;
    };
    let data = [0x5Au8; 4096];
    info!("link probe: write");
    let written = card::write(&file, &data).is_ok();
    info!("link probe: write ok={}", written);
    let closed = card::close(file).is_ok();
    info!("link probe: close ok={}", closed);
    let removed = card::remove("PROBE.MP3").is_ok();
    info!("link probe: remove ok={}", removed);
}

/// 串口服务：一条命令一条应答，链路断了就清掉半截缓冲重来。
pub async fn serve(port: &mut UsbSerialJtag<'static, Async>) -> ! {
    let mut input = In {
        port,
        buf: IN_BUF.init([0; BUF]),
        len: 0,
        pos: 0,
    };
    let mut line = [0u8; LINE_MAX];
    info!("cdc link ready");
    if LINK_PROBE {
        probe();
    }
    loop {
        match input.line(&mut line).await {
            Ok(len) => {
                let text = core::str::from_utf8(&line[..len]).unwrap_or("");
                if let Err(()) = handle(&mut input, text).await {
                    warn!("cdc link dropped");
                    finish();
                    input.reset();
                    Timer::after(Duration::from_millis(RETRY_MS)).await;
                }
            }
            Err(()) => {
                input.reset();
                Timer::after(Duration::from_millis(RETRY_MS)).await;
            }
        }
    }
}

/// 分发一条命令。
async fn handle(input: &mut In<'_>, text: &str) -> Result<(), ()> {
    let text = text.trim();
    let (command, rest) = match text.find(' ') {
        Some(index) => (&text[..index], text[index + 1..].trim_start()),
        None => (text, ""),
    };
    match command {
        "ls" => list(input).await,
        "cd" => change_dir(input, rest).await,
        "pwd" => {
            let mut buf = [0u8; 128];
            let path = card::path_str(&mut buf);
            let mut reply = [0u8; 132];
            let text = card::fmt_str(&mut reply, format_args!("OK {}", path));
            input.send(text.as_bytes()).await?;
            input.send(b"\n").await
        }
        "rm" => remove(input, rest).await,
        "mkdir" => make_dir(input, rest).await,
        "upload" => upload(input, rest).await,
        "download" => download(input, rest).await,
        "" => input.error("empty command").await,
        other => {
            warn!("unknown command: {}", other);
            input.error("unknown command").await
        }
    }
}

/// 列当前目录。
async fn list(input: &mut In<'_>) -> Result<(), ()> {
    let mut entries = [Entry::EMPTY; card::MAX_ENTRIES];
    let count = card::scan(&mut entries);
    for entry in &entries[..count] {
        let mut buf = [0u8; NAME_LEN + 32];
        let text = card::fmt_str(
            &mut buf,
            format_args!(
                "{} {} {}",
                if entry.dir { 'D' } else { 'F' },
                entry.size,
                Name::from_short(&entry.name).as_str()
            ),
        );
        input.send(text.as_bytes()).await?;
        input.send(b"\n").await?;
    }
    let mut buf = [0u8; 32];
    let text = card::fmt_str(&mut buf, format_args!("OK {}", count));
    input.send(text.as_bytes()).await?;
    input.send(b"\n").await
}

/// 切目录。
async fn change_dir(input: &mut In<'_>, rest: &str) -> Result<(), ()> {
    match rest {
        "" | "." => input.ok().await,
        ".." => {
            card::leave();
            input.ok().await
        }
        "/" => {
            card::reset_path();
            input.ok().await
        }
        name => match card::enter(name) {
            Ok(()) => input.ok().await,
            Err(reason) => input.error(reason).await,
        },
    }
}

/// 删文件。
async fn remove(input: &mut In<'_>, rest: &str) -> Result<(), ()> {
    if rest.is_empty() {
        return input.error("usage: rm <name>").await;
    }
    match card::remove(rest) {
        Ok(()) => input.ok().await,
        Err(reason) => input.error(reason).await,
    }
}

/// 建子目录。
async fn make_dir(input: &mut In<'_>, rest: &str) -> Result<(), ()> {
    if rest.is_empty() {
        return input.error("usage: mkdir <name>").await;
    }
    match card::make_dir(rest) {
        Ok(()) => input.ok().await,
        Err(reason) => input.error(reason).await,
    }
}

/// 收一个文件：先回 `READY`，再吃掉 `size` 字节。
async fn upload(input: &mut In<'_>, rest: &str) -> Result<(), ()> {
    let Some((name, size)) = rest.rsplit_once(' ') else {
        return input.error("usage: upload <name> <size>").await;
    };
    let name = name.trim();
    let Ok(size) = size.trim().parse::<u32>() else {
        return input.error("bad size").await;
    };
    let Some(short) = card::valid_name(name) else {
        return input.error("bad name (8.3 only)").await;
    };
    let file = match card::create(short) {
        Ok(file) => file,
        Err(reason) => return input.error(reason).await,
    };
    begin(Name::from_short(&short), true, size);
    // 逐块放行：主机收到 `RDY` 才发下一块，块大小写进 `READY`（CDC 的 RX FIFO 很小，
    // 一次性灌几百 KB 会溢出丢字节，板子就永远等不满 size）
    let mut ready = [0u8; 24];
    let ready_text = card::fmt_str(&mut ready, format_args!("READY {}\n", BLOCK));
    input.send(ready_text.as_bytes()).await?;

    let buf = move_buf();
    let mut done = 0u32;
    let mut line = [0u8; LINE_MAX];
    while done < size {
        let want = ((size - done) as usize).min(BLOCK);
        // 主机每块先发 `DATA <n>`，再跟 n 字节；板子落盘后回 OK
        let read = select(input.line(&mut line), Timer::after(CHUNK_TIMEOUT));
        let len = match read.await {
            Either::First(Ok(len)) => len,
            _ => {
                warn!("upload: no chunk header");
                finish();
                let _ = card::close(file);
                let _ = card::remove(name);
                return input.error("upload timeout").await;
            }
        };
        let text = core::str::from_utf8(&line[..len]).unwrap_or("");
        let Some(n) = text
            .strip_prefix("DATA ")
            .and_then(|size| size.trim().parse::<usize>().ok())
        else {
            warn!("upload: bad chunk header");
            finish();
            let _ = card::close(file);
            let _ = card::remove(name);
            return input.error("bad chunk").await;
        };
        if n != want {
            warn!("upload: chunk size {} not {}", n, want);
            finish();
            let _ = card::close(file);
            let _ = card::remove(name);
            return input.error("bad chunk size").await;
        }
        let read = select(
            input.read_full(&mut buf[..want]),
            Timer::after(CHUNK_TIMEOUT),
        );
        if !matches!(read.await, Either::First(Ok(()))) {
            warn!("upload: chunk data timed out");
            finish();
            let _ = card::close(file);
            let _ = card::remove(name);
            return input.error("upload timeout").await;
        }
        if let Err(reason) = card::write(&file, &buf[..want]) {
            finish();
            let _ = card::close(file);
            let _ = card::remove(name);
            return input.error(reason).await;
        }
        done += want as u32;
        sent(done);
        input.send(b"OK\n").await?;
    }
    finish();
    let result = card::close(file);
    card::dirty();
    match result {
        Ok(()) => {
            info!("uploaded {} ({} bytes)", name, size);
            input.ok().await
        }
        Err(reason) => input.error(reason).await,
    }
}

/// 发一个文件：先回 `OK <size>`，再吐字节。
async fn download(input: &mut In<'_>, rest: &str) -> Result<(), ()> {
    if rest.is_empty() {
        return input.error("usage: download <name>").await;
    }
    let Some(short) = card::valid_name(rest) else {
        return input.error("bad name (8.3 only)").await;
    };
    let file = match card::open(short) {
        Ok(file) => file,
        Err(reason) => return input.error(reason).await,
    };
    let size = card::size(&file);
    let mut buf = [0u8; 32];
    let text = card::fmt_str(&mut buf, format_args!("OK {}", size));
    input.send(text.as_bytes()).await?;
    input.send(b"\n").await?;

    begin(Name::from_short(&short), false, size);
    let buf = move_buf();
    let mut done = 0u32;
    loop {
        let n = match card::read(&file, &mut buf[..]) {
            Ok(0) => break,
            Ok(n) => n,
            Err(reason) => {
                finish();
                let _ = card::close(file);
                return input.error(reason).await;
            }
        };
        if input.send(&buf[..n]).await.is_err() {
            finish();
            let _ = card::close(file);
            return Err(());
        }
        done += n as u32;
        sent(done);
    }
    finish();
    let _ = card::close(file);
    info!("downloaded {} ({} bytes)", rest, done);
    Ok(())
}
