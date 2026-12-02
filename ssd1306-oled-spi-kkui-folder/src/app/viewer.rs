//! 文本查看页与图片页。

use kk_ui::{CustomPageHandler, InputAction, InputEvent, PageRoute, Runtime};

use crate::app::{FILE_BUF, IMAGE, Request, STATE, bmp, fmt_str};

/// 一行最多几格：ASCII 记 1 格、汉字记 2 格；右侧留 8 px 给滚动条。
const LINE_CELLS: usize = 15;
/// 一屏几行。
const TEXT_ROWS: usize = 4;
/// 滚动条左边缘。
const BAR_X: i16 = 124;

/// 按显示宽度切行，回调拿到行号与内容；返回 `false` 提前结束。
pub fn each_line(text: &str, mut visit: impl FnMut(usize, &str) -> bool) {
    let mut start = 0;
    let mut cells = 0;
    let mut line = 0;
    let mut index = 0;
    while index < text.len() {
        let Some(ch) = text[index..].chars().next() else {
            break;
        };
        if ch == '\n' {
            if !visit(line, trim(&text[start..index])) {
                return;
            }
            line += 1;
            index += 1;
            start = index;
            cells = 0;
            continue;
        }
        // 回车与制表直接吞掉，别让它占一格
        if ch == '\r' || ch == '\t' {
            index += 1;
            start = index.max(start);
            continue;
        }
        let width = if (ch as u32) < 0x2E80 { 1 } else { 2 };
        if cells + width > LINE_CELLS {
            if !visit(line, trim(&text[start..index])) {
                return;
            }
            line += 1;
            start = index;
            cells = 0;
        }
        cells += width;
        index += ch.len_utf8();
    }
    let tail = trim(&text[start.min(text.len())..]);
    if !tail.is_empty() {
        let _ = visit(line, tail);
    }
}

/// 去掉行尾回车。
fn trim(line: &str) -> &str {
    line.trim_end_matches('\r')
}

/// 文本一共几行。
pub fn total_lines(text: &str) -> usize {
    let mut count = 0;
    each_line(text, |_, _| {
        count += 1;
        true
    });
    count
}

/// 文本查看页。
pub struct TextView;

/// 文本页句柄。
pub static TEXT: TextView = TextView;

impl CustomPageHandler for TextView {
    fn on_input(&self, ui: &mut Runtime<'_>, _page: &'static PageRoute, event: InputEvent) {
        let steps = event.steps as usize;
        let total = STATE.with(|state| state.text_total);
        // 一屏放得下就不滚：能滚到的最远处是「末尾那行停在屏底」
        let last = total.saturating_sub(TEXT_ROWS);
        let mut redraw = false;
        STATE.with(|state| match event.action {
            InputAction::Up => {
                state.scroll = state.scroll.saturating_sub(steps);
                redraw = true;
            }
            InputAction::Down => {
                state.scroll = (state.scroll + steps).min(last);
                redraw = true;
            }
            // 确定与长按确定都退出本页，免得看不出长按的区别
            InputAction::Ok | InputAction::Back => state.request = Some(Request::Back),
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
        let (len, scroll, total) =
            STATE.with(|state| (state.text_len, state.scroll, state.text_total));
        let frame = ui.frame_mut();
        let height = frame.height().max(0) as u16;
        frame.set_clip(clip_x, 0, clip_width, height);
        FILE_BUF.with(|buf| {
            let text = core::str::from_utf8(&buf[..len]).unwrap_or("");
            let mut line = 0;
            each_line(text, |_, content| {
                if line >= scroll && line < scroll + TEXT_ROWS {
                    frame.draw_text(2 + x_offset, ((line - scroll) as i16) * 16, content);
                }
                line += 1;
                line < scroll + TEXT_ROWS
            });
        });
        // 总行数超过一屏才画滚动条
        if total > TEXT_ROWS {
            frame.draw_vline(BAR_X + x_offset, 0, height);
            let thumb = (usize::from(height) * TEXT_ROWS / total) as u16;
            let y = (usize::from(height) * scroll / total) as i16;
            frame.draw_box(BAR_X - 1 + x_offset, y, 4, thumb.max(2));
        }
        frame.reset_clip();
    }
}

/// 图片页。
pub struct ImageView;

/// 图片页句柄。
pub static IMAGE_VIEW: ImageView = ImageView;

impl CustomPageHandler for ImageView {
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
        let frame = ui.frame_mut();
        let height = frame.height().max(0) as u16;
        frame.set_clip(clip_x, 0, clip_width, height);
        IMAGE.with(|image| {
            for y in 0..bmp::HEIGHT {
                for x in 0..bmp::WIDTH {
                    if image[(y / 8) * bmp::WIDTH + x] & (1 << (y % 8)) != 0 {
                        frame.draw_pixel(x as i16 + x_offset, y as i16);
                    }
                }
            }
        });
        frame.reset_clip();
    }
}

/// 图片页的格式说明行（README 里引用，避免字符串重复）。
pub fn _format_note(buf: &mut [u8]) -> &str {
    fmt_str(buf, format_args!("BMP 1/24 bit"))
}
