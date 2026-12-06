# mqtt-desktop

`ssd1306-oled-spi-kkui-mqtt` 的上位机（**宿主机**、命令行）：一个进程里同时起

- **broker**：`rumqttd 0.20` 嵌入当库用（不是外挂 mosquitto），开两个 MQTT 3.1.1（v4）端点：
  `8080` 明文、`8181` TLS 1.3（rustls）；不开 WebSocket / console / prometheus；
- **看板**：`rumqttc 0.25` 订阅 `c6/#`，收到的消息按 `[主题] 载荷` 逐行打印，默认走 TLS。

只在宿主机编译（`cd mqtt-desktop && cargo run`），不要加 `--target`。

## 用法

```bash
# broker + 看板（看板连 TLS 8181）
cargo run

# 看板走明文 8080
cargo run -- --plain

# 换端口（板子那边的 BROKER_PORT 要一起改）
cargo run -- --tls-port 9090

# 只订阅一部分主题，可重复
cargo run -- -t c6/telemetry -t c6/button

# 发一条就退出（推一行字到板子的屏上），默认也走 TLS
cargo run -- -p c6/inbox:hello
```

参数：

| 参数 | 默认 | 作用 |
|---|---|---|
| `--port` | `8080` | 明文 broker 监听端口 |
| `--tls-port` | `8181` | TLS broker 监听端口 |
| `--plain` | 关 | 看板走 `--port` 明文连接（默认连 `--tls-port` 的 TLS 端点） |
| `-t/--topic` | `c6/#` | 订阅的主题过滤器，可重复 |
| `-p/--publish` | 无 | `主题:载荷`，可重复；给了就不再进订阅循环，发完退出 |

客户端 id 带进程号（`mqtt-desktop-<pid>`）：同 id 的两个客户端会让 broker 踢掉旧的，
看板会漏掉中间的消息。

## TLS 与证书

证书在 [`certs/`](certs/README.md)，自签、开发用（私钥随仓库公开）：

- broker 用 `server.crt` / `server.key`，端口 `8181`，TLS 1.3（ECDSA P-256 + rustls）；
- 看板客户端用 `certs/ca.crt` 校验 broker 的证书链与 SAN（`IP:127.0.0.1` / `IP:<宿主机>` /
  `DNS:localhost`），所以换 IP 后要重生成证书，否则看板报 `InvalidCertificate`。

```bash
cd certs && ./gen-certs.sh 192.168.175.161     # 传宿主机现在的 IP
```

板端 `ssd1306-oled-spi-kkui-mqtt` **只加密、不校验证书链**（no_std 下没有可信时钟，
链验证要 webpki + 时间），见那个 crate 的 README。

## 自测

不接板子也能验一遍链路（默认 TLS）：

```bash
cargo run &                              # 终端 A：broker + 看板
cargo run -- -p c6/inbox:hello            # 终端 B：发一条（TLS）
# 终端 A 应该打出 `[c6/inbox] hello`
```

第二个进程里的 broker 端口绑不上（`broker stopped: ... Address already in use`），它只当
发布客户端用——这是预期输出，不是错误。

只看 TLS 握手有没有配好，不启动客户端程序：

```bash
openssl s_client -connect 127.0.0.1:8181 -CAfile certs/ca.crt -servername localhost
# 期望：Protocol: TLSv1.3、Verify return code: 0 (ok)
```

## 协议

与板端共用一套主题，全部 QoS 0：

| 方向 | 主题 | 载荷 |
|---|---|---|
| 板子 → 上位机 | `c6/telemetry` | `uptime=<秒> seq=<序号>`，每 5 秒一条 |
| 板子 → 上位机 | `c6/button` | `counter=<累计按键次数>` |
| 上位机 → 板子 | `c6/inbox` | 任意文本，屏上截到 32 字节 |

broker 配置在 [`src/broker.toml`](src/broker.toml)（router + 两个 v4 端点，TLS 那个带
`[v4.2.tls]`）；`--port` / `--tls-port` 与证书绝对路径会在启动时覆盖掉文件里的 `listen` /
`capath` / `certpath` / `keypath`，其余原样。

默认端口是 `8080` / `8181` 而不是 MQTT 惯例的 1883 / 8883：开发机的防火墙只放行
`1935 / 8080 / 8181 / 9090`，走 1883 板子会收到 RST。换端口时板端 `BROKER_PORT` 要一起改。
