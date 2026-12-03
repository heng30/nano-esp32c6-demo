//! MP3 列表页：`..` 与当前目录里的子目录 / `.mp3`。

use kk_ui::{CustomPageHandler, InputAction, InputEvent, PageRoute, Runtime};

use crate::{
    app::{Request, STATE, VISIBLE_ROWS, draw_row, row_count, row_text, scroll_of},
    card::NAME_LEN,
};

/// 列表页。
pub struct Browse;

/// 列表页句柄。
pub static BROWSE: Browse = Browse;

impl CustomPageHandler for Browse {
    fn on_enter(&self, ui: &mut Runtime<'_>, _page: &'static PageRoute) {
        // 回到列表时把光标落在正在播放的那首上；找不到（换了目录、还没播过）就不动
        let file = crate::player::now().file;
        let index = STATE.with(|state| {
            state.entries[..state.count]
                .iter()
                .position(|entry| !entry.dir && entry.name == file)
        });
        if let Some(index) = index {
            STATE.with(|state| state.cursor = index + 1);
            ui.invalidate();
        }
    }

    fn on_input(&self, ui: &mut Runtime<'_>, _page: &'static PageRoute, event: InputEvent) {
        let steps = event.steps as usize;
        // 首尾相接：越过末行回到第一行，反之亦然
        let rows = row_count().max(1);
        let mut redraw = false;
        STATE.with(|state| match event.action {
            InputAction::Up => {
                state.cursor = (state.cursor + rows - steps % rows) % rows;
                redraw = true;
            }
            InputAction::Down => {
                state.cursor = (state.cursor + steps) % rows;
                redraw = true;
            }
            InputAction::Ok => state.request = Some(Request::Open),
            InputAction::Back => state.request = Some(Request::Back),
            // 左右在分发前已折成上下，页面收不到。
            InputAction::Left | InputAction::Right => {}
        });
        if redraw {
            ui.invalidate();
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
        // kk-ui 在 draw_scene 里已经清过屏，这里只用裁剪窗口 + 视差偏移画自己那一半。
        let frame = ui.frame_mut();
        let height = frame.height().max(0) as u16;
        frame.set_clip(clip_x, 0, clip_width, height);
        let (cursor, scroll, count) =
            STATE.with(|state| (state.cursor, scroll_of(state.cursor), state.count));
        let mut name = [0u8; NAME_LEN];
        for row in 0..VISIBLE_ROWS {
            let index = scroll + row;
            if index >= count + 1 {
                break;
            }
            let text: &str = row_text(index, &mut name);
            draw_row(frame, x_offset, row as i16 * 16, text, index == cursor);
        }
        frame.reset_clip();
    }
}
