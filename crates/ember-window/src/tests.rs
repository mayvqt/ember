//! Draws the pages without a window and checks what came out.

use eframe::egui::{self, Event, Modifiers, PointerButton, Pos2, Rect, Shape, pos2, vec2};
use ember_core::gpu::{Fan, Gpu};
use ember_core::hwmon::Reading;
use ember_core::power::{Control, Limits};

use super::*;

const CONTROL: Control = Control { low: 60, high: 100, auto: true, target: 80 };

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
        let snapshot = Snapshot {
            cpu_name: "AMD Ryzen Threadripper PRO 7995WX".into(),
            cpu: Some(100.0),
            cores: readings("Core", 12),
            gpus: vec![gpu],
            drives: readings("An NVMe drive with a very long model name indeed", 2),
            board: readings("Gigabyte", 6),
            control: Some(Ok(CONTROL)),
        };
        let mut view = View { snapshot, ..View::default() };
        for i in 0..200 {
            view.history.push((i % 7 != 0).then_some(40.0 + i as f32), Some(50.0));
        }
        let ctx = egui::Context::default();
        theme::apply(&ctx);
        Self { ctx, view, size: vec2(width, 2000.0) }
    }

    fn draw(&mut self, events: Vec<Event>) -> (Vec<Text>, Option<Control>) {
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
    fn click(&mut self, label: &str) -> Option<Control> {
        let at = self.find(label).center();
        self.drag(at, at)
    }

    fn find(&mut self, label: &str) -> Rect {
        self.draw(vec![]);
        let (texts, _) = self.draw(vec![]);
        let found = texts.iter().find(|t| t.text == label);
        found.unwrap_or_else(|| panic!("{label} is not on the page")).rect
    }

    fn drag(&mut self, from: Pos2, to: Pos2) -> Option<Control> {
        let button = |pos, pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        let steps = [
            Event::PointerMoved(from),
            button(from, true),
            Event::PointerMoved(to),
            button(to, false),
        ];
        // As in the app, what was asked for is shown until the service answers.
        steps.into_iter().fold(None, |last, event| {
            let (_, asked) = self.draw(vec![event]);
            self.view.wanted = asked.or(self.view.wanted);
            asked.or(last)
        })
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
    assert_eq!(Page::new(440.0).click("Quiet"), Some(Control { high: 85, ..CONTROL }));
    assert_eq!(Page::new(440.0).click("Max temp"), Some(Control { auto: false, ..CONTROL }));
    assert_eq!(Page::new(440.0).click("Full"), None, "it is already chosen");
}

#[test]
fn each_end_of_the_power_range_drags() {
    let mut page = Page::new(440.0);
    let title = page.find("Power range");
    let y = title.bottom() + 10.0 + 11.0;
    let (left, right) = (title.left(), 440.0 - title.left());
    // The card takes 50% to 108%; 60% and 100% are chosen.
    let x = |percent: f32| left + 8.0 + (percent - 50.0) / 58.0 * (right - left - 16.0);
    let asked = page.drag(pos2(x(60.0), y), pos2(left, y));
    assert_eq!(asked, Some(Control { low: 50, ..CONTROL }));
    let asked = page.drag(pos2(x(100.0), y), pos2(right, y));
    assert_eq!(asked, Some(Control { low: 50, high: 108, ..CONTROL }));
    let asked = page.drag(pos2(x(50.0), y), pos2(right, y));
    assert_eq!(asked, Some(Control { low: 108, high: 108, ..CONTROL }), "they cannot cross");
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

#[test]
fn warns_about_a_very_hot_max_temp() {
    let mut page = Page::new(360.0);
    page.view.snapshot.control = Some(Ok(Control { target: 95, ..CONTROL }));
    assert_tidy(&mut page);
    page.find("Very hot for a graphics card");
}
