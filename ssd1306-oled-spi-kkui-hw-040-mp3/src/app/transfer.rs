//! 传输进度页：上位机正在上传或下载时占屏，传完自动退回。

use kk_ui::{CustomPageHandler, Frame, PageRoute, Runtime, Shared, draw_progress_bar};

use crate::{card::Name, link};

/// 页面每帧的读数。
#[derive(Clone, Copy, PartialEq)]
struct Readout {
    /// 文件名。
    name: Name,
    /// 是不是上传（否则是下载）。
    up: bool,
    /// 已传字节。
    done: u32,
    /// 总字节。
    total: u32,
}

/// 进度页。
pub struct Page {
    /// 帧间读数。
    state: Shared<Option<Readout>>,
}

impl Page {
    /// 初始状态。
    pub const fn new() -> Self {
        Self {
            state: Shared::new(None),
        }
    }
}

/// 进度页句柄。
pub static PAGE: Page = Page::new();

impl CustomPageHandler for Page {
    fn on_tick(&self, _ui: &mut Runtime<'_>, _page: &'static PageRoute, _now: u32) -> bool {
        let progress = link::progress();
        let readout = progress.active.then(|| Readout {
            name: progress.name,
            up: progress.up,
            done: progress.done,
            total: progress.total,
        });
        if self.state.get() == readout {
            return false;
        }
        self.state.set(readout);
        true
    }

    fn on_draw(
        &self,
        ui: &mut Runtime<'_>,
        _page: &'static PageRoute,
        x_offset: i16,
        clip_x: i16,
        clip_width: u16,
    ) {
        let frame: &mut Frame<'_> = ui.frame_mut();
        let height = frame.height() as u16;
        frame.set_clip(clip_x, 0, clip_width, height);

        let Some(readout) = self.state.get() else {
            frame.reset_clip();
            return;
        };
        let x = 2 + x_offset;
        frame.draw_text(x, 0, if readout.up { "receiving" } else { "sending" });
        frame.draw_text(x, 16, readout.name.as_str());
        let permille = if readout.total == 0 {
            0
        } else {
            ((readout.done as u64 * 1000) / readout.total as u64).min(1000) as u16
        };
        draw_progress_bar(frame, x, 36, 124, 8, permille, 1000);
        let mut buf = [0u8; 40];
        let text = crate::card::fmt_str(
            &mut buf,
            format_args!("{} / {} KB", readout.done >> 10, readout.total >> 10),
        );
        frame.draw_text(x, 48, text);

        frame.reset_clip();
    }
}
