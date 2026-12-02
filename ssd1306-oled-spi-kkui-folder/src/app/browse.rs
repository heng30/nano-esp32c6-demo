//! 文件夹列表页：`..`、`+ NEW` 与当前目录的条目。
//!
//! 上/下移动光标，确定执行，长按确定打开条目动作菜单（打开 / 信息 / 删除）。

use kk_ui::{CustomPageHandler, InputAction, InputEvent, PageRoute, Runtime};

use crate::app::{Request, STATE, VISIBLE_ROWS, copy_name, draw_row, row_count, scroll_of};

/// 列表页。
pub struct Browse;

/// 列表页句柄。
pub static BROWSE: Browse = Browse;

impl CustomPageHandler for Browse {
    fn on_input(&self, ui: &mut Runtime<'_>, _page: &'static PageRoute, event: InputEvent) {
        let steps = event.steps as usize;
        // 列表首尾相接：越过末行回到第一行，反之亦然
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
            // 固定行（`..` / `+ NEW`）直接执行，条目先弹动作菜单
            InputAction::Ok => {
                state.request = Some(if state.cursor < 2 {
                    Request::Open
                } else {
                    Request::Actions
                });
            }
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
        // kk-ui 在 draw_scene 里已经清过屏，这里再清会把转场中另一页擦掉；
        // 只用裁剪窗口 + 视差偏移画自己那一半。
        let frame = ui.frame_mut();
        let height = frame.height().max(0) as u16;
        frame.set_clip(clip_x, 0, clip_width, height);
        let (cursor, scroll, count) =
            STATE.with(|state| (state.cursor, scroll_of(state.cursor), state.count));
        let mut name = [0u8; 13];
        for row in 0..VISIBLE_ROWS {
            let index = scroll + row;
            if index >= count + 2 {
                break;
            }
            let text: &str = match index {
                0 => "..",
                1 => "+ NEW",
                _ => {
                    let len =
                        STATE.with(|state| copy_name(&state.entries[index - 2].name, &mut name));
                    core::str::from_utf8(&name[..len]).unwrap_or("?")
                }
            };
            draw_row(frame, x_offset, row as i16 * 16, text, index == cursor);
        }
        frame.reset_clip();
    }
}
