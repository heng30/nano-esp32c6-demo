//! 与固件 `ssd1306-oled-spi-kkui-mp3/src/link.rs` 一一对应的行协议客户端。
//!
//! ```text
//! ls                    ->  D <size> <name> / F <size> <name> … 然后 OK <count>
//! cd <name> | cd .. | cd /
//!                       ->  OK
//! pwd                   ->  OK <path>
//! rm <name>             ->  OK（文件或空目录，非空目录回 ERR）
//! mkdir <name>          ->  OK
//! upload <name> <size>  ->  READY，之后跟 <size> 字节原始数据，收完回 OK
//! download <name>       ->  OK <size>，之后跟 <size> 字节原始数据
//! ```
//!
//! 出错一律回 `ERR <reason>`。

use std::{
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
    time::Duration,
};

use serialport::SerialPort;

/// 串口读超时：一条命令的应答不该比这更慢（上传一块几 KB 也就几十毫秒）。
const TIMEOUT: Duration = Duration::from_secs(10);
/// 一次搬多少字节。
const BLOCK: usize = 64 * 1024;
/// 等应答时最多跳过多少条非协议行：板子上电会把 ROM 横幅漏进 CDC。
const NOISE_LINES: usize = 8;

/// 一条链路。
pub struct Link {
    /// 串口。
    port: Box<dyn SerialPort>,
    /// 读缓冲。
    buf: Vec<u8>,
    /// 缓冲里有效字节数。
    len: usize,
    /// 缓冲里下一个未消费的字节。
    pos: usize,
}

impl Link {
    /// 打开串口；`path` 为 `None` 时取第一个可用串口。
    pub fn open(path: Option<&str>, baud: u32) -> Result<Self, String> {
        let path = match path {
            Some(path) => path.to_string(),
            None => detect_port()?,
        };
        let port = serialport::new(&path, baud)
            .timeout(TIMEOUT)
            .open()
            .map_err(|error| format!("cannot open {path}: {error}"))?;
        Ok(Self {
            port,
            buf: vec![0; BLOCK],
            len: 0,
            pos: 0,
        })
    }

    /// 发一行。
    fn send(&mut self, text: &str) -> Result<(), String> {
        self.port
            .write_all(text.as_bytes())
            .and_then(|()| self.port.write_all(b"\n"))
            .and_then(|()| self.port.flush())
            .map_err(|error| format!("write failed: {error}"))
    }

    /// 再读一块进来。
    fn fill(&mut self) -> Result<(), String> {
        let n = self
            .port
            .read(&mut self.buf)
            .map_err(|error| format!("read failed: {error}"))?;
        if n == 0 {
            return Err("board closed the link".to_string());
        }
        self.len = n;
        self.pos = 0;
        Ok(())
    }

    /// 收一个字节。
    fn byte(&mut self) -> Result<u8, String> {
        if self.pos >= self.len {
            self.fill()?;
        }
        let byte = self.buf[self.pos];
        self.pos += 1;
        Ok(byte)
    }

    /// 收一行（去掉行尾）。
    fn line(&mut self) -> Result<String, String> {
        let mut line = Vec::new();
        loop {
            match self.byte()? {
                b'\n' => return Ok(String::from_utf8_lossy(&line).trim_end().to_string()),
                byte => line.push(byte),
            }
        }
    }

    /// 收一条协议应答，跳过板子上电时漏出来的非协议行（ROM 横幅）。
    ///
    /// `RDY` 也是协议行：上传时分块放行靠它，不能当噪声丢掉。
    fn reply_line(&mut self) -> Result<String, String> {
        for _ in 0..NOISE_LINES {
            let line = self.line()?;
            if line.starts_with("OK")
                || line.starts_with("ERR")
                || line.starts_with("READY")
                || line.starts_with("RDY")
            {
                return Ok(line);
            }
        }
        Err("board sent no reply".to_string())
    }

    /// 发一条命令并取一条应答，`ERR` 转成错误。
    fn command(&mut self, text: &str) -> Result<String, String> {
        self.send(text)?;
        let line = self.reply_line()?;
        if let Some(reason) = line.strip_prefix("ERR ") {
            return Err(reason.to_string());
        }
        Ok(line.strip_prefix("OK").map(str::to_string).unwrap_or(line))
    }

    /// 读满 `dst`。
    fn read_full(&mut self, dst: &mut [u8]) -> Result<(), String> {
        let mut done = 0;
        while done < dst.len() {
            if self.pos >= self.len {
                self.fill()?;
            }
            let n = (self.len - self.pos).min(dst.len() - done);
            dst[done..done + n].copy_from_slice(&self.buf[self.pos..self.pos + n]);
            self.pos += n;
            done += n;
        }
        Ok(())
    }

    /// 列目录。
    pub fn ls(&mut self) -> Result<(), String> {
        self.send("ls")?;
        loop {
            let line = self.line()?;
            if let Some(rest) = line.strip_prefix("OK ") {
                println!("{} entries", rest);
                return Ok(());
            }
            if let Some(reason) = line.strip_prefix("ERR ") {
                return Err(reason.to_string());
            }
            // 只认 `D <size> <name>` / `F <size> <name>`，其余（ROM 横幅之类）丢掉
            if line.starts_with("D ") || line.starts_with("F ") {
                println!("{line}");
            }
        }
    }

    /// 切目录。
    pub fn cd(&mut self, target: &str) -> Result<(), String> {
        self.command(&format!("cd {target}"))?;
        Ok(())
    }

    /// 打印板子上的当前路径。
    pub fn pwd(&mut self) -> Result<String, String> {
        self.command("pwd")
    }

    /// 删文件或空目录。
    pub fn rm(&mut self, name: &str) -> Result<(), String> {
        self.command(&format!("rm {name}"))?;
        Ok(())
    }

    /// 建子目录。
    pub fn mkdir(&mut self, name: &str) -> Result<(), String> {
        self.command(&format!("mkdir {name}"))?;
        Ok(())
    }

    /// 上传一个本地文件；`remote` 缺省把本地文件名压成 8.3 短名。
    pub fn upload(&mut self, local: &Path, remote: Option<&str>) -> Result<(), String> {
        let name = match remote {
            Some(name) => name.to_string(),
            None => short_name(local)?,
        };
        let size = fs::metadata(local)
            .map_err(|error| format!("cannot stat {}: {error}", local.display()))?
            .len();
        let mut file = File::open(local)
            .map_err(|error| format!("cannot open {}: {error}", local.display()))?;

        self.send(&format!("upload {name} {size}"))?;
        let reply = self.reply_line()?;
        if let Some(reason) = reply.strip_prefix("ERR ") {
            return Err(reason.to_string());
        }
        // `READY <块大小>`：之后主机每收到一个 `RDY` 才发一块
        let chunk = reply
            .strip_prefix("READY ")
            .and_then(|text| text.trim().parse::<usize>().ok())
            .unwrap_or(BLOCK)
            .clamp(512, BLOCK);

        let mut buf = vec![0u8; chunk];
        let mut done = 0u64;
        while done < size {
            let want = ((size - done) as usize).min(chunk);
            let mut filled = 0;
            while filled < want {
                let n = file
                    .read(&mut buf[filled..want])
                    .map_err(|error| format!("read {} failed: {error}", local.display()))?;
                if n == 0 {
                    return Err(format!("{} ended early", local.display()));
                }
                filled += n;
            }
            // 每块先报长度再发数据，板子落盘后回 OK；这样不会一次性灌爆 CDC
            self.send(&format!("DATA {want}"))?;
            self.port
                .write_all(&buf[..want])
                .map_err(|error| format!("write failed: {error}"))?;
            self.port
                .flush()
                .map_err(|error| format!("flush failed: {error}"))?;
            let ack = self.reply_line()?;
            if let Some(reason) = ack.strip_prefix("ERR ") {
                return Err(reason.to_string());
            }
            if ack != "OK" {
                return Err(format!("unexpected reply after chunk: {ack}"));
            }
            done += want as u64;
            progress("upload", &name, done, size);
        }
        let reply = self.reply_line()?;
        if let Some(reason) = reply.strip_prefix("ERR ") {
            return Err(reason.to_string());
        }
        eprintln!();
        println!("uploaded {name} ({size} bytes)");
        Ok(())
    }

    /// 下载一个文件；`local` 缺省用板子上的文件名。
    pub fn download(&mut self, remote: &str, local: Option<&Path>) -> Result<(), String> {
        let path = match local {
            Some(path) => path.to_path_buf(),
            None => PathBuf::from(remote.rsplit('/').next().unwrap_or(remote)),
        };
        self.send(&format!("download {remote}"))?;
        let reply = self.reply_line()?;
        if let Some(reason) = reply.strip_prefix("ERR ") {
            return Err(reason.to_string());
        }
        let size: u64 = reply
            .strip_prefix("OK ")
            .unwrap_or(&reply)
            .trim()
            .parse()
            .map_err(|_| format!("bad size in reply: {reply}"))?;

        let mut file = File::create(&path)
            .map_err(|error| format!("cannot create {}: {error}", path.display()))?;
        let mut buf = vec![0u8; BLOCK];
        let mut done = 0u64;
        while done < size {
            let n = ((size - done) as usize).min(BLOCK);
            self.read_full(&mut buf[..n])?;
            file.write_all(&buf[..n])
                .map_err(|error| format!("write {} failed: {error}", path.display()))?;
            done += n as u64;
            progress("download", remote, done, size);
        }
        eprintln!();
        println!("downloaded {remote} -> {} ({size} bytes)", path.display());
        Ok(())
    }
}

/// 把本地文件名压成 8.3 短名：大写，主体 ≤8、扩展名 ≤3，非法字符换 `_`。
///
/// 板子那一侧的 `embedded-sdmmc` 只认短名，长名会直接被它拒掉。
fn short_name(path: &Path) -> Result<String, String> {
    let file = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| format!("{} has no file name", path.display()))?;
    let (base, extension) = match file.rfind('.') {
        Some(dot) => (&file[..dot], &file[dot + 1..]),
        None => (file, ""),
    };
    let clean = |text: &str, max: usize| -> String {
        text.chars()
            .filter(|ch| ch.is_ascii_alphanumeric() || "_-$~!#%&'()@^`{}".contains(*ch))
            .map(|ch| ch.to_ascii_uppercase())
            .take(max)
            .collect()
    };
    let base = clean(base, 8);
    let extension = clean(extension, 3);
    let base = if base.is_empty() {
        "TRACK".to_string()
    } else {
        base
    };
    Ok(if extension.is_empty() {
        base
    } else {
        format!("{base}.{extension}")
    })
}

/// 打一行进度（写 stderr，不污染标准输出）。
fn progress(what: &str, name: &str, done: u64, total: u64) {
    let permille = if total == 0 {
        1000
    } else {
        (done * 1000 / total).min(1000)
    };
    let filled = (permille / 50) as usize;
    let bar: String = (0..20)
        .map(|index| if index < filled { '#' } else { '.' })
        .collect();
    eprint!("\r{what} {name} [{bar}] {:>3}%", permille / 10);
}

/// 自动挑串口：优先 USB 设备。
fn detect_port() -> Result<String, String> {
    let ports =
        serialport::available_ports().map_err(|error| format!("cannot list ports: {error}"))?;
    let usb = ports
        .iter()
        .find(|port| matches!(port.port_type, serialport::SerialPortType::UsbPort(_)))
        .or_else(|| ports.first());
    match usb {
        Some(port) => Ok(port.port_name.clone()),
        None => Err("no serial port found, pass --port".to_string()),
    }
}
