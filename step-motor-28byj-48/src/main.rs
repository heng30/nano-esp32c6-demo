#![no_std]
#![no_main]
#![deny(
    clippy::mem_forget,
    reason = "mem::forget is generally not safe to do with esp_hal types, especially those \
    holding buffers for the duration of a data transfer."
)]

use defmt::info;
use embassy_executor::Spawner;
use embassy_time::{Duration, Timer};
use esp_hal::{
    clock::CpuClock,
    gpio::{Level, Output, OutputConfig},
    timer::timg::TimerGroup,
};
use panic_rtt_target as _;

esp_bootloader_esp_idf::esp_app_desc!();

/// 半步（8 拍）励磁序列：A → AB → B → BC → C → CD → D → DA，步距 0.7°。
const HALF_STEP: [[bool; 4]; 8] = [
    [true, false, false, false],
    [true, true, false, false],
    [false, true, false, false],
    [false, true, true, false],
    [false, false, true, false],
    [false, false, true, true],
    [false, false, false, true],
    [true, false, false, true],
];

/// 整步（4 拍单相）励磁序列：A → B → C → D，步距 1.8°、力矩只有半步的一半。
const FULL_STEP: [[bool; 4]; 4] = [
    [true, false, false, false],
    [false, true, false, false],
    [false, false, true, false],
    [false, false, false, true],
];

/// 每一步停留的时间。
const STEP_INTERVAL: Duration = Duration::from_millis(50);

/// 输出轴一个整圈的半步数，归零时至少要走这么多才保证能从任意角度撞上机械限位。
const HALF_STEPS_PER_REV: u32 = 4096;

/// 归零额外多发的半步数，吃掉落步与齿轮间隙。
const HOMING_OVERRUN: u32 = 256;

/// 归零时的步间隔：故意比正常快、故意允许丢步，撞住后多余的脉冲只是原地消耗。
const HOMING_INTERVAL: Duration = Duration::from_millis(5);

/// 用 ULN2003 的四个输入脚驱动的 28BYJ-48 步进电机。
struct Motor {
    /// ULN2003 的 IN1..IN4，对应线圈 A..D；拉高导通，线圈得电。
    coils: [Output<'static>; 4],
}

impl Motor {
    /// 上电先把四个线圈都断电，避免引脚复位电平让电机原地嗡嗡响。
    fn new(mut coils: [Output<'static>; 4]) -> Self {
        for c in coils.iter_mut() {
            c.set_low();
        }
        Self { coils }
    }

    /// 按一位表驱动四个线圈：置位的线圈得电，其余断电。
    fn energize(&mut self, pattern: [bool; 4]) {
        for (c, on) in self.coils.iter_mut().zip(pattern) {
            c.set_level(if on { Level::High } else { Level::Low });
        }
    }
}

/// 归零：反向连续发脉冲，靠撞到机械限位后丢步停住，把位置拉回已知零点。
async fn home(motor: &mut Motor) {
    info!(
        "homing: reverse {} half-steps",
        HALF_STEPS_PER_REV + HOMING_OVERRUN
    );
    for i in 0..HALF_STEPS_PER_REV + HOMING_OVERRUN {
        // 逆序扫过半半步序列，就是往反方向转
        motor.energize(HALF_STEP[(7 - (i % 8)) as usize]);
        Timer::after(HOMING_INTERVAL).await;
    }
    info!("position zeroed at mechanical stop");
}

#[esp_rtos::main]
async fn main(_spawner: Spawner) -> ! {
    rtt_target::rtt_init_defmt!();

    let config = esp_hal::Config::default().with_cpu_clock(CpuClock::max());
    let peripherals = esp_hal::init(config);

    let timg0 = TimerGroup::new(peripherals.TIMG0);
    esp_rtos::start(timg0.timer0, peripherals.FROM_CPU_INTR0);

    // IN1..IN4 = GPIO20..23（避开 USB 12/13、strapping 8/9 与板载 RGB 8）
    let mut motor = Motor::new([
        Output::new(peripherals.GPIO20, Level::Low, OutputConfig::default()),
        Output::new(peripherals.GPIO21, Level::Low, OutputConfig::default()),
        Output::new(peripherals.GPIO22, Level::Low, OutputConfig::default()),
        Output::new(peripherals.GPIO23, Level::Low, OutputConfig::default()),
    ]);

    info!("28BYJ-48 ready");

    // 先归零：反向撞上机械限位作为位置 0，之后的正转都从这里算
    home(&mut motor).await;

    // 半步 8 拍与整步 4 拍轮流跑，方向都是正转
    let mut half = true;
    loop {
        if half {
            info!("half-step: 8 beats");
        } else {
            info!("full-step: 4 beats");
        }
        let mut step = 0u32;
        while step < if half { 8 } else { 4 } {
            motor.energize(if half {
                HALF_STEP[step as usize % HALF_STEP.len()]
            } else {
                FULL_STEP[step as usize % FULL_STEP.len()]
            });
            step += 1;
            Timer::after(STEP_INTERVAL).await;
        }
        half = !half;
    }
}
