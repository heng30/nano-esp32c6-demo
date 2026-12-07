# ssd1306-oled-spi-kkui-vibration

SSD1306 128×64 OLED（7 针 SPI）+ B103267 双轴摇杆 + **三脚震动马达模块** + `kk-ui-rs`：
模板的波形页换成马达页——摇杆 X 轴当力度手柄，短按确定开关马达，屏上偏心块跟着抖。

- 栈：`esp-hal 1.2` + `esp-rtos` + `embassy`（`#[esp_rtos::main]`）
- 显示：`ssd1306 0.10`（`BasicMode` + horizontal 寻址，整帧一次 `draw`），CS 由
  `embedded-hal-bus` 的 `ExclusiveDevice` 按事务翻转，SPI 8 MHz
- UI：`kk-ui-rs 0.6`（`cjk-fonts` + `anim-icons`）；画布就是屏的 GDDRAM，
  128×64 的 1 bit 帧缓冲（1024 字节）整块递交，不放大、不做位序转换
- 输入：摇杆两轴（ADC1）+ 按压开关
- 输出：LEDC 低速定时器 0 + 通道 0，PWM 驱动震动马达模块的 `IN`
- 日志：`defmt` over RTT（不是串口）

## 接线

### 屏（7 针 SPI 模块，丝印 `GND VCC D0 D1 RES DC CS`）

| 屏丝印 | C6 | 说明 |
|--------|----|------|
| GND | GND | |
| VCC | 3V3 | 3.3 V，**不要接 5 V** |
| D0 / SCL / CLK | GPIO18 | SPI 时钟（SCLK） |
| D1 / SDA / MOSI | GPIO19 | SPI 数据（MOSI） |
| RES | GPIO20 | 复位，低有效 |
| DC | GPIO10 | 数据/命令选择，低=命令 |
| CS | GPIO11 | 片选，低有效 |

4 针 I2C 模块（只有 GND/VCC/SCL/SDA）不能用：本示例走 SPI，模块必须能把 DC 引出来。

### 摇杆（B103267 / KY-023）

| 模块 | 功能 | 接到 |
|---|---|---|
| GND | 地 | GND |
| +5V | 供电（丝印写 5V，实际给 3.3 V） | 3V3 |
| VRX | X 轴模拟电压 | GPIO2（ADC1_CH2） |
| VRY | Y 轴模拟电压 | GPIO3（ADC1_CH3） |
| SW | 按键，按下对地闭合 | GPIO21（内部上拉） |

- 供电接 5 V 会让电位器满偏输出超出 ADC 量程，模块丝印的 `+5V` 必须接 3V3。
- 两轴只能接 GPIO0–GPIO6：C6 的 ADC1 只有这 7 个通道。
- 力度读的是 **X 轴**；只有左右推才变力度、上下推没反应说明 VRX/VRY 接反了，
  对调两根信号线即可，代码不用改。

### 震动马达模块（3 针，丝印 `GND VCC IN`）

| 模块 | 功能 | 接到 |
|---|---|---|
| GND | 地 | GND |
| VCC | 供电 | 3V3 |
| IN | **驱动输入**（不是输出） | GPIO4（LEDC 通道 0） |

- `IN` 是模块上驱动管的输入：给高电平马达就转，PWM 就能调力度。模块自己带驱动，
  马达线圈不直接落在 GPIO 上，所以 GPIO4 只出逻辑电平、不灌马达电流。
- `IN` 极性以实物为准：本仓这颗是**高电平转**，`MOTOR_ACTIVE_LOW = false` 那一套不适用；
  若你的模块是低电平触发（给低才转），把 `main.rs` 里的 `pct` 取反（`100 - pct`）即可。
- VCC 接 3V3；接 5 V 马达更有力，但**模块的 `IN` 若被上拉到 5 V 就会超 GPIO 耐压**，
  换 5 V 供电前先用万用表量 `IN` 空闲电平。
- 这类模块的马达是偏心转子，额定电流常在 60–100 mA，全部由模块上的管子承担；
  模块 `VCC` 与 GND 之间并一只 10–100 µF 电解能压掉启动瞬间的塌压。

## 运行

```bash
cargo run --release
```

RTT 日志正常时是这样：

```text
[INFO ] ssd1306 ready 128x64
[INFO ] joystick center x=3856 y=3873
[INFO ] motor pwm ready 10000Hz gpio4
[INFO ] kk_ui init: ok canvas=128x64
[INFO ] first frame flushed
[INFO ] motor on
[INFO ] motor duty 50%
[INFO ] motor duty 87%
[INFO ] t=5000ms page=4 sel=0 dialog=false on=true duty=870 frames=41 flush=1113us
```

`page=` 是 `APP.routes` 里的下标 + 1（1 首页、2 设置、3 关于、4 马达）。

## 操作

| 动作 | 效果 |
|---|---|
| 首页上下 + 确定 | 进「马达」页（首页**第一项就是马达**，上电光标已经停在它上面，按一下确定就进） |
| 马达页**短按确定** | 翻转马达开关，状态在 `RUN` / `STOP` 之间切 |
| 马达页**长按确定** | 退回首页 |
| 马达页**摇杆左右** | 调力度：左 0%、回中 50%、右 100%（X 轴绝对位置，量化成 5% 一档，松手就停在回中的 50%） |

- 进页面默认是 `STOP`（不震），按一下确定才开始。
- 摇杆只在马达页生效，在菜单里推摇杆不会让马达抽；离开马达页时开关状态**保留**，
  再进页面就是当前状态。
- 关掉后 LEDC 输出 0%（恒低），选好的力度值留在 `app::MOTOR_DUTY` 里等下次打开。
- 力度是**绝对映射**而不是积分式调速：摇杆推到哪致力度就是多少，回中就是 50%，
  不像 `ssd1306-oled-spi-kkui-dc-motor/` 那样松手保持。

## PWM（`src/main.rs`）

- `PWM_FREQ_HZ = 10_000` 是**请求值**：esp-hal 在 ESP32-C6 上把 APB 当 40 MHz（实际 80 MHz），
  引脚上真实 20 kHz，在马达听觉之外不会啸叫；占空比按比例算，这个 2× 不影响力度。
  esp-hal 修掉 `ls_freq_hw` 后要改回 `20_000`，核对方式是数引脚上 1 ms 里的脉冲数。
- 分辨率 `Duty10Bit`；力度内部单位是千分之一（`MOTOR_DUTY` 的 `0..=1000`），
  写 LEDC 时才折成百分比，同一档力度不会因为取整来回跳。
- 屏上动画跟 `MOTOR_ON` / `MOTOR_DUTY` 走：偏心块按 `JITTER` 表在壳体里偏（偏移量乘力度），
  两侧波纹按力度决定画几条、按 40 ms 相位伸缩，右侧进度条是当前力度。

## 扩展点

- 想换成「按住才震」：`src/app.rs` 的 `on_input` 里把 `InputAction::Ok` 改成
  `MOTOR_ON.set(true)`，再到 `on_tick` 里按住超过 0.8 s 时翻回 `false` 并请求关闭。
- 力度可以不读摇杆 X：`main.rs` 里那个 `app::MOTOR_DUTY.set(..)` 就是唯一入口，
  换成固定值或振荡曲线只改这一行。
- 自绘页在 `src/app.rs` 的 `Motor`，`on_draw` 里必须按 `x_offset` 平移坐标、按
  `clip_x` / `clip_width` 调 `frame.set_clip`，画完 `reset_clip`；转场时整页会被横向平移。
- `src/display.rs`、`src/joystick.rs` 是 `ssd1306-oled-spi-kkui-template/src/` 的副本
  （`joystick.rs` 多了 `axis_x()`），改模板那边要同步。
