//! Draws the pages without a window and checks what came out.

use eframe::egui::{self, Event, Modifiers, PointerButton, Pos2, Rect, Shape, pos2, vec2};
use ember_core::gpu::{Fan, Gpu};
use ember_core::hwmon::Reading;
use ember_core::power::{Limits, Preset};
use ember_core::service::Control;

use super::*;
use crate::worker::Command;

struct Page {
    ctx: egui::Context,
    view: View,
    size: egui::Vec2,
}

struct Text {
    text: String,
    rect: Rect,
    clip: Rect,
}

impl Page {
    fn new(width: f32) -> Self {
        let readings = |label: &str, count: usize| {
            (0..count).map(|i| Reading { label: format!("{label} {i}"), celsius: 45.0 }).collect()
        };
        let gpu = Gpu {
            name: "NVIDIA GeForce RTX 4070 Ti SUPER".into(),
            celsius: Some(100.0),
            watts: Some(1000.0),
            megahertz: Some(3135),
            fan: Some(Fan::Rpm(3000)),
            limit: Some(200.0),
            limits: Some(Limits { min: 100.0, max: 216.0, default: 200.0 }),
            ..Gpu::default()
        };
        let control = Control { preset: Preset::Full, auto: true, target: 80 };
        let snapshot = Snapshot {
            cpu_name: "AMD Ryzen Threadripper PRO 7995WX".into(),
            cpu: Some(100.0),
            cores: readings("Core", 12),
            gpus: vec![gpu],
            drives: readings("An NVMe drive with a very long model name indeed", 2),
            board: readings("Gigabyte", 6),
            control: Some(Ok(control)),
        };
        let mut view = View { snapshot, ..View::default() };
        for i in 0..200 {
            view.history.push((i % 7 != 0).then_some(40.0 + i as f32), Some(50.0));
        }
        let ctx = egui::Context::default();
        theme::apply(&ctx);
        Self { ctx, view, size: vec2(width, 2000.0) }
    }

    fn draw(&mut self, events: Vec<Event>) -> (Vec<Text>, Option<Command>) {
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
            events,
            ..Default::default()
        };
        let mut command = None;
        let mut output = self.ctx.run_ui(input, |ui| command = self.view.show(ui).or(command));
        // Nothing here paints, and egui insists that font textures are used.
        output.textures_delta.clear();
        let mut texts = Vec::new();
        for clipped in output.shapes {
            collect(&clipped.shape, clipped.clip_rect, &mut texts);
        }
        (texts, command)
    }

    /// Clicks the text exactly as a user would see it.
    fn click(&mut self, label: &str) -> Option<Command> {
        self.draw(vec![]);
        let (texts, _) = self.draw(vec![]);
        let found = texts.iter().find(|t| t.text == label);
        let pos = found.unwrap_or_else(|| panic!("{label} is not on the page")).rect.center();
        let button = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        self.draw(vec![Event::PointerMoved(pos)]);
        let (_, pressed) = self.draw(vec![button(true)]);
        let (_, released) = self.draw(vec![button(false)]);
        pressed.or(released)
    }
}

fn collect(shape: &Shape, clip: Rect, texts: &mut Vec<Text>) {
    match shape {
        Shape::Vec(shapes) => shapes.iter().for_each(|s| collect(s, clip, texts)),
        Shape::Text(t) if !t.galley.text().is_empty() => texts.push(Text {
            text: t.galley.text().into(),
            rect: t.galley.rect.translate(t.pos.to_vec2()),
            clip,
        }),
        _ => {}
    }
}

fn assert_tidy(page: &mut Page) {
    page.draw(vec![]);
    let (texts, _) = page.draw(vec![]);
    assert!(texts.len() > 5);
    let bounds = Rect::from_min_size(pos2(0.0, 0.0), page.size);
    for (i, a) in texts.iter().enumerate() {
        let inside = bounds.intersect(a.clip).expand(1.0).contains_rect(a.rect);
        assert!(inside, "\"{}\" is cut off at {:?}", a.text, a.rect);
        for b in &texts[i + 1..] {
            // The degree sign sits inside the number's line height on purpose.
            let overlap = a.rect.shrink(2.0).intersects(b.rect.shrink(2.0));
            assert!(!overlap, "\"{}\" overlaps \"{}\"", a.text, b.text);
        }
    }
}

#[test]
fn pages_fit_at_every_width() {
    for width in [360.0, 440.0, 1400.0] {
        let mut page = Page::new(width);
        assert_tidy(&mut page);
        page.view.in_settings = true;
        assert_tidy(&mut page);
    }
}

#[test]
fn draws_before_the_first_reading() {
    let mut page = Page::new(440.0);
    page.view.snapshot = Snapshot::default();
    page.view.history = History::default();
    page.view.error = Some("something went wrong".into());
    assert_tidy(&mut page);
}

#[test]
fn power_controls_ask_the_service() {
    let mut page = Page::new(440.0);
    assert_eq!(page.click("Quiet"), Some(Command::Preset(Preset::Quiet)));
    assert_eq!(page.click("Automatic"), Some(Command::Auto(false, 80)));
    assert_eq!(page.click("Full"), None, "it is already chosen");
}

#[test]
fn explains_missing_power_control() {
    let mut page = Page::new(440.0);
    page.view.snapshot.control = Some(Err("not installed".into()));
    page.draw(vec![]);
    let (texts, _) = page.draw(vec![]);
    assert!(texts.iter().any(|t| t.text == "not installed"));
    assert!(!texts.iter().any(|t| t.text == "Quiet"));
}

#[test]
fn settings_are_saved() {
    let path = std::env::temp_dir().join(format!("ember-window-{}.toml", std::process::id()));
    let mut page = Page::new(440.0);
    page.view.config_path = path.clone();
    page.click("Settings");
    page.click("Both");
    assert_eq!(page.view.error, None);
    let saved = Config::load(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    assert_eq!(saved.icon, ember_core::config::Show::Both);
}
