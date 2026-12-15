//! Ember's own controls, drawn to match its cards.

use std::collections::VecDeque;
use std::f32::consts::PI;
use std::ops::RangeInclusive;

use eframe::egui::{
    self, Align2, Color32, CornerRadius, Key, Margin, Painter, Pos2, Rect, Response, RichText,
    Sense, Shape, Stroke, StrokeKind, Ui, Vec2, pos2, vec2,
};
use ember_core::hwmon::Reading;

use crate::history::LENGTH;
use crate::theme::{
    CARD, CONTAINER, EMBER, HOT, MUTED, OUTLINE, SURFACE, TEXT, body_font, display_font, heat,
    muted,
};

const ANIMATION: f32 = 0.35;
const ROW: f32 = 24.0;

pub fn card<R>(ui: &mut Ui, content: impl FnOnce(&mut Ui) -> R) -> R {
    egui::Frame::new()
        .fill(CARD)
        .corner_radius(CornerRadius::same(16))
        .inner_margin(Margin::same(16))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 10.0;
            content(ui)
        })
        .inner
}

/// A label on the left and something on the right of one line.
pub fn line(ui: &mut Ui, left: RichText, right: RichText) {
    ui.horizontal(|ui| {
        ui.label(left);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| ui.label(right));
    });
}

pub fn pill(ui: &mut Ui, text: &str) -> Response {
    let galley = ui.painter().layout_no_wrap(text.into(), body_font(13.0), TEXT);
    let (rect, response) = ui.allocate_exact_size(galley.size() + vec2(24.0, 12.0), Sense::click());
    let fill = if response.hovered() { CONTAINER } else { CARD };
    ui.painter().rect_filled(rect, rect.height() / 2.0, fill);
    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, TEXT);
    focus_ring(ui, &response, rect, rect.height() / 2.0);
    response
}

/// Shows a problem; true once the user dismisses it.
pub fn error(ui: &mut Ui, text: &str) -> bool {
    egui::Frame::new()
        .fill(HOT.gamma_multiply(0.16))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::symmetric(14, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(text).size(13.0));
            pill(ui, "Dismiss").clicked()
        })
        .inner
}

/// A three-quarter ring filled to the temperature.
pub fn gauge(ui: &mut Ui, title: &str, subtitle: &str, celsius: Option<f32>, width: f32) {
    const RADIUS: f32 = 60.0;
    const THICKNESS: f32 = 9.0;
    const START: f32 = 0.75 * PI;
    const SWEEP: f32 = 1.5 * PI;
    let (rect, _) = ui.allocate_exact_size(vec2(width, 164.0), Sense::hover());
    let painter = ui.painter();
    let centre = pos2(rect.center().x, rect.top() + RADIUS + THICKNESS);
    let arc = |share: f32, colour: Color32| {
        let steps = (share * 72.0).ceil().max(1.0) as usize;
        let points: Vec<_> = (0..=steps)
            .map(|i| START + SWEEP * share * i as f32 / steps as f32)
            .map(|angle| centre + RADIUS * vec2(angle.cos(), angle.sin()))
            .collect();
        for end in [points[0], points[steps]] {
            painter.circle_filled(end, THICKNESS / 2.0, colour);
        }
        painter.line(points, Stroke::new(THICKNESS, colour));
    };
    arc(1.0, CONTAINER);
    if let Some(celsius) = celsius {
        let id = ui.scope_id().with(("gauge", title));
        let shown = ui.ctx().animate_value_with_time(id, celsius, ANIMATION);
        arc(((shown - 20.0) / 80.0).clamp(0.01, 1.0), heat(shown));
    }
    let number = celsius.map_or("–".into(), |c| format!("{c:.0}"));
    let number = painter.layout_no_wrap(number, display_font(42.0), TEXT);
    let size = number.size();
    let corner = centre - size / 2.0;
    painter.galley(corner, number, TEXT);
    if celsius.is_some() {
        // Beside the number, not part of it, so the digits stay centred.
        let at = pos2(corner.x + size.x + 1.0, corner.y + 4.0);
        painter.text(at, Align2::LEFT_TOP, "°", display_font(24.0), MUTED);
    }
    painter.text(centre + vec2(0.0, 46.0), Align2::CENTER_CENTER, title, body_font(13.0), MUTED);
    let name = egui::Label::new(muted(subtitle)).truncate().halign(egui::Align::Center);
    let below = Rect::from_min_max(pos2(rect.left() + 4.0, rect.bottom() - 18.0), rect.max);
    ui.put(below, name);
}

/// Temperature lines over the last few minutes, newest on the right.
pub fn chart(ui: &mut Ui, lines: [(&VecDeque<Option<f32>>, Color32); 2]) {
    const LOW: f32 = 20.0;
    const HIGH: f32 = 100.0;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 96.0), Sense::hover());
    let painter = ui.painter();
    let plot = rect.with_max_x(rect.right() - 30.0);
    let height = |celsius: f32| {
        let share = (celsius.clamp(LOW, HIGH) - LOW) / (HIGH - LOW);
        plot.bottom() - share * plot.height()
    };
    for mark in [40.0, 60.0, 80.0] {
        let y = height(mark);
        painter.hline(plot.x_range(), y, Stroke::new(1.0, CONTAINER));
        let label = format!("{mark:.0}°");
        painter.text(pos2(rect.right(), y), Align2::RIGHT_CENTER, label, body_font(11.0), OUTLINE);
    }
    for (line, colour) in lines {
        let step = plot.width() / (LENGTH - 1) as f32;
        let newest = line.len().saturating_sub(1);
        let x = |i: usize| plot.right() - (newest - i) as f32 * step;
        let points: Vec<_> = line.iter().enumerate().collect();
        // A missing reading leaves a gap rather than a false line.
        for run in points.split(|(_, value)| value.is_none()) {
            let run: Vec<_> =
                run.iter().filter_map(|(i, v)| v.map(|v| pos2(x(*i), height(v)))).collect();
            if run.len() > 1 {
                filled_line(painter, run, plot.bottom(), colour);
            }
        }
        if let Some(Some(last)) = line.back() {
            let at = pos2(plot.right(), height(*last));
            painter.circle(at, 4.0, colour, Stroke::new(2.0, CARD));
        }
    }
}

/// A line with a tint fading from it down to `bottom`.
pub fn filled_line(painter: &Painter, points: Vec<Pos2>, bottom: f32, colour: Color32) {
    let mut fill = egui::Mesh::default();
    for (i, point) in points.iter().enumerate() {
        let i = 2 * i as u32;
        fill.colored_vertex(*point, colour.gamma_multiply(0.14));
        fill.colored_vertex(pos2(point.x, bottom), Color32::TRANSPARENT);
        if i > 0 {
            fill.add_triangle(i - 2, i - 1, i);
            fill.add_triangle(i - 1, i, i + 1);
        }
    }
    painter.add(Shape::mesh(fill));
    painter.line(points, Stroke::new(2.0, colour));
}

pub fn legend(ui: &mut Ui, text: &str, colour: Color32) {
    let galley = ui.painter().layout_no_wrap(text.into(), body_font(12.0), MUTED);
    let (rect, _) = ui.allocate_exact_size(galley.size() + vec2(14.0, 0.0), Sense::hover());
    ui.painter().circle_filled(pos2(rect.left() + 4.0, rect.center().y), 4.0, colour);
    ui.painter().galley(pos2(rect.left() + 14.0, rect.top()), galley, MUTED);
}

/// Equal columns, each a large value over a small caption.
pub fn stats(ui: &mut Ui, stats: &[(&str, String)]) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 44.0), Sense::hover());
    let width = rect.width() / stats.len() as f32;
    for (i, (caption, value)) in stats.iter().enumerate() {
        let x = rect.left() + width * i as f32;
        ui.painter().text(pos2(x, rect.top()), Align2::LEFT_TOP, value, display_font(20.0), TEXT);
        ui.painter().text(
            pos2(x, rect.bottom()),
            Align2::LEFT_BOTTOM,
            caption,
            body_font(12.0),
            MUTED,
        );
    }
}

/// One choice out of a few; returns a newly picked index.
pub fn segmented(ui: &mut Ui, options: &[impl AsRef<str>], chosen: Option<usize>) -> Option<usize> {
    let size = vec2(ui.available_width(), 36.0);
    let (rect, whole) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().rect_filled(rect, 12.0, SURFACE);
    let inner = rect.shrink(4.0);
    let width = inner.width() / options.len() as f32;
    let cell = |i: f32| {
        Rect::from_min_size(
            pos2(inner.left() + width * i, inner.top()),
            vec2(width, inner.height()),
        )
    };
    let enabled = ui.is_enabled();
    if let Some(chosen) = chosen {
        let slid = ui.ctx().animate_value_with_time(whole.id.with("chosen"), chosen as f32, 0.15);
        ui.painter().rect_filled(cell(slid), 9.0, if enabled { EMBER } else { CONTAINER });
    }
    let mut picked = None;
    for (i, title) in options.iter().enumerate() {
        let title = title.as_ref();
        let cell = cell(i as f32);
        let response = ui.interact(cell, whole.id.with(i), Sense::click());
        response.widget_info(|| {
            let on = chosen == Some(i);
            egui::WidgetInfo::selected(egui::Role::RadioButton, enabled, on, title)
        });
        let colour = match chosen == Some(i) && enabled {
            true => SURFACE,
            false if response.hovered() && enabled => TEXT,
            false => MUTED,
        };
        let font = body_font(13.0);
        ui.painter().text(cell.center(), Align2::CENTER_CENTER, title, font, colour);
        focus_ring(ui, &response, cell, 9.0);
        if response.clicked() && chosen != Some(i) {
            picked = Some(i);
        }
    }
    picked
}

/// A titled switch; true when it was flipped.
pub fn switch(ui: &mut Ui, title: &str, detail: &str, on: bool) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 38.0), Sense::click());
    let enabled = ui.is_enabled();
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, enabled, on, title));
    let painter = ui.painter();
    painter.text(rect.left_top(), Align2::LEFT_TOP, title, body_font(14.0), TEXT);
    painter.text(rect.left_bottom(), Align2::LEFT_BOTTOM, detail, body_font(12.0), MUTED);
    let track =
        Rect::from_min_size(pos2(rect.right() - 42.0, rect.center().y - 12.0), vec2(42.0, 24.0));
    let shift = ui.ctx().animate_bool_with_time(response.id, on, 0.15);
    let fill = if on && enabled { EMBER } else { CONTAINER };
    painter.rect_filled(track, 12.0, fill);
    let knob = pos2(track.left() + 12.0 + 18.0 * shift, track.center().y);
    painter.circle_filled(knob, 8.5, if enabled { TEXT } else { OUTLINE });
    focus_ring(ui, &response, track, 12.0);
    response.clicked()
}

/// A titled slider with a knob for each value, in ascending order. True while
/// a value changes. `mark` is a value worth finding again, shown as a notch.
pub fn slider(
    ui: &mut Ui,
    title: &str,
    shown: &str,
    values: &mut [u8],
    bounds: &RangeInclusive<u8>,
    mark: Option<u8>,
) -> bool {
    const KNOB: f32 = 8.0;
    line(ui, RichText::new(title).size(13.0), RichText::new(shown).size(13.0));
    let size = vec2(ui.available_width(), 22.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::DRAG | Sense::CLICK);
    let (low, high) = (f32::from(*bounds.start()), f32::from(*bounds.end()));
    let rail = rect.x_range().shrink(KNOB);
    let x_of = |value: u8| {
        let share = (f32::from(value) - low) / (high - low).max(1.0);
        rail.min + share * rail.span()
    };
    let before = values.to_vec();

    // A drag keeps the knob it started on, even when it meets the other one.
    let held_id = response.id.with("held");
    if let Some(pointer) = response.interact_pointer_pos() {
        let value = low + (pointer.x - rail.min) / rail.span() * (high - low);
        let value = value.clamp(low, high).round() as u8;
        let held = ui.data(|data| data.get_temp::<usize>(held_id)).unwrap_or_else(|| {
            let distance = |i: usize| (x_of(values[i]) - pointer.x).abs();
            let last = values.len() - 1;
            // Stacked knobs part towards the side that was grabbed.
            let first_is_nearer = distance(0) < distance(last)
                || distance(0) == distance(last) && pointer.x < x_of(values[0]);
            if first_is_nearer { 0 } else { last }
        });
        ui.data_mut(|data| data.insert_temp(held_id, held));
        move_to(values, held, value);
    } else {
        ui.data_mut(|data| data.remove::<usize>(held_id));
    }

    let y = rect.center().y;
    let knobs: Vec<_> = (0..values.len())
        .map(|i| {
            let area = Rect::from_center_size(pos2(x_of(values[i]), y), Vec2::splat(2.0 * KNOB));
            let id = response.id.with(i);
            let knob = ui.interact(area, id, Sense::focusable_noninteractive());
            let name = match (values.len(), i) {
                (1, _) => title.to_string(),
                (_, 0) => format!("{title}, lowest"),
                _ => format!("{title}, highest"),
            };
            let value = f64::from(values[i]);
            knob.widget_info(|| egui::WidgetInfo::slider(true, value, &name));
            if knob.has_focus() {
                let arrows = egui::EventFilter { horizontal_arrows: true, ..Default::default() };
                ui.memory_mut(|memory| memory.set_focus_lock_filter(id, arrows));
                let (less, more) = ui.input(|input| {
                    (input.num_presses(Key::ArrowLeft), input.num_presses(Key::ArrowRight))
                });
                let value = i32::from(values[i]) + more as i32 - less as i32;
                let value = value.clamp(i32::from(*bounds.start()), i32::from(*bounds.end()));
                move_to(values, i, value as u8);
            }
            knob.has_focus()
        })
        .collect();

    let painter = ui.painter();
    let band = |from: f32, to: f32, colour: Color32| {
        let area = Rect::from_x_y_ranges(from..=to, y - 2.0..=y + 2.0);
        painter.rect_filled(area, 2.0, colour);
    };
    band(rail.min, rail.max, CONTAINER);
    if let Some(mark) = mark.filter(|mark| bounds.contains(mark)) {
        let notch = Rect::from_center_size(pos2(x_of(mark), y), vec2(2.0, 12.0));
        painter.rect_filled(notch, 1.0, OUTLINE);
    }
    let from = if values.len() > 1 { x_of(values[0]) } else { rail.min };
    band(from, x_of(values[values.len() - 1]), EMBER);
    let grabbed = response.hovered() || response.dragged();
    for (value, focused) in values.iter().zip(knobs) {
        let centre = pos2(x_of(*value), y);
        painter.circle(centre, KNOB, TEXT, Stroke::new(3.0, CARD));
        if focused || grabbed {
            painter.circle_stroke(centre, KNOB, Stroke::new(1.5, EMBER));
        }
    }
    values[..] != before[..]
}

/// Moves one value without letting it pass its neighbours.
fn move_to(values: &mut [u8], index: usize, value: u8) {
    let low = if index > 0 { values[index - 1] } else { u8::MIN };
    let high = values.get(index + 1).copied().unwrap_or(u8::MAX);
    values[index] = value.clamp(low, high);
}

/// Names on the left, temperatures on the right.
pub fn readings(ui: &mut Ui, readings: &[Reading]) {
    ui.spacing_mut().item_spacing.y = 2.0;
    for reading in readings {
        let size = vec2(ui.available_width(), ROW);
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
        let value = format!("{:.0}°", reading.celsius);
        let right = rect.right_center();
        ui.painter().text(right, Align2::RIGHT_CENTER, value, display_font(15.0), TEXT);
        ui.painter().circle_filled(right - vec2(44.0, 0.0), 3.5, heat(reading.celsius));
        let label = egui::Label::new(RichText::new(&reading.label).size(13.0).color(MUTED));
        let left = rect.with_max_x(rect.right() - 60.0);
        ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(left)
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
            |ui| ui.add(label.truncate()),
        );
    }
}

/// A small upright bar for each core.
pub fn cores(ui: &mut Ui, cores: &[Reading]) {
    const PER_ROW: usize = 8;
    const GAP: f32 = 8.0;
    const BAR: f32 = 36.0;
    for row in cores.chunks(PER_ROW) {
        let size = vec2(ui.available_width(), BAR + 20.0);
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
        let columns = cores.len().min(PER_ROW) as f32;
        let width = (rect.width() - GAP * (columns - 1.0)) / columns;
        for (i, core) in row.iter().enumerate() {
            let corner = pos2(rect.left() + (width + GAP) * i as f32, rect.top());
            let track = Rect::from_min_size(corner, vec2(width, BAR));
            ui.painter().rect_filled(track, 6.0, CONTAINER);
            let id = ui.scope_id().with(("core", &core.label));
            let shown = ui.ctx().animate_value_with_time(id, core.celsius, ANIMATION);
            let share = ((shown - 20.0) / 80.0).clamp(0.0, 1.0);
            let fill = track.with_min_y(track.bottom() - (share * BAR).max(6.0));
            ui.painter().rect_filled(fill, 6.0, heat(shown));
            let below = pos2(track.center().x, rect.bottom());
            let value = format!("{:.0}°", core.celsius);
            ui.painter().text(below, Align2::CENTER_BOTTOM, value, body_font(12.0), MUTED);
        }
    }
}

fn focus_ring(ui: &Ui, response: &Response, rect: Rect, radius: f32) {
    if response.has_focus() {
        let stroke = Stroke::new(1.5, MUTED);
        ui.painter().rect_stroke(rect, radius, stroke, StrokeKind::Inside);
    }
}
