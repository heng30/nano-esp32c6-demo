//! 本机凭据与认证配置（对应上游 `src/secrets.h` / `secrets.example.h`）。
//!
//! WiFi 留 `YOUR_WIFI_SSID` 时改走 AP 配网门户；网页与 OTA 口令务必改成真实值。

/// 编译期兜底 WiFi 名；填占位符或留空时改走配网门户。
pub const WIFI_SSID: &str = "YOUR_WIFI_SSID";
/// 编译期兜底 WiFi 口令。
pub const WIFI_PASS: &str = "YOUR_WIFI_PASSWORD";
/// 网页 Basic Auth 用户名。
pub const WEB_USER: &str = "admin";
/// 网页 Basic Auth 口令；保持占位符时 dashboard 会亮默认凭据警告。
pub const WEB_PASS: &str = "CHANGE_ME_WEB_PASSWORD";
/// 网络 OTA 口令；保持占位符时 dashboard 会亮默认凭据警告。
pub const OTA_PASS: &str = "CHANGE_ME_OTA_PASSWORD";
