use crate::mapper::Mapper;

use super::Ppu;

impl Ppu {
    // ---- On-the-fly background pixel computation ----
    fn compute_bg_pixel(&self, x: u16, y: u16, mapper: &mut Mapper) -> (u8, u8) {
        // Use render_v (snapshot of v at last sync point) instead of t.
        // During visible rendering, $2005 writes modify t but the real PPU
        // defers scroll changes to sync points:
        //   - Cycle 257: copy_horizontal (t → v coarse_x/fine_x)
        //   - Cycle 0 of prerender: copy_vertical (t → v coarse_y/fine_y)
        // Using render_v ensures scroll updates take effect at the correct
        // scanline boundary, fixing Castlevania II scroll corruption.
        let coarse_x = self.render_v & 0x001F;
        let coarse_y = (self.render_v >> 5) & 0x001F;
        let fine_y = (self.render_v >> 12) & 0x0007;
        let nt = (self.render_v >> 10) & 0x0003;

        let world_x = (coarse_x << 3) + self.render_fine_x as u16 + x;
        let world_y = (coarse_y << 3) + fine_y + y;

        let mirroring = mapper.mirroring();
        let mut actual_nt = nt;
        if (world_x >> 8) & 1 != 0 {
            actual_nt ^= 1;
        }
        let coarse_y_calc = world_y >> 3;
        if (coarse_y_calc / 30) & 1 != 0 {
            actual_nt ^= 2;
        }

        let tile_x = (world_x >> 3) & 31;
        let tile_y = (coarse_y_calc % 30) & 31;
        let pixel_x = world_x & 7;
        let pixel_y = world_y & 7;

        let nt_base = 0x2000 | (actual_nt << 10);
        let nt_addr = nt_base | (tile_y << 5) | tile_x;
        let tile_index = self.ppu_read_nt(nt_addr, mirroring);

        let bg_table = if self.ctrl & 0x10 != 0 {
            0x1000
        } else {
            0x0000
        };
        let tile_addr = bg_table | ((tile_index as u16) << 4) | pixel_y;
        let low = mapper.ppu_read(tile_addr);
        let high = mapper.ppu_read(tile_addr | 0x0008);

        let shift = 7 - pixel_x;
        let pixel = ((high >> shift) & 1) << 1 | ((low >> shift) & 1);

        if pixel == 0 {
            (0, self.palette[0])
        } else {
            let attr_addr = nt_base | 0x03C0 | ((tile_y >> 2) << 3) | (tile_x >> 2);
            let attr = self.ppu_read_nt(attr_addr, mirroring);
            let s = ((tile_x >> 1) & 1) << 1 | ((tile_y >> 1) & 1) << 2;
            let pal_group = (attr >> s) & 3;
            (
                pixel,
                self.palette[((pal_group as usize) << 2) | pixel as usize],
            )
        }
    }

    pub(super) fn evaluate_sprites_for(&mut self, sl: u16) {
        self.sprite_count = 0;
        if self.mask & 0x10 == 0 {
            return;
        }
        let sprite_h = if self.ctrl & 0x20 != 0 { 16 } else { 8 };
        for i in (0..0x100).step_by(4) {
            let sy = self.oam[i] as u16;
            if sy <= sl && sl < sy + sprite_h {
                if self.sprite_count < 8 {
                    self.sprite_indices[self.sprite_count as usize] = (i >> 2) as u8;
                    self.sprite_count += 1;
                } else {
                    self.status |= 0x20;
                }
            }
        }
    }

    pub(super) fn fetch_bg_tile(&mut self, mapper: &mut Mapper) {
        let tile_x = self.v & 0x001F;
        let tile_y = (self.v >> 5) & 0x001F;
        let fine_y = (self.v >> 12) & 0x0007;
        let nt = (self.v >> 10) & 0x0003;
        let (_, attr_bits, pat_low, pat_high) =
            self.fetch_tile_pattern(tile_x, tile_y, fine_y, nt, mapper);
        self.bg_shift_low = (self.bg_shift_low & 0x00FF) | ((pat_low as u16) << 8);
        self.bg_shift_high = (self.bg_shift_high & 0x00FF) | ((pat_high as u16) << 8);
        self.bg_attr_shift_low =
            (self.bg_attr_shift_low & 0x00FF) | (((attr_bits & 1) as u16) << 8);
        self.bg_attr_shift_high =
            (self.bg_attr_shift_high & 0x00FF) | ((((attr_bits >> 1) & 1) as u16) << 8);
    }

    #[allow(clippy::too_many_arguments)]
    fn fetch_tile_pattern(
        &self,
        tile_x: u16,
        tile_y: u16,
        fine_y: u16,
        nt: u16,
        mapper: &mut Mapper,
    ) -> (u8, u8, u8, u8) {
        let mirroring = mapper.mirroring();
        let nt_base = 0x2000 | (nt << 10);
        let nt_byte = self.ppu_read_nt(nt_base | (tile_y << 5) | tile_x, mirroring);
        let attr = self.ppu_read_nt(
            nt_base | 0x03C0 | ((tile_y >> 2) << 3) | (tile_x >> 2),
            mirroring,
        );
        let attr_shift = ((tile_x & 2) >> 1) | ((tile_y & 2) << 1);
        let attr_bits = (attr >> attr_shift) & 3;
        let bg_table = if self.ctrl & 0x10 != 0 {
            0x1000
        } else {
            0x0000
        };
        let tile_addr = bg_table | ((nt_byte as u16) << 4) | fine_y;
        let pat_low = mapper.ppu_read(tile_addr);
        let pat_high = mapper.ppu_read(tile_addr | 0x0008);
        (nt_byte, attr_bits, pat_low, pat_high)
    }
}

// ---- 整行渲染 ----
// 逐像素版本每帧要做 61440 次坐标运算 + 3~5 次 mapper 读取；这里改成每 8 像素块
// 只查一次 nametable/attribute/pattern，精灵图案也按行预取。行为与 `render_pixel`
// 逐像素等价（跨 nametable 边界的块回退到逐像素路径）。

/// 一行背景的预取结果。
struct BgRow {
    /// 每 8 像素块的图案低位面。
    low: [u8; 32],
    /// 每 8 像素块的图案高位面。
    high: [u8; 32],
    /// 每 8 像素块的调色板组（0..=3）。
    attr: [u8; 32],
    /// 跨 nametable 256 像素边界的块（位图），这些块逐像素回退。
    crossing: u32,
    /// 跨界块的下标；`u8::MAX` 表示本行没有跨界块。
    cross_k: u8,
    /// 跨界块 8 个像素的背景像素值（0..=3）。
    cross_pixel: [u8; 8],
    /// 跨界块 8 个像素的背景颜色（调色板索引）。
    cross_colour: [u8; 8],
}

/// 一行里缺失的精灵信息，按行预取。
#[derive(Clone, Copy)]
struct SpriteRow {
    /// 精灵左边缘 x。
    x: u16,
    /// 本行图案低位面。
    low: u8,
    /// 本行图案高位面。
    high: u8,
    /// 属性字节：调色板组、翻转、前后层。
    attr: u8,
    /// 是否是 0 号精灵（sprite 0 hit 只认它）。
    zero: bool,
}

impl Ppu {
    /// 取一行背景：世界坐标只算一次，每 8 像素块查一次表。
    fn build_bg_row(&self, y: u16, mapper: &mut Mapper) -> BgRow {
        let mut row = BgRow {
            low: [0; 32],
            high: [0; 32],
            attr: [0; 32],
            crossing: 0,
            cross_k: u8::MAX,
            cross_pixel: [0; 8],
            cross_colour: [0; 8],
        };
        let coarse_x = self.render_v & 0x001F;
        let coarse_y = (self.render_v >> 5) & 0x001F;
        let fine_y = (self.render_v >> 12) & 0x0007;
        let nt = (self.render_v >> 10) & 0x0003;
        let mirroring = mapper.mirroring();

        let world_y = (coarse_y << 3) + fine_y + y;
        let coarse_y_calc = world_y >> 3;
        let tile_y = (coarse_y_calc % 30) & 31;
        let pixel_y = world_y & 7;
        let bg_table = if self.ctrl & 0x10 != 0 { 0x1000 } else { 0x0000 };
        let vbase = (coarse_x << 3) + self.render_fine_x as u16;

        for k in 0..32u16 {
            let world_x = vbase + k * 8;
            // 块内 8 像素跨了 nametable 的 256 像素边界：这 8 个像素逐像素算好存下来。
            // 一行最多跨一次（world_x 最大 510，够不到 512）。
            if (world_x >> 8) != ((world_x + 7) >> 8) {
                row.crossing |= 1 << k;
                row.cross_k = k as u8;
                for off in 0..8u16 {
                    let (pixel, colour) = self.compute_bg_pixel(k * 8 + off, y, mapper);
                    row.cross_pixel[off as usize] = pixel;
                    row.cross_colour[off as usize] = colour;
                }
                continue;
            }
            let mut actual_nt = nt;
            if (world_x >> 8) & 1 != 0 {
                actual_nt ^= 1;
            }
            if (coarse_y_calc / 30) & 1 != 0 {
                actual_nt ^= 2;
            }
            let tile_x = (world_x >> 3) & 31;
            let nt_base = 0x2000 | (actual_nt << 10);
            let tile_index = self.ppu_read_nt(nt_base | (tile_y << 5) | tile_x, mirroring);
            let tile_addr = bg_table | ((tile_index as u16) << 4) | pixel_y;
            let k = k as usize;
            row.low[k] = mapper.ppu_read(tile_addr);
            row.high[k] = mapper.ppu_read(tile_addr | 0x0008);
            let attr_addr = nt_base | 0x03C0 | ((tile_y >> 2) << 3) | (tile_x >> 2);
            let attr = self.ppu_read_nt(attr_addr, mirroring);
            let shift = ((tile_x >> 1) & 1) << 1 | ((tile_y >> 1) & 1) << 2;
            row.attr[k] = (attr >> shift) & 3;
        }
        row
    }

    /// 预取本行入选精灵的图案。`pixel_y` 只依赖扫描线，行内不变。
    fn build_sprite_row(&self, mapper: &mut Mapper) -> ([SpriteRow; 8], usize) {
        let mut rows = [SpriteRow {
            x: 0,
            low: 0,
            high: 0,
            attr: 0,
            zero: false,
        }; 8];
        let use_16 = self.ctrl & 0x20 != 0;
        let sprite_h = if use_16 { 16u16 } else { 8u16 };
        let sl = self.scanline;
        for si in 0..self.sprite_count as usize {
            let idx = self.sprite_indices[si];
            let oi = idx as usize * 4;
            let sy = self.oam[oi] as u16;
            let tile = self.oam[oi + 1] as u16;
            let attr = self.oam[oi + 2];
            let sx = self.oam[oi + 3] as u16;
            let flip_y = attr & 0x80 != 0;
            let sy_off = sl.wrapping_sub(sy) as u8;
            let pixel_y = if flip_y {
                (sprite_h as u8).wrapping_sub(1).wrapping_sub(sy_off)
            } else {
                sy_off
            };
            let tile_addr = if use_16 {
                let bank = if tile & 1 != 0 { 0x1000 } else { 0x0000 };
                let base_tile = tile & 0xFE;
                let bottom = u16::from(pixel_y >= 8);
                let fine_y = pixel_y & 7;
                bank | ((base_tile + bottom) << 4) | fine_y as u16
            } else {
                let bank = if self.ctrl & 0x08 != 0 {
                    0x1000
                } else {
                    0x0000
                };
                bank | (tile << 4) | pixel_y as u16
            };
            rows[si] = SpriteRow {
                x: sx,
                low: mapper.ppu_read(tile_addr),
                high: mapper.ppu_read(tile_addr | 8),
                attr,
                zero: idx == 0,
            };
        }
        (rows, self.sprite_count as usize)
    }

    /// 一次渲染一整条可见扫描线，写进 `frame`。
    #[cfg_attr(feature = "iram", unsafe(link_section = ".rwtext"))]
pub(super) fn render_scanline(&mut self, y: u16, mapper: &mut Mapper) {
        // 采样渲染：不在位图里的扫描线直接跳过（状态机照常推进）。
        let (x0, step) = match self.sample {
            Some((x0, step, rows)) => {
                let sl = y as usize;
                if rows[sl >> 6] & (1u64 << (sl & 63)) == 0 {
                    return;
                }
                (x0, step)
            }
            None => (0, 1),
        };
        let bg_enabled = self.mask & 0x08 != 0;
        let show_left_bg = self.mask & 0x02 != 0;
        let sprites_enabled = self.mask & 0x10 != 0;
        let show_left_sprites = self.mask & 0x04 != 0;

        let bg = if bg_enabled {
            self.build_bg_row(y, mapper)
        } else {
            BgRow {
                low: [0; 32],
                high: [0; 32],
                attr: [0; 32],
                crossing: 0,
                cross_k: u8::MAX,
                cross_pixel: [0; 8],
                cross_colour: [0; 8],
            }
        };
        let (sprites, sprite_count) = if sprites_enabled {
            self.build_sprite_row(mapper)
        } else {
            (
                [SpriteRow {
                    x: 0,
                    low: 0,
                    high: 0,
                    attr: 0,
                    zero: false,
                }; 8],
                0,
            )
        };
        // 本行哪些列有精灵覆盖（256 位位图）：没有精灵的列跳过整段精灵循环。
        let mut sprite_cols = [0u64; 4];
        for sprite in &sprites[..sprite_count] {
            for sx in sprite.x..(sprite.x + 8).min(256) {
                sprite_cols[(sx >> 6) as usize] |= 1u64 << (sx & 63);
            }
        }
        // 下面不再借 `self`：调色板拷到局部，画布按行切片直写。
        let palette = self.palette;
        let mut sprite_zero_hit = false;
        let vbase = (self.render_v & 0x001F) << 3 | self.render_fine_x as u16;
        let base = y as usize * 256;
        let row = &mut self.frame[base..base + 256];

        let mut x = x0 as usize;
        while x < 256 {
            let (bg_pixel, bg_colour) = if !bg_enabled {
                (0, palette[0])
            } else if !show_left_bg && x < 8 {
                (0, palette[0])
            } else {
                let k = x >> 3;
                if bg.crossing & (1 << k) != 0 {
                    if k as u8 == bg.cross_k {
                        (bg.cross_pixel[x & 7], bg.cross_colour[x & 7])
                    } else {
                        (0, palette[0])
                    }
                } else {
                    let bit = 7 - ((vbase + x as u16) & 7);
                    let pixel = ((bg.high[k] >> bit) & 1) << 1 | ((bg.low[k] >> bit) & 1);
                    if pixel == 0 {
                        (0, palette[0])
                    } else {
                        let group = bg.attr[k] as usize;
                        (pixel, palette[(group << 2) | pixel as usize])
                    }
                }
            };

            let mut colour = bg_colour;
            if sprites_enabled
                && (show_left_sprites || x >= 8)
                && (sprite_cols[x >> 6] >> (x & 63)) & 1 != 0
            {
                let xu = x as u16;
                for sprite in &sprites[..sprite_count] {
                    if xu < sprite.x || xu >= sprite.x + 8 {
                        continue;
                    }
                    let offset = (xu - sprite.x) as u8;
                    let shift = if sprite.attr & 0x40 != 0 {
                        offset
                    } else {
                        7 - offset
                    };
                    let pixel = ((sprite.high >> shift) & 1) << 1 | ((sprite.low >> shift) & 1);
                    if pixel == 0 {
                        continue;
                    }
                    if sprite.zero && bg_pixel != 0 && x != 255 {
                        sprite_zero_hit = true;
                    }
                    let behind = sprite.attr & 0x20 != 0;
                    colour = if behind && bg_pixel != 0 {
                        bg_colour
                    } else {
                        let group = (sprite.attr & 0x03) as usize;
                        palette[0x10 | (group << 2) | pixel as usize]
                    };
                    break;
                }
            }
            row[x] = colour;
            x += step as usize;
        }

        if sprite_zero_hit && self.sprite_zero_hit_possible {
            self.status |= 0x40;
            self.sprite_zero_hit_possible = false;
        }
    }
}
