//! Showing pictures in the terminal: what it can show, and drawing a picture each way
//! (`config::Pictures`).

use image::{DynamicImage, RgbaImage};
use ratatui::buffer::Buffer;
use ratatui::layout::{Rect, Size};
use ratatui::style::{Color, Style};
use ratatui::widgets::Widget;
use ratatui_image::picker::{Picker, ProtocolType};
use ratatui_image::protocol::Protocol;
use ratatui_image::{Image, Resize};

use crate::config::Pictures;

/// What this terminal can show.
pub struct Support {
    /// Its own graphics (kitty, sixel, iTerm2), found by asking it; with how to draw them.
    pub graphics: Option<Picker>,
}

impl Support {
    /// Asks the terminal (it must be in raw mode, and its answers not yet read as input).
    pub fn detect() -> Support {
        let graphics = Picker::from_query_stdio().ok().filter(|p| p.protocol_type() != ProtocolType::Halfblocks);
        Support { graphics }
    }

    /// The name of the terminal's graphics, if it has some.
    pub fn graphics_name(&self) -> Option<&'static str> {
        self.graphics.as_ref().map(|p| match p.protocol_type() {
            ProtocolType::Kitty => "kitty graphics",
            ProtocolType::Sixel => "sixel graphics",
            ProtocolType::Iterm2 => "iTerm2 images",
            ProtocolType::Halfblocks => "half-blocks",
        })
    }
}

/// A picture made ready to draw at a size, one of the ways.
pub enum Drawn {
    Nothing,
    Ascii(Vec<Vec<(char, Color)>>),
    Protocol(Box<Protocol>),
}

/// Prepares `picture` to fill at most `size` cells, the way `how` says (terminal graphics
/// fall back to half-blocks where there are none).
pub fn prepare(picture: &DynamicImage, how: Pictures, size: Size, support: &Support) -> Drawn {
    let picker = match how {
        Pictures::Off => return Drawn::Nothing,
        Pictures::Ascii => return Drawn::Ascii(ascii(&picture.to_rgba8(), size)),
        Pictures::Halfblocks => Picker::halfblocks(),
        Pictures::Graphics => support.graphics.clone().unwrap_or_else(Picker::halfblocks),
    };
    match picker.new_protocol(picture.clone(), size, Resize::Fit(None)) {
        Ok(protocol) => Drawn::Protocol(Box::new(protocol)),
        Err(_) => Drawn::Nothing,
    }
}

impl Widget for &Drawn {
    fn render(self, area: Rect, buf: &mut Buffer) {
        match self {
            Drawn::Nothing => {}
            Drawn::Protocol(protocol) => Image::new(protocol).render(area, buf),
            Drawn::Ascii(rows) => {
                for (y, row) in rows.iter().enumerate().take(area.height as usize) {
                    for (x, &(ch, color)) in row.iter().enumerate().take(area.width as usize) {
                        let cell = &mut buf[(area.x + x as u16, area.y + y as u16)];
                        cell.set_char(ch).set_style(Style::default().fg(color));
                    }
                }
            }
        }
    }
}

/// `picture` as coloured characters, the denser the brighter, fitting `size` cells and keeping
/// its shape (a cell is about twice as tall as it is wide).
pub fn ascii(picture: &RgbaImage, size: Size) -> Vec<Vec<(char, Color)>> {
    const RAMP: &[char] = &[' ', '.', ':', '-', '=', '+', '*', '#', '%', '@'];
    let (w, h) = (picture.width().max(1) as f64, picture.height().max(1) as f64);
    let scale = (size.width as f64 / w).min(size.height as f64 * 2.0 / h);
    let (cols, rows) = (((w * scale).round() as usize).max(1), ((h * scale / 2.0).round() as usize).max(1));
    (0..rows)
        .map(|row| {
            (0..cols)
                .map(|col| {
                    // The average of the pixels the cell covers.
                    let (x0, x1) =
                        ((col as f64 * w / cols as f64) as u32, (((col + 1) as f64 * w / cols as f64) as u32));
                    let (y0, y1) =
                        ((row as f64 * h / rows as f64) as u32, (((row + 1) as f64 * h / rows as f64) as u32));
                    let mut sum = [0u64; 4];
                    let mut n = 0u64;
                    for y in y0..y1.max(y0 + 1).min(picture.height()) {
                        for x in x0..x1.max(x0 + 1).min(picture.width()) {
                            let p = picture.get_pixel(x, y).0;
                            let alpha = p[3] as u64;
                            for i in 0..3 {
                                sum[i] += p[i] as u64 * alpha / 255;
                            }
                            sum[3] += alpha;
                            n += 1;
                        }
                    }
                    let n = n.max(1);
                    let [r, g, b] = [sum[0] / n, sum[1] / n, sum[2] / n].map(|v| v as u8);
                    let light = (r as u32 * 299 + g as u32 * 587 + b as u32 * 114) / 1000;
                    let coverage = sum[3] / n;
                    let level = (light * coverage as u32 / 255) as usize * (RAMP.len() - 1) / 255;
                    (RAMP[level.max(if coverage > 64 { 1 } else { 0 })], Color::Rgb(r, g, b))
                })
                .collect()
        })
        .collect()
}

/// A small picture to show what each way of drawing looks like: a sunset over hills.
pub fn sample() -> DynamicImage {
    let (w, h) = (300u32, 200u32);
    DynamicImage::ImageRgba8(RgbaImage::from_fn(w, h, |x, y| {
        let (fx, fy) = (x as f32 / w as f32, y as f32 / h as f32);
        let hill = 0.72 + 0.08 * (fx * 9.0).sin() + 0.05 * (fx * 3.3 + 1.0).cos();
        let sun = ((fx - 0.62).powi(2) + ((fy - 0.5) * 1.5).powi(2)).sqrt();
        let px = if fy > hill {
            [30 + (fx * 40.0) as u8, 110 - (fy * 40.0) as u8, 60, 255]
        } else if sun < 0.13 {
            [255, 214 - (sun * 300.0) as u8, 90, 255]
        } else {
            let t = fy / hill;
            [(40.0 + 215.0 * t) as u8, (60.0 + 90.0 * t) as u8, (150.0 - 40.0 * t) as u8, 255]
        };
        image::Rgba(px)
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ascii_keeps_the_shape_and_shows_light_as_density() {
        let picture = RgbaImage::from_fn(40, 20, |x, _| {
            if x < 20 { image::Rgba([0, 0, 0, 255]) } else { image::Rgba([255, 255, 255, 255]) }
        });
        let rows = ascii(&picture, Size::new(20, 20));
        // 40x20 pixels in cells twice as tall as wide: 20 across, 5 down.
        assert_eq!((rows[0].len(), rows.len()), (20, 5));
        assert_eq!(rows[0][0].0, '.', "dark is sparse (but there)");
        assert_eq!(rows[0][19].0, '@', "light is dense");
        assert_eq!(rows[0][19].1, Color::Rgb(255, 255, 255));
    }
}
