# certs

`mqtt-desktop` 与板端 `ssd1306-oled-spi-kkui-mqtt` 用的**开发自签证书**，由
[`gen-certs.sh`](gen-certs.sh) 用 openssl 生成：

| 文件 | 用途 |
|---|---|
| `ca.crt` / `ca.key` | 自签 CA；`ca.crt` 是看板客户端的信任根 |
| `server.crt` / `server.key` | broker 的服务器证书与私钥（TLS 1.3，ECDSA P-256） |
| `ca.der` | 同一份 CA 的 DER 版，板端 `embedded-tls` 用（本示例用 `UnsecureProvider`，暂未校验） |

**这些私钥是随仓库公开的，只用于本机/局域网开发**：证书有效期 10 年、SAN 写死
`IP:127.0.0.1, IP:192.168.175.161, DNS:localhost`。正式部署请自己重生成，并且不要入库。

换 IP（比如宿主机的 DHCP 地址变了）后要重跑：

```bash
./gen-certs.sh 192.168.175.161     # 传你现在的宿主机 IP
cd .. && cargo run                 # 重启 broker 让新证书生效
```

板端不用重新编译：本示例的板端 TLS 只加密、不校验证书链（见
[`../README.md`](../README.md) 与 `src/mqtt.rs` 的 `UnsecureProvider` 说明）。
