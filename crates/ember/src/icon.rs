//! Draws the tray icon: one or two temperatures on a rounded badge.

use ember_core::palette::{Rgb, SURFACE, mix};
use ksni::Icon;

/// The digits 0 to 9 of Inter Display Bold side by side, one byte of coverage
/// per pixel.
const DIGITS: &[u8] = include_bytes!("../assets/digits.gray");
const CELL_W: usize = 58;
const CELL_H: usize = 72;

/// The usual bar sizes, so the bar seldom has to scale and blur one.
const SIZES: [usize; 5] = [22, 24, 32, 48, 64];

/// A temperature and the colour behind it.
pub type Row = (Option<f32>, Rgb);

/// The rows share the badge's height, top to bottom.
pub fn badge(rows: &[Row]) -> Vec<Icon> {
    SIZES.iter().map(|&size| draw(size, rows)).collect()
}

fn draw(size: usize, rows: &[Row]) -> Icon {
    let side = size as f32;
    let band = side / rows.len() as f32;
    let digits: Vec<_> =
        rows.iter().map(|(celsius, _)| celsius.map(|c| Digits::fit(c, side, band))).collect();
    let mut data = Vec::with_capacity(size * size * 4);
    for y in 0..size {
        let row = y * rows.len() / size;
        let within = y as f32 - row as f32 * band;
        for x in 0..size {
            let ink = match &digits[row] {
                Some(digits) => digits.coverage(x as f32, within),
                None => dash(x as f32 + 0.5, within + 0.5, side, band),
            };
            let alpha = rounded(x as f32 + 0.5, y as f32 + 0.5, side);
            data.push((alpha * 255.0).round() as u8);
            data.extend(mix(rows[row].1, SURFACE, ink));
        }
    }
    Icon { width: size as i32, height: size as i32, data }
}

/// Coverage of a full-size rounded square at a pixel centre.
fn rounded(x: f32, y: f32, side: f32) -> f32 {
    let radius = side * 0.25;
    let past = |v: f32| ((v - side / 2.0).abs() - (side / 2.0 - radius)).max(0.0);
    (radius - past(x).hypot(past(y)) + 0.5).clamp(0.0, 1.0)
}

fn dash(x: f32, y: f32, side: f32, band: f32) -> f32 {
    let inside = |distance: f32, half: f32| (half - distance.abs() + 0.5).clamp(0.0, 1.0);
    inside(x - side / 2.0, side * 0.2) * inside(y - band / 2.0, side * 0.05)
}

struct Digits {
    values: Vec<usize>,
    left: f32,
    top: f32,
    width: f32,
    height: f32,
    advance: f32,
}

impl Digits {
    /// Two digits nearly fill their band; three are squeezed into its width.
    fn fit(celsius: f32, side: f32, band: f32) -> Self {
        let text = format!("{:.0}", celsius.clamp(0.0, 999.0));
        let values: Vec<_> = text.bytes().map(|b| usize::from(b - b'0')).collect();
        let count = values.len() as f32;
        // A thinner band needs taller digits to read, but less width, as it
        // lies between the rounded corners.
        let (tall, wide) = if band < side { (0.82, 0.80) } else { (0.56, 0.88) };
        // Whole pixels keep the top and bottom edges sharp.
        let height = (band * tall).round();
        let gap = side * 0.03;
        let natural = height * CELL_W as f32 / CELL_H as f32;
        let width = natural.min((side * wide - gap * (count - 1.0)) / count);
        let advance = width + gap;
        let total = advance * count - gap;
        Self {
            values,
            left: (side - total) / 2.0,
            top: ((band - height) / 2.0).round(),
            width,
            height,
            advance,
        }
    }

    /// The average of the strip over the area one pixel covers.
    fn coverage(&self, x: f32, y: f32) -> f32 {
        const SAMPLES: usize = 6;
        let mut sum = 0.0;
        for sy in 0..SAMPLES {
            for sx in 0..SAMPLES {
                let offset = |s: usize| (s as f32 + 0.5) / SAMPLES as f32;
                sum += self.sample(x + offset(sx) - self.left, y + offset(sy) - self.top);
            }
        }
        sum / (SAMPLES * SAMPLES) as f32
    }

    fn sample(&self, x: f32, y: f32) -> f32 {
        if x < 0.0 || y < 0.0 || y >= self.height {
            return 0.0;
        }
        let index = (x / self.advance) as usize;
        let within = x - index as f32 * self.advance;
        let Some(&digit) = self.values.get(index).filter(|_| within < self.width) else {
            return 0.0;
        };
        let column = (within / self.width * CELL_W as f32) as usize;
        let row = (y / self.height * CELL_H as f32) as usize;
        f32::from(DIGITS[row * CELL_W * 10 + digit * CELL_W + column]) / 255.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ember_core::palette::{CPU, GPU};

    fn ink(icon: &Icon, rows: std::ops::Range<i32>) -> usize {
        let row = icon.width as usize * 4;
        let data = &icon.data[rows.start as usize * row..rows.end as usize * row];
        data.as_chunks::<4>().0.iter().filter(|p| p[0] == 255 && p[1..] == SURFACE).count()
    }

    #[test]
    fn draws_every_size_with_clear_corners() {
        assert_eq!(DIGITS.len(), CELL_W * CELL_H * 10);
        for celsius in [None, Some(7.0), Some(45.4), Some(100.0)] {
            for icon in badge(&[(celsius, CPU)]) {
                assert_eq!(icon.data.len() as i32, icon.width * icon.height * 4);
                assert_eq!(icon.data[0], 0, "the corner is transparent");
                assert!(ink(&icon, 0..icon.height) > 0, "{celsius:?} at {}", icon.width);
            }
        }
    }

    #[test]
    fn splits_the_badge_for_two() {
        for icon in badge(&[(Some(45.0), CPU), (Some(100.0), GPU)]) {
            let half = icon.height / 2;
            assert!(ink(&icon, 0..half) > 0 && ink(&icon, half..icon.height) > 0);
            let left_edge = |y: i32| &icon.data[(y * icon.width * 4) as usize + 1..][..3];
            assert_eq!((left_edge(half - 1), left_edge(half)), (&CPU[..], &GPU[..]));
        }
    }
}
