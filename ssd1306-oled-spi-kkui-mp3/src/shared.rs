//! 单线程共享状态：整个程序只有一个主循环，UI 回调也在它里面嵌套调用，
//! 所以用 `UnsafeCell` 顶替锁，约定「同一时刻只有一条访问路径」。
//!
//! 与 kk-ui 自己的 `Shared<T>` 是同一套约定：只在主循环里顺序访问，不跨中断。

use core::cell::UnsafeCell;

/// 单线程共享槽位。
pub struct Shared<T> {
    /// 被保护的取值。
    value: UnsafeCell<T>,
}

// SAFETY: 访问一律经过 [`Shared::with`]，调用方保证不重入。
unsafe impl<T> Sync for Shared<T> {}

impl<T> Shared<T> {
    /// 用初值建槽位。
    pub const fn new(value: T) -> Self {
        Self {
            value: UnsafeCell::new(value),
        }
    }

    /// 借用一次，闭包返回什么就返回什么。
    pub fn with<R>(&self, f: impl FnOnce(&mut T) -> R) -> R {
        // SAFETY: 见模块顶部约定，调用方不重入。
        unsafe { f(&mut *self.value.get()) }
    }
}
