//! 板端 Surface：ecsui 的 RGB565 帧缓冲 + 单槽输入事件，flush 时把脏区推给屏。
//!
//! 结构照 `ecsui/examples/sim/surface.rs`，区别是事件队列换成一个槽（每拍最多一个触点事件）。

use alloc::boxed::Box;

use ecsui::core::cache::InspectCaches;
use ecsui::render::RenderError;
use ecsui::render::texture::{ColorFormat, Texture};
use ecsui::surface::framebuf::FramebufSurface;
use ecsui::surface::{DisplayInfo, FramebufferAccess, InputEvent, Surface};
use ecsui::types::PhysicalRect;

use crate::display::{HEIGHT, WIDTH};

/// 递交脏区的回调：参数是整帧缓冲与要刷新的物理区域。
type FlushFn = Box<dyn FnMut(&[u8], PhysicalRect)>;

/// 屏后端。
pub struct BoardSurface {
    framebuffer: FramebufSurface<FlushFn>,
    /// 还没被 `App` 取走的输入事件。
    pending: Option<InputEvent>,
}

impl BoardSurface {
    /// `flush` 在每帧结束时被调用，负责把脏区写进屏。
    pub fn new(flush: impl FnMut(&[u8], PhysicalRect) + 'static) -> Self {
        Self {
            // RGB565Swapped 的字节序就是 ST7789 要的高字节在前，可以原样递交。
            framebuffer: FramebufSurface::with_format(
                WIDTH,
                HEIGHT,
                ColorFormat::RGB565Swapped,
                Box::new(flush),
            ),
            pending: None,
        }
    }

    /// 推一条输入事件，下一帧由 `App` 取走。
    pub fn push(&mut self, event: InputEvent) {
        self.pending = Some(event);
    }
}

impl InspectCaches for BoardSurface {}

impl Surface for BoardSurface {
    fn display_info(&self) -> DisplayInfo {
        self.framebuffer.display_info()
    }

    fn physical_size(&self) -> (u32, u32) {
        self.framebuffer.physical_size()
    }

    fn flush(&mut self, area: PhysicalRect) -> Result<(), RenderError> {
        self.framebuffer.flush(area)
    }

    fn poll_event(&mut self) -> Option<InputEvent> {
        self.pending.take()
    }
}

impl FramebufferAccess for BoardSurface {
    fn framebuffer(&mut self) -> Texture<'_> {
        self.framebuffer.framebuffer()
    }
}
