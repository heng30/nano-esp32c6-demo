//! MPU-6050 寄存器级驱动：只做初始化与 14 字节突发读，不碰 FIFO / DMP / 中断。
//!
//! 量程固定 ±2g（16384 LSB/g）与 ±250°/s（131 LSB/(°/s)），两者都是上电默认值，
//! 但 `init` 仍显式写一遍，免得模块被别的程序改过配置。

use defmt::{info, warn};
use esp_hal::{Blocking, delay::Delay, i2c::master::I2c};

/// 7 位地址，ADO 脚接 GND 时为 0x68（接 VCC 是 0x69）。
const ADDRESS: u8 = 0x68;
/// 采样率分频：1 kHz / (1 + 4) = 200 Hz。
const REG_SMPLRT_DIV: u8 = 0x19;
/// 数字低通滤波：DLPF_CFG=3，加速度 44 Hz / 陀螺 42 Hz 带宽。
const REG_CONFIG: u8 = 0x1A;
/// 陀螺量程。
const REG_GYRO_CONFIG: u8 = 0x1B;
/// 加速度量程。
const REG_ACCEL_CONFIG: u8 = 0x1C;
/// 加速度 X 轴高字节，其后 14 字节是加速度、温度、陀螺的全部测量值。
const REG_ACCEL_XOUT_H: u8 = 0x3B;
/// 电源管理 1：bit7 复位、低 3 位选时钟源。
const REG_PWR_MGMT_1: u8 = 0x6B;
/// 芯片 ID。0x68 是 MPU-6050 / 0x70 是 MPU-6500，寄存器布局前 0x40 个字节一致，
/// 市面标着 MPU-6050 的模块实测多数是 0x70，两个都收。
const REG_WHO_AM_I: u8 = 0x75;
const WHO_AM_I_MPU6050: u8 = 0x68;
const WHO_AM_I_MPU6500: u8 = 0x70;

/// 一次采样的读取结果。
#[derive(Clone, Copy, Default)]
pub struct Sample {
    /// 三轴加速度，单位 mg（±2g 量程，1 g = 1000）。
    pub accel_mg: [i32; 3],
    /// 三轴角速度，单位 0.1 °/s（±250°/s 量程）。
    pub gyro_dps10: [i32; 3],
    /// 片上温度，单位 0.1 °C。
    pub temp_cd10: i32,
}

/// 挂在 I2C 上的 MPU-6050。
pub struct Mpu6050<'d> {
    i2c: I2c<'d, Blocking>,
    /// 累计读失败次数，只为把日志刷屏降到每 128 次一条。
    errors: u32,
}

impl<'d> Mpu6050<'d> {
    pub fn new(i2c: I2c<'d, Blocking>) -> Self {
        Self { i2c, errors: 0 }
    }

    /// 复位、唤醒并配好量程。返回 false 表示 I2C 不通或 ID 不对。
    pub fn init(&mut self, delay: &mut Delay) -> bool {
        if self.write(REG_PWR_MGMT_1, 0x80).is_err() {
            return false;
        }
        delay.delay_millis(100u32);

        // 时钟源选 X 轴陀螺（0x01），比内部 8 MHz 振荡器稳。
        let setup = [
            (REG_PWR_MGMT_1, 0x01),
            (REG_CONFIG, 0x03),
            (REG_SMPLRT_DIV, 0x04),
            (REG_GYRO_CONFIG, 0x00),
            (REG_ACCEL_CONFIG, 0x00),
        ];
        for (reg, value) in setup {
            if self.write(reg, value).is_err() {
                return false;
            }
        }

        match self.read_reg(REG_WHO_AM_I) {
            Ok(id) => {
                info!("mpu6050 whoami=0x{:02x}", id);
                id == WHO_AM_I_MPU6050 || id == WHO_AM_I_MPU6500
            }
            Err(()) => false,
        }
    }

    /// 突发读一次全部测量值，失败时返回 None（调用方保留上一帧的姿态）。
    pub fn read(&mut self) -> Option<Sample> {
        let mut buf = [0u8; 14];
        if self
            .i2c
            .write_read(ADDRESS, &[REG_ACCEL_XOUT_H], &mut buf)
            .is_err()
        {
            self.errors += 1;
            if self.errors % 128 == 1 {
                warn!("mpu6050 read failed ({} times)", self.errors);
            }
            return None;
        }

        let word = |index: usize| i16::from_be_bytes([buf[index], buf[index + 1]]) as i32;
        Some(Sample {
            accel_mg: [
                word(0) * 1000 / 16384,
                word(2) * 1000 / 16384,
                word(4) * 1000 / 16384,
            ],
            gyro_dps10: [word(8) * 10 / 131, word(10) * 10 / 131, word(12) * 10 / 131],
            // 手册：TEMP_degC = TEMP_OUT / 340 + 36.53
            temp_cd10: word(6) * 10 / 34 + 365,
        })
    }

    fn write(&mut self, reg: u8, value: u8) -> Result<(), ()> {
        self.i2c.write(ADDRESS, &[reg, value]).map_err(|_| ())
    }

    fn read_reg(&mut self, reg: u8) -> Result<u8, ()> {
        let mut value = [0u8; 1];
        self.i2c
            .write_read(ADDRESS, &[reg], &mut value)
            .map_err(|_| ())?;
        Ok(value[0])
    }
}
