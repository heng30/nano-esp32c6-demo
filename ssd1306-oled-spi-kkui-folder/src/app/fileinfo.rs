//! 文件信息页：名字、大小、类型。

use kk_ui::{CustomPageHandler, InputAction, InputEvent, PageRoute, Runtime};

use crate::app::{Request, STATE, fmt_str};

/// 文件信息页。
pub struct FileInfo;

/// 文件信息页句柄。
pub static FILE_INFO: FileInfo = FileInfo;

impl CustomPageHandler for FileInfo {
    fn on_input(&self, _ui: &mut Runtime<'_>, _page: &'static PageRoute, event: InputEvent) {
        if matches!(event.action, InputAction::Ok | InputAction::Back) {
            STATE.with(|state| state.request = Some(Request::Back));
        }
    }

    fn on_draw(
        &self,
        ui: &mut Runtime<'_>,
        _page: &'static PageRoute,
        x_offset: i16,
        clip_x: i16,
        clip_width: u16,
    ) {
        let info = STATE.with(|state| state.info);
        let frame = ui.frame_mut();
        let height = frame.height().max(0) as u16;
        frame.set_clip(clip_x, 0, clip_width, height);
        let name = core::str::from_utf8(&info.name[..info.name_len]).unwrap_or("?");
        frame.draw_text(2 + x_offset, 0, name);
        if info.dir {
            frame.draw_text(2 + x_offset, 16, "directory");
        } else {
            let mut buf = [0u8; 24];
            let size = fmt_str(&mut buf, format_args!("{} bytes", info.size));
            frame.draw_text(2 + x_offset, 16, size);
        }
        let mut buf = [0u8; 24];
        let kind = fmt_str(
            &mut buf,
            format_args!("{}", if info.dir { "dir" } else { "file" }),
        );
        frame.draw_text(2 + x_offset, 32, kind);
        frame.draw_text(2 + x_offset, 48, "OK: back");
        frame.reset_clip();
    }
}
