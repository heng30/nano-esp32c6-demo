//! 内置 HTTP 服务：网页仪表盘（端口 80）与配网 captive portal。
//!
//! 手写最小 HTTP/1.1 解析（与仓内其它例程一致，不引 HTTP 库）：单连接单请求、
//! 响应后关闭；multipart 上传按块流式处理，不把整份 blocklist/固件放进内存。

use alloc::{format, string::String, string::ToString, vec::Vec};
use core::net::Ipv4Addr;
use core::str::FromStr;

use defmt::{info, warn};
use embassy_futures::select::{Either, select};
use embassy_net::{IpListenEndpoint, Stack, tcp::TcpSocket};
use embassy_time::{Duration, Timer};
use embedded_io_async::Write;

use crate::{blocklist, ota, remote, state, storage, wifi};

/// 网页仪表盘 HTML。
const PAGE: &str = include_str!("page.html");
/// HTTP 监听端口。
const PORT: u16 = 80;
/// 请求头最大字节数。
const HEADER_MAX: usize = 8192;
/// 请求体预读缓冲（与头同一次 read 读进来的部分）。
const BODY_PREFIX_MAX: usize = 2048;
/// 一条连接的空闲超时。
const IDLE_TIMEOUT: Duration = Duration::from_secs(30);
/// 表单小请求体上限。
const FORM_MAX: usize = 512;

/// 解析后的请求。
struct Request {
    method: String,
    path: String,
    query: String,
    content_length: u32,
    content_type: Option<String>,
    authorization: Option<String>,
    csrf: Option<String>,
    body_prefix: Vec<u8>,
}

/// 已解析请求剩下的请求体流。
struct Body<'a, 'b> {
    socket: &'a mut TcpSocket<'b>,
    prefix: Vec<u8>,
    pos: usize,
    remaining: u32,
}

impl<'a, 'b> Body<'a, 'b> {
    fn new(socket: &'a mut TcpSocket<'b>, prefix: Vec<u8>, content_length: u32) -> Self {
        let remaining = content_length.saturating_sub(prefix.len() as u32);
        Self {
            socket,
            prefix,
            pos: 0,
            remaining,
        }
    }

    async fn read(&mut self, out: &mut [u8]) -> usize {
        if self.pos < self.prefix.len() {
            let n = (self.prefix.len() - self.pos).min(out.len());
            out[..n].copy_from_slice(&self.prefix[self.pos..self.pos + n]);
            self.pos += n;
            return n;
        }
        if self.remaining == 0 {
            return 0;
        }
        let want = (out.len() as u32).min(self.remaining) as usize;
        match self.socket.read(&mut out[..want]).await {
            Ok(n) => {
                self.remaining = self.remaining.saturating_sub(n as u32);
                n
            }
            Err(_) => 0,
        }
    }
}

/// 上传目标：blocklist 文件或 OTA flash 写入器。
enum UploadTarget<'a> {
    File(&'a storage::FsFile),
    Ota(&'a mut ota::OtaWriter),
}

impl UploadTarget<'_> {
    fn write(&mut self, data: &[u8]) -> Result<(), String> {
        match self {
            UploadTarget::File(file) => {
                if storage::write_some(file, data) {
                    Ok(())
                } else {
                    Err(String::from("fs write failed"))
                }
            }
            UploadTarget::Ota(writer) => writer.write(data).map_err(String::from),
        }
    }
}

/// 读取请求头并解析；返回 `None` 表示连接应关闭。
async fn read_request(socket: &mut TcpSocket<'_>) -> Option<Request> {
    let mut buf = Vec::new();
    let mut tmp = [0u8; 512];
    let header_end;
    loop {
        match socket.read(&mut tmp).await {
            Ok(0) => return None,
            Ok(n) => buf.extend_from_slice(&tmp[..n]),
            Err(_) => return None,
        }
        if let Some(index) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            header_end = index + 4;
            break;
        }
        if buf.len() > HEADER_MAX {
            return None;
        }
    }
    let header_text = String::from_utf8_lossy(&buf[..header_end - 4]);
    let mut lines = header_text.lines();
    let first = lines.next()?;
    let mut parts = first.split_whitespace();
    let method = String::from(parts.next()?);
    let target = parts.next().unwrap_or("/");
    let (path, query) = match target.split_once('?') {
        Some((path, query)) => (String::from(path), String::from(query)),
        None => (String::from(target), String::new()),
    };
    let mut content_length = 0u32;
    let mut content_type = None;
    let mut authorization = None;
    let mut csrf = None;
    for line in lines {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let key = key.trim().to_ascii_lowercase();
        let value = value.trim();
        match key.as_str() {
            "content-length" => content_length = value.parse::<u32>().unwrap_or(0),
            "content-type" => content_type = Some(String::from(value)),
            "authorization" => authorization = Some(String::from(value)),
            "x-requested-with" => csrf = Some(String::from(value)),
            _ => {}
        }
    }
    let mut body_prefix = buf[header_end..].to_vec();
    if body_prefix.len() > BODY_PREFIX_MAX {
        body_prefix.truncate(BODY_PREFIX_MAX);
    }
    if body_prefix.len() as u32 > content_length {
        body_prefix.truncate(content_length as usize);
    }
    Some(Request {
        method,
        path,
        query,
        content_length,
        content_type,
        authorization,
        csrf,
        body_prefix,
    })
}

async fn send_response(
    socket: &mut TcpSocket<'_>,
    status: &str,
    content_type: &str,
    extra_headers: &str,
    body: &[u8],
) -> bool {
    let mut header = format!(
        "HTTP/1.1 {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\n{}\r\n",
        status,
        content_type,
        body.len(),
        extra_headers
    );
    if extra_headers.is_empty() {
        header = format!(
            "HTTP/1.1 {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            status,
            content_type,
            body.len()
        );
    }
    if socket.write_all(header.as_bytes()).await.is_err() {
        return false;
    }
    if !body.is_empty() && socket.write_all(body).await.is_err() {
        return false;
    }
    socket.flush().await.is_ok()
}

async fn send_text(socket: &mut TcpSocket<'_>, status: &str, text: &str) -> bool {
    send_response(socket, status, "text/plain", "", text.as_bytes()).await
}

fn base64_encode(data: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    let mut i = 0;
    while i < data.len() {
        let b0 = data[i] as u32;
        let b1 = if i + 1 < data.len() {
            data[i + 1] as u32
        } else {
            0
        };
        let b2 = if i + 2 < data.len() {
            data[i + 2] as u32
        } else {
            0
        };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3F) as usize] as char);
        if i + 1 < data.len() {
            out.push(TABLE[((triple >> 6) & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
        if i + 2 < data.len() {
            out.push(TABLE[(triple & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
        i += 3;
    }
    out
}

fn expected_auth() -> String {
    let raw = format!("{}:{}", crate::secrets::WEB_USER, crate::secrets::WEB_PASS);
    format!("Basic {}", base64_encode(raw.as_bytes()))
}

fn auth_ok(req: &Request) -> bool {
    req.authorization.as_deref() == Some(expected_auth().as_str())
}

/// 状态变更接口的 CSRF + Basic Auth 检查；失败时已发响应。
async fn require_mutation(socket: &mut TcpSocket<'_>, req: &Request) -> bool {
    if req.csrf.as_deref() != Some("c6-adblock") {
        let _ = send_text(socket, "403 Forbidden", "missing CSRF header").await;
        return false;
    }
    if auth_ok(req) {
        return true;
    }
    let _ = send_response(
        socket,
        "401 Unauthorized",
        "text/plain",
        "WWW-Authenticate: Basic realm=\"C6 AdBlock\"\r\n",
        b"authentication required",
    )
    .await;
    false
}

fn url_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => {
                let hi = (bytes[i + 1] as char).to_digit(16);
                let lo = (bytes[i + 2] as char).to_digit(16);
                if let (Some(hi), Some(lo)) = (hi, lo) {
                    out.push((hi * 16 + lo) as u8);
                    i += 3;
                } else {
                    out.push(b'%');
                    i += 1;
                }
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn query_arg(query: &str, key: &str) -> Option<String> {
    for pair in query.split('&') {
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        if k == key {
            return Some(url_decode(v));
        }
    }
    None
}

fn extract_boundary(content_type: &str) -> Option<String> {
    for part in content_type.split(';') {
        let part = part.trim();
        if let Some(value) = part.strip_prefix("boundary=") {
            let value = value.trim_matches('"');
            if !value.is_empty() {
                return Some(String::from(value));
            }
        }
    }
    None
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    haystack.windows(needle.len()).position(|w| w == needle)
}

/// 把 multipart 请求体里的第一个文件部分流式写给目标。
async fn stream_multipart_body(
    body: &mut Body<'_, '_>,
    boundary: &str,
    target: &mut UploadTarget<'_>,
) -> Result<u64, String> {
    let mut pending: Vec<u8> = Vec::with_capacity(2048);
    // 跳过第一个 boundary 行和 part 头，直到空行后的数据起点。
    let payload_start = loop {
        if let Some(index) = find_subslice(&pending, b"\r\n\r\n") {
            break index + 4;
        }
        if pending.len() > 8192 {
            return Err(String::from("multipart header too large"));
        }
        let mut tmp = [0u8; 512];
        let n = body.read(&mut tmp).await;
        if n == 0 {
            return Err(String::from("incomplete upload"));
        }
        pending.extend_from_slice(&tmp[..n]);
    };
    pending.drain(..payload_start);

    let delim = format!("\r\n--{boundary}");
    let delim_bytes = delim.as_bytes();
    let mut total = 0u64;
    loop {
        if let Some(index) = find_subslice(&pending, delim_bytes) {
            if index > 0 {
                target.write(&pending[..index])?;
                total += index as u64;
            }
            return Ok(total);
        }
        let keep = delim_bytes.len() - 1;
        if pending.len() > keep {
            let flush = pending.len() - keep;
            target.write(&pending[..flush])?;
            total += flush as u64;
            pending.drain(..flush);
        }
        let mut tmp = [0u8; 1024];
        let n = body.read(&mut tmp).await;
        if n == 0 {
            return Err(String::from("incomplete upload"));
        }
        pending.extend_from_slice(&tmp[..n]);
    }
}

async fn handle_upload(socket: &mut TcpSocket<'_>, req: Request) -> bool {
    if !require_mutation(socket, &req).await {
        return true;
    }
    let Some(boundary) = req.content_type.as_deref().and_then(extract_boundary) else {
        return send_text(socket, "400 Bad Request", "missing multipart boundary").await;
    };
    blocklist::discard_new();
    let Some(file) = storage::open_write(blocklist::NEW_BLOCKLIST_PATH) else {
        return send_text(socket, "500 Internal Server Error", "fs open failed").await;
    };
    let result = {
        let mut body = Body::new(socket, req.body_prefix, req.content_length);
        let mut target = UploadTarget::File(&file);
        stream_multipart_body(&mut body, &boundary, &mut target).await
    };
    let _ = file.close();
    match result {
        Ok(_) => match blocklist::commit_new(None) {
            Ok(count) => {
                info!("upload: blocklist OK {} domains", count);
                let text = format!("ok ({} domains)", count);
                send_text(socket, "200 OK", &text).await
            }
            Err(why) => {
                warn!("upload: rejected: {}", why.as_str());
                let text = format!("rejected: {}", why);
                send_text(socket, "500 Internal Server Error", &text).await
            }
        },
        Err(error) => {
            blocklist::discard_new();
            let text = format!("upload failed: {}", error);
            send_text(socket, "500 Internal Server Error", &text).await
        }
    }
}

async fn handle_firmware_update(socket: &mut TcpSocket<'_>, req: Request) -> bool {
    if !require_mutation(socket, &req).await {
        return true;
    }
    let Some(boundary) = req.content_type.as_deref().and_then(extract_boundary) else {
        return send_text(socket, "400 Bad Request", "missing multipart boundary").await;
    };
    let mut writer = match ota::OtaWriter::start() {
        Ok(writer) => writer,
        Err(error) => return send_text(socket, "500 Internal Server Error", error).await,
    };
    let result = {
        let mut body = Body::new(socket, req.body_prefix, req.content_length);
        let mut target = UploadTarget::Ota(&mut writer);
        stream_multipart_body(&mut body, &boundary, &mut target).await
    };
    let outcome = match result {
        Ok(_) => writer.finish().map_err(String::from),
        Err(error) => Err(error),
    };
    match outcome {
        Ok(size) => {
            info!("fw-ota: {} bytes OK, rebooting", size);
            let _ = send_text(socket, "200 OK", "ok, rebooting").await;
            Timer::after(Duration::from_millis(300)).await;
            esp_hal::system::software_reset();
        }
        Err(error) => {
            warn!("fw-ota: rejected: {}", error.as_str());
            let text = format!("firmware update failed: {}", error);
            send_text(socket, "500 Internal Server Error", &text).await
        }
    }
}

async fn handle_portal_wifi_save(socket: &mut TcpSocket<'_>, req: Request) -> bool {
    let mut body = Body::new(socket, req.body_prefix, req.content_length);
    let mut data = [0u8; FORM_MAX];
    let mut got = 0usize;
    while got < data.len() {
        let n = body.read(&mut data[got..]).await;
        if n == 0 {
            break;
        }
        got += n;
    }
    let text = String::from_utf8_lossy(&data[..got]);
    let mut picked = String::new();
    let mut typed = String::new();
    let mut pass = String::new();
    for pair in text.split('&') {
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        match k {
            "s" => picked = url_decode(v),
            "s2" => typed = url_decode(v),
            "p" => pass = url_decode(v),
            _ => {}
        }
    }
    let ssid = if !typed.trim().is_empty() {
        String::from(typed.trim())
    } else {
        String::from(picked.trim())
    };
    if ssid.is_empty() {
        return send_text(socket, "400 Bad Request", "missing WiFi name").await;
    }
    state::save_wifi(&ssid, &pass);
    info!("[setup] saved WiFi \"{}\"", ssid.as_str());
    let _ = send_response(
        socket,
        "200 OK",
        "text/html",
        "",
        wifi::portal_saved_html(&ssid).as_bytes(),
    )
    .await;
    Timer::after(Duration::from_millis(900)).await;
    esp_hal::system::software_reset();
}

async fn handle_dashboard(socket: &mut TcpSocket<'_>, req: Request, stack: Stack<'static>) {
    if req.method == "POST" {
        match req.path.as_str() {
            "/upload" => {
                let _ = handle_upload(socket, req).await;
            }
            "/update" => {
                let _ = handle_firmware_update(socket, req).await;
            }
            _ => {
                let _ = send_text(socket, "404 Not Found", "not found").await;
            }
        }
        return;
    }
    if req.method != "GET" {
        let _ = send_text(socket, "404 Not Found", "not found").await;
        return;
    }
    match req.path.as_str() {
        "/" => {
            let _ = send_response(socket, "200 OK", "text/html", "", PAGE.as_bytes()).await;
        }
        "/stats.json" => {
            let snapshot = state::snapshot();
            let body = state::stats_json(&snapshot);
            let _ = send_response(socket, "200 OK", "application/json", "", body.as_bytes()).await;
        }
        "/ban" => {
            if !require_mutation(socket, &req).await {
                return;
            }
            if let Some(ip) = query_arg(&req.query, "ip").and_then(|s| state::parse_ipv4(&s)) {
                let banned = state::toggle_ban(ip);
                info!("ban: {} -> {}", Ipv4Addr::from(ip), banned);
            }
            let _ = send_text(socket, "200 OK", "ok").await;
        }
        "/addblock" => {
            if !require_mutation(socket, &req).await {
                return;
            }
            if let Some(domain) = query_arg(&req.query, "d") {
                if state::add_custom(&domain) {
                    info!("custom: added {}", domain.as_str());
                }
            }
            let _ = send_text(socket, "200 OK", "ok").await;
        }
        "/unblock" => {
            if !require_mutation(socket, &req).await {
                return;
            }
            if let Some(domain) = query_arg(&req.query, "d") {
                let _ = state::remove_custom(&domain);
            }
            let _ = send_text(socket, "200 OK", "ok").await;
        }
        "/pause" => {
            if !require_mutation(socket, &req).await {
                return;
            }
            let secs = query_arg(&req.query, "s")
                .and_then(|s| s.parse::<u32>().ok())
                .unwrap_or(0);
            state::pause_blocking(secs);
            info!("blocking paused for {}s", secs);
            let _ = send_text(socket, "200 OK", "paused").await;
        }
        "/resume" => {
            if !require_mutation(socket, &req).await {
                return;
            }
            state::resume_blocking();
            let _ = send_text(socket, "200 OK", "resumed").await;
        }
        "/forgetwifi" => {
            if !require_mutation(socket, &req).await {
                return;
            }
            state::clear_wifi();
            let _ = send_text(socket, "200 OK", "cleared - rebooting into setup portal").await;
            Timer::after(Duration::from_millis(500)).await;
            esp_hal::system::software_reset();
        }
        "/fetchnow" => {
            if !require_mutation(socket, &req).await {
                return;
            }
            let (url, _) = state::update_config();
            let text = match remote::fetch_blocklist(stack, &url).await {
                Ok(count) => format!("ok: {} domains", count),
                Err(error) => error,
            };
            let _ = send_text(socket, "200 OK", &text).await;
        }
        "/setupdate" => {
            if !require_mutation(socket, &req).await {
                return;
            }
            let (mut url, mut hours) = state::update_config();
            if let Some(u) = query_arg(&req.query, "u") {
                url = u;
            }
            if let Some(h) = query_arg(&req.query, "h").and_then(|s| s.parse::<u32>().ok()) {
                hours = h.max(1);
            }
            state::set_update_config(&url, hours);
            let _ = send_text(socket, "200 OK", "ok").await;
        }
        "/setdns" => {
            if !require_mutation(socket, &req).await {
                return;
            }
            if query_arg(&req.query, "reset").is_some() {
                state::reset_upstream();
                state::reapply_upstream();
                let _ = send_text(socket, "200 OK", &state::upstream_dns().to_string()).await;
            } else if query_arg(&req.query, "router").is_some() {
                state::set_upstream_router();
                state::reapply_upstream();
                let _ = send_text(socket, "200 OK", &state::upstream_dns().to_string()).await;
            } else if let Some(raw) = query_arg(&req.query, "ip") {
                let Some(ip) = Ipv4Addr::from_str(raw.trim()).ok() else {
                    let _ = send_text(socket, "400 Bad Request", "not an IPv4 address").await;
                    return;
                };
                if !state::usable_resolver(ip) {
                    let _ = send_text(
                        socket,
                        "400 Bad Request",
                        "0.0.0.0 / broadcast is not a resolver",
                    )
                    .await;
                    return;
                }
                if !state::set_upstream_custom(ip) {
                    let _ = send_text(
                        socket,
                        "400 Bad Request",
                        "that is this device; pick another resolver",
                    )
                    .await;
                    return;
                }
                state::reapply_upstream();
                info!("dns: upstream set to {}", state::upstream_dns());
                let _ = send_text(socket, "200 OK", &state::upstream_dns().to_string()).await;
            } else {
                let _ = send_text(socket, "400 Bad Request", "missing ip/router/reset").await;
            }
        }
        _ => {
            let _ = send_text(socket, "404 Not Found", "not found").await;
        }
    }
}

/// 网页服务连接循环（仪表盘与配网门户二选一；单连接串行处理）。
#[embassy_executor::task]
pub async fn server_task(stack: Stack<'static>, portal: bool) {
    let mut rx_buffer = [0u8; 1536];
    let mut tx_buffer = [0u8; 1536];
    loop {
        let mut socket = TcpSocket::new(stack, &mut rx_buffer, &mut tx_buffer);
        socket.set_timeout(Some(IDLE_TIMEOUT));
        let accepted = if portal {
            socket
                .accept(IpListenEndpoint {
                    addr: None,
                    port: PORT,
                })
                .await
        } else {
            match select(
                socket.accept(IpListenEndpoint {
                    addr: None,
                    port: PORT,
                }),
                Timer::after(Duration::from_secs(30)),
            )
            .await
            {
                Either::First(result) => result,
                Either::Second(()) => {
                    socket.abort();
                    if state::update_due() {
                        let (url, _) = state::update_config();
                        if !url.is_empty() {
                            let _ = remote::fetch_blocklist(stack, &url).await;
                        }
                    }
                    continue;
                }
            }
        };
        if accepted.is_err() {
            socket.abort();
            Timer::after(Duration::from_millis(50)).await;
            continue;
        }
        socket.set_timeout(None);
        if let Some(req) = read_request(&mut socket).await {
            if portal {
                if req.method == "POST" && req.path == "/wifisave" {
                    let _ = handle_portal_wifi_save(&mut socket, req).await;
                } else {
                    let html = wifi::portal_root_html();
                    let _ = send_response(&mut socket, "200 OK", "text/html", "", html.as_bytes())
                        .await;
                }
            } else {
                handle_dashboard(&mut socket, req, stack).await;
            }
        }
        socket.close();
        Timer::after(Duration::from_millis(10)).await;
        socket.abort();
    }
}
