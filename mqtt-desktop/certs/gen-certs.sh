#!/usr/bin/env bash
# 生成 broker / 客户端共用的自签证书（开发用）。
#
# 产物：
#   ca.crt / ca.key        自签 CA，客户端用它验证 broker
#   server.crt / server.key  broker 的服务器证书与私钥
#   ca.der                  同上 CA 的 DER 版（板端 embedded-tls 直接 include）
#
# 用法：./gen-certs.sh [SAN 里的 IP]
# 换机器/换网段后 SAN 里的 IP 要跟着改，然后重启 broker、重编固件。
set -euo pipefail

IP="${1:-192.168.175.161}"
cd "$(dirname "$0")"

openssl ecparam -genkey -name prime256v1 -out ca.key
openssl req -x509 -new -key ca.key -sha256 -days 3650 -out ca.crt -subj "/CN=c6-mqtt-ca"
openssl ecparam -genkey -name prime256v1 -out server.key
openssl req -new -key server.key -out server.csr -subj "/CN=c6-mqtt-broker"

# rustls 校验服务器证书的 SAN：IP 用客户端连的地址（127.0.0.1 给本机看板，
# $IP 给宿主机自己，localhost 给用域名连的场景）。
cat > san.ext <<EOF
subjectAltName=IP:127.0.0.1,IP:${IP},DNS:localhost
EOF

openssl x509 -req -in server.csr -CA ca.crt -CAkey ca.key -CAcreateserial \
    -out server.crt -days 3650 -sha256 -extfile san.ext
openssl x509 -in ca.crt -outform DER -out ca.der
rm -f server.csr san.ext ca.srl
echo "certs written to $(pwd) (SAN: IP:127.0.0.1, IP:${IP}, DNS:localhost)"
