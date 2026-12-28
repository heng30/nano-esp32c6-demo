//! 远端 blocklist 自动更新：HTTP/HTTPS GET、跟随重定向、校验并替换。
//!
//! TLS 走 `embedded-tls` 的 `UnsecureProvider`（blocklist 不保密，原版也 `setInsecure()`）。

use alloc::{format, string::String, string::ToString, vec, vec::Vec};
use core::net::{Ipv4Addr, SocketAddrV4};
use core::str::FromStr;

use defmt::{info, warn};
use embassy_net::{IpAddress, Stack, dns::DnsQueryType, tcp::TcpSocket};
use embassy_time::Duration;
use embedded_io_async::{Read, Write};
use embedded_tls::{Aes128GcmSha256, TlsConfig, TlsConnection, TlsContext, UnsecureProvider};
use esp_hal::rng::Rng;

use crate::{blocklist, state, storage};

/// 连接/TLS 超时。
const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);
/// TCP 收发缓冲。
const TCP_BUF: usize = 2048;
/// TLS 记录读缓冲（一条 TLS 记录最大 16640 字节）。
const TLS_READ_BUF: usize = 16640;
/// TLS 记录写缓冲。
const TLS_WRITE_BUF: usize = 4096;
/// 重定向最大跳数。
const MAX_REDIRECTS: u8 = 5;
/// 单块流式写盘大小。
const CHUNK: usize = 1024;

/// TLS 随机源：包装芯片 RNG。
struct TlsRng(Rng);

impl rand_core::RngCore for TlsRng {
    fn next_u32(&mut self) -> u32 {
        self.0.random()
    }

    fn next_u64(&mut self) -> u64 {
        (u64::from(self.next_u32()) << 32) | u64::from(self.next_u32())
    }

    fn fill_bytes(&mut self, dest: &mut [u8]) {
        self.0.read(dest);
    }

    fn try_fill_bytes(&mut self, dest: &mut [u8]) -> Result<(), rand_core::Error> {
        self.0.read(dest);
        Ok(())
    }
}

impl rand_core::CryptoRng for TlsRng {}

/// 拆好的 URL。
struct ParsedUrl {
    tls: bool,
    host: String,
    port: u16,
    path: String,
    authority: String,
}

fn parse_url(raw: &str) -> Result<ParsedUrl, String> {
    let raw = raw.trim();
    let (tls, rest) = if let Some(rest) = raw.strip_prefix("https://") {
        (true, rest)
    } else if let Some(rest) = raw.strip_prefix("http://") {
        (false, rest)
    } else {
        return Err(String::from("begin failed"));
    };
    let (authority, path) = match rest.find('/') {
        Some(index) => (&rest[..index], String::from(&rest[index..])),
        None => (rest, String::from("/")),
    };
    if authority.is_empty() {
        return Err(String::from("begin failed"));
    }
    let (host, port) = if let Some((host, port)) = authority.rsplit_once(':') {
        let port = port
            .parse::<u16>()
            .map_err(|_| String::from("begin failed"))?;
        (String::from(host), port)
    } else {
        (String::from(authority), if tls { 443 } else { 80 })
    };
    if host.is_empty() {
        return Err(String::from("begin failed"));
    }
    Ok(ParsedUrl {
        tls,
        host,
        port,
        path,
        authority: String::from(authority),
    })
}

/// 从重定向 Location 解析成新的完整 URL。
fn resolve_location(current: &ParsedUrl, location: &str) -> String {
    let location = location.trim();
    if location.starts_with("http://") || location.starts_with("https://") {
        return String::from(location);
    }
    let scheme = if current.tls { "https" } else { "http" };
    if let Some(path) = location.strip_prefix('/') {
        return format!("{scheme}://{}/{path}", current.authority);
    }
    format!("{scheme}://{}/{}", current.authority, location)
}

/// 残留字节 + 底层流的读取辅助。
struct Leftover {
    data: Vec<u8>,
    pos: usize,
}

impl Leftover {
    fn new() -> Self {
        Self {
            data: Vec::new(),
            pos: 0,
        }
    }

    fn extend(&mut self, bytes: &[u8]) {
        self.data.extend_from_slice(bytes);
    }

    fn available(&self) -> usize {
        self.data.len() - self.pos
    }

    fn take(&mut self, out: &mut [u8]) -> usize {
        let n = out.len().min(self.available());
        out[..n].copy_from_slice(&self.data[self.pos..self.pos + n]);
        self.pos += n;
        if self.pos == self.data.len() {
            self.data.clear();
            self.pos = 0;
        }
        n
    }
}

async fn read_more<R: Read>(
    reader: &mut R,
    leftover: &mut Leftover,
    buf: &mut [u8],
) -> Result<usize, ()> {
    let n = reader.read(buf).await.map_err(|_| ())?;
    if n > 0 {
        leftover.extend(&buf[..n]);
    }
    Ok(n)
}

async fn read_exact<R: Read>(
    reader: &mut R,
    leftover: &mut Leftover,
    mut out: &mut [u8],
) -> Result<(), ()> {
    let mut tmp = [0u8; 512];
    while !out.is_empty() {
        if leftover.available() > 0 {
            let n = leftover.take(out);
            out = &mut out[n..];
            continue;
        }
        let n = read_more(reader, leftover, &mut tmp).await?;
        if n == 0 {
            return Err(());
        }
    }
    Ok(())
}

async fn read_line<R: Read>(
    reader: &mut R,
    leftover: &mut Leftover,
    max: usize,
) -> Result<Vec<u8>, ()> {
    let mut tmp = [0u8; 256];
    loop {
        let available = &leftover.data[leftover.pos..];
        if let Some(index) = available.windows(2).position(|w| w == b"\r\n") {
            let line = available[..index].to_vec();
            leftover.pos += index + 2;
            if leftover.pos == leftover.data.len() {
                leftover.data.clear();
                leftover.pos = 0;
            }
            return Ok(line);
        }
        if leftover.available() > max {
            return Err(());
        }
        let n = read_more(reader, leftover, &mut tmp).await?;
        if n == 0 {
            return Err(());
        }
    }
}

/// 单次 HTTP(S) 请求结果。
enum Exchange {
    /// 200 且已保存 `/blocklist.new`：文件字节数与（已知的）Content-Length。
    Saved { bytes: u32, expected: Option<u32> },
    /// 3xx 重定向目标。
    Redirect(String),
}

/// 在一条已连好的字节流上发请求、解析响应并把 200 正文流式写入 `/blocklist.new`。
async fn exchange<R: Read + Write>(
    reader: &mut R,
    request: &[u8],
    leftover: &mut Leftover,
) -> Result<Exchange, String> {
    reader
        .write_all(request)
        .await
        .map_err(|_| String::from("send failed"))?;
    reader
        .flush()
        .await
        .map_err(|_| String::from("send failed"))?;

    // 按行读取响应头。
    let mut status = 0u16;
    let mut content_length: Option<u32> = None;
    let mut chunked = false;
    let mut location: Option<String> = None;
    let mut line_no = 0;
    loop {
        let line = read_line(reader, leftover, 8192)
            .await
            .map_err(|_| String::from("begin failed"))?;
        if line.is_empty() {
            break;
        }
        let text = String::from_utf8_lossy(&line);
        if line_no == 0 {
            let mut parts = text.split_whitespace();
            let _version = parts.next();
            status = parts
                .next()
                .and_then(|s| s.parse::<u16>().ok())
                .unwrap_or(0);
        } else if let Some((key, value)) = text.split_once(':') {
            let key = key.trim().to_ascii_lowercase();
            let value = value.trim();
            match key.as_str() {
                "content-length" => content_length = value.parse::<u32>().ok(),
                "transfer-encoding" => {
                    chunked = value.to_ascii_lowercase().contains("chunked");
                }
                "location" => location = Some(String::from(value)),
                _ => {}
            }
        }
        line_no += 1;
    }

    if (300..400).contains(&status) {
        let location = location.ok_or_else(|| String::from("bad redirect"))?;
        return Ok(Exchange::Redirect(location));
    }
    if status != 200 {
        return Err(format!("HTTP {}", status));
    }

    let Some(file) = storage::open_write(blocklist::NEW_BLOCKLIST_PATH) else {
        return Err(String::from("fs open failed"));
    };
    let mut total = 0u32;
    let mut buf = [0u8; CHUNK];
    if chunked {
        loop {
            let line = read_line(reader, leftover, 64)
                .await
                .map_err(|_| String::from("read failed"))?;
            let text = String::from_utf8_lossy(&line);
            let hex = text.split(';').next().unwrap_or("").trim();
            let size = u32::from_str_radix(hex, 16).map_err(|_| String::from("read failed"))?;
            if size == 0 {
                let _ = read_line(reader, leftover, 64).await;
                break;
            }
            let mut remaining = size;
            while remaining > 0 {
                let want = (remaining as usize).min(buf.len());
                read_exact(reader, leftover, &mut buf[..want])
                    .await
                    .map_err(|_| String::from("read failed"))?;
                if !storage::write_some(&file, &buf[..want]) {
                    return Err(String::from("fs write failed"));
                }
                total = total.wrapping_add(want as u32);
                remaining -= want as u32;
            }
            // 块尾 CRLF。
            let _ = read_line(reader, leftover, 16).await;
        }
    } else if let Some(len) = content_length {
        let mut remaining = len;
        while remaining > 0 {
            let want = (remaining as usize).min(buf.len());
            read_exact(reader, leftover, &mut buf[..want])
                .await
                .map_err(|_| String::from("truncated"))?;
            if !storage::write_some(&file, &buf[..want]) {
                return Err(String::from("fs write failed"));
            }
            total = total.wrapping_add(want as u32);
            remaining -= want as u32;
        }
    } else {
        loop {
            if leftover.available() > 0 {
                let n = leftover.take(&mut buf);
                if !storage::write_some(&file, &buf[..n]) {
                    return Err(String::from("fs write failed"));
                }
                total = total.wrapping_add(n as u32);
                continue;
            }
            let n = reader
                .read(&mut buf)
                .await
                .map_err(|_| String::from("read failed"))?;
            if n == 0 {
                break;
            }
            if !storage::write_some(&file, &buf[..n]) {
                return Err(String::from("fs write failed"));
            }
            total = total.wrapping_add(n as u32);
        }
    }
    let _ = file.close();
    Ok(Exchange::Saved {
        bytes: total,
        expected: if chunked { None } else { content_length },
    })
}

/// 走 HTTPS 请求一次。
async fn fetch_https(
    stack: Stack<'static>,
    url: &ParsedUrl,
    addr: Ipv4Addr,
    request: &[u8],
) -> Result<Exchange, String> {
    let mut rx_buf = vec![0u8; TCP_BUF];
    let mut tx_buf = vec![0u8; TCP_BUF];
    let mut socket = TcpSocket::new(stack, &mut rx_buf, &mut tx_buf);
    socket.set_timeout(Some(CONNECT_TIMEOUT));
    socket
        .connect(SocketAddrV4::new(addr, url.port))
        .await
        .map_err(|_| String::from("begin failed"))?;
    socket.set_timeout(Some(CONNECT_TIMEOUT));

    let mut tls_read = vec![0u8; TLS_READ_BUF];
    let mut tls_write = vec![0u8; TLS_WRITE_BUF];
    let mut tls = TlsConnection::new(socket, &mut tls_read, &mut tls_write);
    let config = TlsConfig::new().with_server_name(url.host.as_str());
    tls.open(TlsContext::new(
        &config,
        UnsecureProvider::new::<Aes128GcmSha256>(TlsRng(Rng::new())),
    ))
    .await
    .map_err(|_| String::from("tls failed"))?;
    let mut leftover = Leftover::new();
    exchange(&mut tls, request, &mut leftover).await
}

/// 走明文 HTTP 请求一次。
async fn fetch_http(
    stack: Stack<'static>,
    url: &ParsedUrl,
    addr: Ipv4Addr,
    request: &[u8],
) -> Result<Exchange, String> {
    let mut rx_buf = [0u8; TCP_BUF];
    let mut tx_buf = [0u8; TCP_BUF];
    let mut socket = TcpSocket::new(stack, &mut rx_buf, &mut tx_buf);
    socket.set_timeout(Some(CONNECT_TIMEOUT));
    socket
        .connect(SocketAddrV4::new(addr, url.port))
        .await
        .map_err(|_| String::from("begin failed"))?;
    let mut leftover = Leftover::new();
    exchange(&mut socket, request, &mut leftover).await
}

async fn resolve_host(stack: Stack<'static>, host: &str) -> Result<Ipv4Addr, String> {
    if let Ok(ip) = Ipv4Addr::from_str(host) {
        return Ok(ip);
    }
    let addresses = stack
        .dns_query(host, DnsQueryType::A)
        .await
        .map_err(|_| String::from("begin failed"))?;
    if let Some(IpAddress::Ipv4(ip)) = addresses.into_iter().next() {
        return Ok(ip);
    }
    Err(String::from("begin failed"))
}

/// 下载并替换 blocklist；返回域名数。更新状态同步写进运行时状态。
pub async fn fetch_blocklist(stack: Stack<'static>, raw_url: &str) -> Result<u32, String> {
    let raw_url = raw_url.trim();
    if raw_url.is_empty() {
        state::set_update_status("no url set");
        return Err(String::from("no url set"));
    }
    info!("remote: GET {}", raw_url);
    blocklist::discard_new();
    let mut current = raw_url.to_string();
    let mut result: Result<(u32, Option<u32>), String> = Err(String::from("begin failed"));
    for _ in 0..=MAX_REDIRECTS {
        let url = match parse_url(&current) {
            Ok(url) => url,
            Err(error) => {
                result = Err(error);
                break;
            }
        };
        let addr = match resolve_host(stack, &url.host).await {
            Ok(addr) => addr,
            Err(error) => {
                result = Err(error);
                break;
            }
        };
        let request = format!(
            "GET {} HTTP/1.1\r\nHost: {}\r\nUser-Agent: esp32c6-adblock/0.1\r\nAccept: */*\r\nConnection: close\r\n\r\n",
            url.path, url.authority
        );
        let exchange_result = if url.tls {
            fetch_https(stack, &url, addr, request.as_bytes()).await
        } else {
            fetch_http(stack, &url, addr, request.as_bytes()).await
        };
        match exchange_result {
            Ok(Exchange::Redirect(location)) => {
                current = resolve_location(&url, &location);
                info!("remote: redirect {}", current);
            }
            Ok(Exchange::Saved { bytes, expected }) => {
                result = Ok((bytes, expected));
                break;
            }
            Err(error) => {
                result = Err(error);
                break;
            }
        }
    }
    let outcome = match result {
        Ok((bytes, expected)) => {
            let expected_u32 = if bytes == 0 { None } else { expected };
            match blocklist::commit_new(expected_u32) {
                Ok(count) => {
                    let status = format!("ok: {} domains", count);
                    state::set_update_status(&status);
                    Ok(count)
                }
                Err(why) => {
                    let status = format!("rejected: {}", why);
                    state::set_update_status(&status);
                    Err(status)
                }
            }
        }
        Err(error) => {
            blocklist::discard_new();
            state::set_update_status(&error);
            Err(error)
        }
    };
    match &outcome {
        Ok(count) => info!("remote: ok {} domains", count),
        Err(error) => warn!("remote: {}", error.as_str()),
    }
    outcome
}
