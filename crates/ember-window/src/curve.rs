//! The fan curve editor: five points dragged over temperature and speed.

use eframe::egui::{
    Align2, EventFilter, Key, Rect, RichText, Sense, Stroke, Ui, Vec2, WidgetInfo, pos2, vec2,
};
use ember_core::fan::{Fans, Point, TEMPS};

use crate::theme::{CARD, CONTAINER, EMBER, OUTLINE, TEXT, body_font, heat};
use crate::widgets::{filled_line, line};

const KNOB: f32 = 7.0;

/// Returns the point the user is moving and where to, which may be further
/// than its neighbours allow. Speeds below `floor` are shaded: the fans are
/// run at the floor there instead.
pub fn editor(
    ui: &mut Ui,
    fans: Fans,
    now: Option<f32>,
    floor: Option<u8>,
) -> Option<(usize, Point)> {
    let curve = fans.curve;
    let shown = now.map_or("–".into(), |c| format!("{c:.0} °C → {}%", fans.speed_at(c)));
    line(ui, RichText::new("Speed by temperature").size(13.0), RichText::new(shown).size(13.0));
    let size = vec2(ui.available_width(), 170.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::DRAG | Sense::CLICK);
    let plot = Rect::from_min_max(rect.min + Vec2::splat(KNOB), rect.max - vec2(34.0, 20.0));
    let (coolest, hottest) = (f32::from(*TEMPS.start()), f32::from(*TEMPS.end()));
    let x_of = |temp: f32| plot.left() + (temp - coolest) / (hottest - coolest) * plot.width();
    let y_of = |speed: f32| plot.bottom() - speed / 100.0 * plot.height();
    let place = |(temp, speed): Point| pos2(x_of(temp.into()), y_of(speed.into()));

    // A drag keeps the point it started on.
    let mut moved = None;
    let held_id = response.id.with("held");
    let mut held = None;
    if let Some(pointer) = response.interact_pointer_pos() {
        let index = ui.data(|data| data.get_temp::<usize>(held_id)).unwrap_or_else(|| {
            let distance = |i: &usize| place(curve[*i]).distance(pointer);
            (0..curve.len()).min_by(|a, b| distance(a).total_cmp(&distance(b))).unwrap_or(0)
        });
        ui.data_mut(|data| data.insert_temp(held_id, index));
        let temp = coolest + (pointer.x - plot.left()) / plot.width() * (hottest - coolest);
        let speed = (plot.bottom() - pointer.y) / plot.height() * 100.0;
        moved = Some((index, (temp.round() as u8, speed.clamp(0.0, 100.0).round() as u8)));
        held = Some(index);
    } else {
        ui.data_mut(|data| data.remove::<usize>(held_id));
    }

    for (i, point) in curve.into_iter().enumerate() {
        let area = Rect::from_center_size(place(point), Vec2::splat(2.0 * KNOB));
        let id = response.id.with(i);
        let knob = ui.interact(area, id, Sense::focusable_noninteractive());
        let name = format!("Fan curve point {} at {} °C", i + 1, point.0);
        knob.widget_info(|| WidgetInfo::slider(true, f64::from(point.1), &name));
        if knob.has_focus() {
            held = Some(i);
            let arrows = EventFilter {
                horizontal_arrows: true,
                vertical_arrows: true,
                ..Default::default()
            };
            ui.memory_mut(|memory| memory.set_focus_lock_filter(id, arrows));
            let presses = |more, less| {
                ui.input(|input| input.num_presses(more) as i32 - input.num_presses(less) as i32)
            };
            let warmer = presses(Key::ArrowRight, Key::ArrowLeft);
            let faster = presses(Key::ArrowUp, Key::ArrowDown);
            if (warmer, faster) != (0, 0) {
                let nudged = |value: u8, by: i32| (i32::from(value) + by).clamp(0, 255) as u8;
                moved = Some((i, (nudged(point.0, warmer), nudged(point.1, faster))));
            }
        }
    }

    let painter = ui.painter();
    if let Some(floor) = floor {
        let unsteady = plot.with_min_y(y_of(floor.into()));
        painter.rect_filled(unsteady, 0.0, CONTAINER.gamma_multiply(0.5));
    }
    let label = body_font(11.0);
    for speed in [0.0, 50.0, 100.0] {
        let y = y_of(speed);
        painter.hline(plot.x_range(), y, Stroke::new(1.0, CONTAINER));
        let text = format!("{speed:.0}%");
        painter.text(pos2(rect.right(), y), Align2::RIGHT_CENTER, text, label.clone(), OUTLINE);
    }
    for temp in [40.0, 60.0, 80.0] {
        let at = pos2(x_of(temp), rect.bottom());
        painter.text(at, Align2::CENTER_BOTTOM, format!("{temp:.0}°"), label.clone(), OUTLINE);
    }
    // Flat beyond both ends, as the fans run there.
    let mut points = vec![pos2(plot.left(), place(curve[0]).y)];
    points.extend(curve.map(place));
    points.push(pos2(plot.right(), place(curve[4]).y));
    filled_line(painter, points, plot.bottom(), EMBER);
    if let Some(now) = now {
        let x = x_of(now.clamp(coolest, hottest));
        painter.vline(x, plot.y_range(), Stroke::new(1.0, OUTLINE));
        painter.circle_filled(pos2(x, y_of(fans.speed_at(now).into())), 3.5, heat(now));
    }
    for (i, point) in curve.into_iter().enumerate() {
        painter.circle(place(point), KNOB, TEXT, Stroke::new(3.0, CARD));
        if held == Some(i) {
            painter.circle_stroke(place(point), KNOB, Stroke::new(1.5, EMBER));
        }
    }
    moved
}
