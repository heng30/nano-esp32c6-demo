//! UDP :53 的 DNS sinkhole 与配网门户 DNS 劫持。
//!
//! 正常模式：拦截名单命中（含父域后缀）回 `0.0.0.0`，其余转发到上游并校验
//! 事务 ID、问题段和来源地址，防止迟到应答串到下一条查询。
//! 配网模式：所有 A 查询都回配网网关地址，让手机的 captive portal 探测落到板子。

use core::net::{Ipv4Addr, SocketAddrV4};

use defmt::{info, warn};
use embassy_net::{
    IpAddress, IpListenEndpoint, Stack,
    udp::{PacketMetadata, UdpSocket},
};
use embassy_time::{Duration, Instant, Timer, with_timeout};
use esp_hal::rng::Rng;

use crate::{blocklist, state};

/// 单条 DNS 报文缓冲大小：足够装未分片的 EDNS 应答。
const DNS_BUF: usize = 1536;
/// 问题段最大长度（含结尾 0）。
const DOMAIN_BUF: usize = 256;
/// 转发等待上游回复的总时延。
const UPSTREAM_TIMEOUT: Duration = Duration::from_secs(1);
/// 连续处理上限，防止查询风暴饿死网页/OTA。
const BURST_LIMIT: usize = 16;

/// 解析出来的查询摘要。
struct ParsedQuery {
    /// 小写、去 `www.` 后的域名写入缓冲区；长度。
    domain_len: usize,
    /// 查询类型（QTYPE）。
    qtype: u16,
    /// 问题段结束偏移（ANSWER 追加起点）。
    qend: usize,
}

/// 把查询里的 QNAME 解成小写域名并去 `www.` 前缀；非 A/AAAA 也照常解析。
fn parse_query(pkt: &[u8], domain: &mut [u8; DOMAIN_BUF]) -> Option<ParsedQuery> {
    if pkt.len() < 13 {
        return None;
    }
    let mut pos = 12usize;
    let mut out = 0usize;
    loop {
        let len = *pkt.get(pos)?;
        pos += 1;
        if len == 0 {
            break;
        }
        if len & 0xC0 != 0 {
            return None;
        }
        let len = len as usize;
        if out + len + 1 >= domain.len() || pos + len > pkt.len() {
            return None;
        }
        if out > 0 {
            domain[out] = b'.';
            out += 1;
        }
        for &byte in &pkt[pos..pos + len] {
            domain[out] = byte.to_ascii_lowercase();
            out += 1;
        }
        pos += len;
    }
    if pos + 4 > pkt.len() {
        return None;
    }
    let qtype = u16::from_be_bytes([pkt[pos], pkt[pos + 1]]);
    let qend = pos + 4;
    if out > 4 && &domain[..4] == b"www." {
        domain.copy_within(4..out, 0);
        out -= 4;
    }
    Some(ParsedQuery {
        domain_len: out,
        qtype,
        qend,
    })
}

/// 构造拦截应答：保留问题段；A 查询追加指向 `sink`（全 0 即 `0.0.0.0`）。
fn build_blocked(
    query: &[u8],
    qend: usize,
    qtype: u16,
    sink: [u8; 4],
    out: &mut [u8],
) -> Option<usize> {
    if qend > query.len() || out.len() < qend + 16 {
        return None;
    }
    out[..qend].copy_from_slice(&query[..qend]);
    out[2] = 0x81;
    out[3] = 0x80;
    out[6] = 0;
    out[7] = u8::from(qtype == 1);
    out[8..12].fill(0);
    if qtype != 1 {
        return Some(qend);
    }
    let answer = [
        0xC0, 0x0C, 0x00, 0x01, 0x00, 0x01, 0x00, 0x00, 0x01, 0x2C, 0x00, 0x04, 0, 0, 0, 0,
    ];
    out[qend..qend + 16].copy_from_slice(&answer);
    out[qend + 12..qend + 16].copy_from_slice(&sink);
    Some(qend + 16)
}

/// 上游 DNS 任务：把查询转发出去，只接受匹配事务 ID、问题段与来源的回复。
async fn forward_upstream(
    upstream: &UdpSocket<'_>,
    query: &mut [u8],
    parsed: Option<&ParsedQuery>,
    txid: u16,
    upstream_ip: Ipv4Addr,
    out: &mut [u8],
) -> Option<usize> {
    let qlen = query.len();
    if qlen > DNS_BUF || qlen < 12 {
        return None;
    }
    let cid0 = query[0];
    let cid1 = query[1];
    let mut question = [0u8; DNS_BUF - 12];
    let ql = if let Some(parsed) = parsed {
        let qend = parsed.qend;
        let ql = qend.saturating_sub(12);
        if qend > qlen || ql > question.len() {
            return None;
        }
        question[..ql].copy_from_slice(&query[12..qend]);
        ql
    } else {
        0
    };

    out[..qlen].copy_from_slice(query);
    out[0] = (txid >> 8) as u8;
    out[1] = txid as u8;
    if upstream
        .send_to(
            &out[..qlen],
            SocketAddrV4::new(upstream_ip, state::UPSTREAM_PORT),
        )
        .await
        .is_err()
    {
        return None;
    }

    let deadline = Instant::now() + UPSTREAM_TIMEOUT;
    loop {
        let now = Instant::now();
        if now >= deadline {
            return None;
        }
        let remaining = deadline - now;
        let Ok(received) = with_timeout(remaining, upstream.recv_from(query)).await else {
            return None;
        };
        let Ok((n, meta)) = received else {
            return None;
        };
        if meta.endpoint.port != state::UPSTREAM_PORT {
            continue;
        }
        let IpAddress::Ipv4(remote) = meta.endpoint.addr;
        if remote != upstream_ip || n < 12 || n > out.len() {
            continue;
        }
        if query[0] != (txid >> 8) as u8 || query[1] != txid as u8 {
            continue;
        }
        if ql > 0 && (n < 12 + ql || &query[12..12 + ql] != &question[..ql]) {
            continue;
        }
        out[..n].copy_from_slice(&query[..n]);
        out[0] = cid0;
        out[1] = cid1;
        return Some(n);
    }
}

/// 主循环里处理一批 DNS 查询；返回是否至少处理了一条。
async fn handle_dns(server: &UdpSocket<'_>, upstream: &UdpSocket<'_>, rng: &mut u16) -> bool {
    let mut rx = [0u8; DNS_BUF];
    let mut tx = [0u8; DNS_BUF];
    let mut domain = [0u8; DOMAIN_BUF];
    let mut did = false;

    for _ in 0..BURST_LIMIT {
        let Ok((qlen, meta)) = server.recv_from(&mut rx).await else {
            break;
        };
        did = true;
        if qlen < 13 {
            continue;
        }
        let IpAddress::Ipv4(client_addr) = meta.endpoint.addr;
        let client_ip = u32::from(client_addr);
        let parsed = parse_query(&rx[..qlen], &mut domain);
        let mut blocked = false;
        if let Some(parsed) = parsed.as_ref() {
            if parsed.domain_len > 0 {
                let domain_text = core::str::from_utf8(&domain[..parsed.domain_len]).unwrap_or("");
                blocked = state::blocking_on()
                    && blocklist::num_hashes() > 0
                    && blocklist::is_blocked(domain_text);
            }
        }
        let banned = state::touch_client(client_ip);
        blocked |= banned;

        let response_len = if blocked {
            let qend = parsed.as_ref().map_or(qlen, |p| p.qend);
            let qtype = parsed.as_ref().map_or(0, |p| p.qtype);
            build_blocked(&rx[..qlen], qend, qtype, [0, 0, 0, 0], &mut tx)
        } else {
            let upstream_ip = state::upstream_dns();
            *rng = rng.wrapping_add(1);
            let txid = rng.wrapping_mul(0x9E37) ^ (state::now_ms() as u16);
            forward_upstream(
                upstream,
                &mut rx[..qlen],
                parsed.as_ref(),
                txid,
                upstream_ip,
                &mut tx,
            )
            .await
        };
        state::count_query(client_ip, blocked);
        if let Some(rlen) = response_len {
            let _ = server.send_to(&tx[..rlen], meta.endpoint).await;
        }
    }
    did
}

/// DNS 常驻任务：`gateway` 为 `Some` 时跑配网劫持，否则跑 sinkhole 转发。
#[embassy_executor::task]
pub async fn dns_task(stack: Stack<'static>, gateway: Option<[u8; 4]>) {
    if let Some(gateway) = gateway {
        hijack_loop(stack, gateway).await;
        return;
    }
    sinkhole_loop(stack).await;
}

async fn sinkhole_loop(stack: Stack<'static>) {
    let mut rx_meta = [PacketMetadata::EMPTY; 8];
    let mut rx_buf = [0u8; DNS_BUF];
    let mut tx_meta = [PacketMetadata::EMPTY; 8];
    let mut tx_buf = [0u8; DNS_BUF];
    let mut server = UdpSocket::new(stack, &mut rx_meta, &mut rx_buf, &mut tx_meta, &mut tx_buf);
    if server
        .bind(IpListenEndpoint {
            addr: None,
            port: 53,
        })
        .is_err()
    {
        warn!("dns: bind :53 failed");
        return;
    }

    let mut up_rx_meta = [PacketMetadata::EMPTY; 8];
    let mut up_rx_buf = [0u8; DNS_BUF];
    let mut up_tx_meta = [PacketMetadata::EMPTY; 8];
    let mut up_tx_buf = [0u8; DNS_BUF];
    let mut upstream = UdpSocket::new(
        stack,
        &mut up_rx_meta,
        &mut up_rx_buf,
        &mut up_tx_meta,
        &mut up_tx_buf,
    );
    if upstream
        .bind(IpListenEndpoint {
            addr: None,
            port: 0,
        })
        .is_err()
    {
        warn!("dns: bind upstream socket failed");
        return;
    }

    let mut rng = (Rng::new().random() as u16) ^ (state::now_ms() as u16);
    info!("dns: sinkhole on :53");
    loop {
        let busy = handle_dns(&server, &upstream, &mut rng).await;
        if !busy {
            Timer::after(Duration::from_millis(1)).await;
        }
    }
}

/// 配网门户 DNS 劫持循环：所有 A 查询都回配网网关。
async fn hijack_loop(stack: Stack<'static>, gateway: [u8; 4]) {
    let mut rx_meta = [PacketMetadata::EMPTY; 4];
    let mut rx_buf = [0u8; 512];
    let mut tx_meta = [PacketMetadata::EMPTY; 4];
    let mut tx_buf = [0u8; 512];
    let mut server = UdpSocket::new(stack, &mut rx_meta, &mut rx_buf, &mut tx_meta, &mut tx_buf);
    if server
        .bind(IpListenEndpoint {
            addr: None,
            port: 53,
        })
        .is_err()
    {
        warn!("dns: hijack bind :53 failed");
        return;
    }
    let mut rx = [0u8; 512];
    let mut tx = [0u8; 512];
    let mut domain = [0u8; DOMAIN_BUF];
    info!("dns: captive hijack on :53");
    loop {
        let Ok((qlen, meta)) = server.recv_from(&mut rx).await else {
            Timer::after(Duration::from_millis(50)).await;
            continue;
        };
        if qlen < 13 {
            continue;
        }
        let parsed = parse_query(&rx[..qlen], &mut domain);
        let qend = parsed.as_ref().map_or(qlen, |p| p.qend);
        let qtype = parsed.as_ref().map_or(0, |p| p.qtype);
        if let Some(len) = build_blocked(&rx[..qlen], qend, qtype, gateway, &mut tx) {
            let _ = server.send_to(&tx[..len], meta.endpoint).await;
        }
    }
}
