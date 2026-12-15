//! Draws the pages without a window and checks what came out.

use eframe::egui::{self, Event, Modifiers, PointerButton, Pos2, Rect, Shape, pos2, vec2};
use ember_core::fan::{Fans, Mode, Support};
use ember_core::gpu::{Fan, Gpu};
use ember_core::hwmon::Reading;
use ember_core::power::{Control, Limits};

use super::*;

const CONTROL: Control = Control { low: 60, high: 100, auto: true, target: 80 };

fn state(control: Control, fans: Fans) -> Option<State> {
    Some(State { control, fans })
}

fn set(control: Control, fans: Fans) -> Option<Command> {
    state(control, fans).map(Command::Set)
}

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
    fn on(tab: Tab) -> Self {
        let mut page = Self::new(440.0);
        page.view.tab = tab;
        page
    }

    fn new(width: f32) -> Self {
        let readings = |label: &str, count: usize| {
            (0..count).map(|i| Reading { label: format!("{label} {i}"), celsius: 45.0 }).collect()
        };
        let gpu = Gpu {
            name: "NVIDIA GeForce RTX 4070 Ti SUPER".into(),
            pci: "0000:01:00.0".into(),
            celsius: Some(100.0),
            watts: Some(1000.0),
            megahertz: Some(3135),
            hotspot: Some(110.0),
            fan: Some(Fan::Rpm(3000)),
            limit: Some(200.0),
            limits: Some(Limits { min: 100.0, max: 216.0, default: 200.0 }),
            fans: Some(Support::Speed),
            ..Gpu::default()
        };
        let snapshot = Snapshot {
            cpu_name: "AMD Ryzen Threadripper PRO 7995WX".into(),
            cpu: Some(100.0),
            cores: readings("Core", 12),
            gpus: vec![gpu],
            drives: readings("An NVMe drive with a very long model name indeed", 2),
            board: readings("Gigabyte", 6),
            state: Some(Ok(State { control: CONTROL, fans: Fans::default() })),
            ..Snapshot::default()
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
        let mut output =
            self.ctx.run_ui(input, |ui| command = self.view.show(ui).or(command.take()));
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
        let at = self.find(label).center();
        self.drag(at, at)
    }

    fn find(&mut self, label: &str) -> Rect {
        self.draw(vec![]);
        let (texts, _) = self.draw(vec![]);
        let found = texts.iter().find(|t| t.text == label);
        found.unwrap_or_else(|| panic!("{label} is not on the page")).rect
    }

    fn drag(&mut self, from: Pos2, to: Pos2) -> Option<Command> {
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
            if let Some(command) = &asked {
                self.view.expect(command);
            }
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
        for mode in Mode::ALL {
            let mut page = Page::new(width);
            let fans = Fans { mode, ..Fans::default() };
            page.view.snapshot.state = state(Control { target: 95, ..CONTROL }, fans).map(Ok);
            for tab in Tab::ALL {
                page.view.tab = tab;
                assert_tidy(&mut page);
            }
        }
    }
}

#[test]
fn draws_before_the_first_reading() {
    let mut page = Page::new(440.0);
    page.view.snapshot = Snapshot::default();
    page.view.history = History::default();
    page.view.error = Some("something went wrong".into());
    for tab in Tab::ALL {
        page.view.tab = tab;
        assert_tidy(&mut page);
    }
    assert_eq!(page.view.tab, Tab::Settings, "only the GPU tab needs a card");
}

#[test]
fn power_controls_ask_the_service() {
    let fans = Fans::default();
    let click = |label| Page::on(Tab::Gpu).click(label);
    assert_eq!(click("Quiet"), set(Control { high: 85, ..CONTROL }, fans));
    assert_eq!(click("Max temp"), set(Control { auto: false, ..CONTROL }, fans));
    assert_eq!(click("Full"), None, "it is already chosen");
}

#[test]
fn each_end_of_the_power_range_drags() {
    let mut page = Page::on(Tab::Gpu);
    let title = page.find("Power range");
    let y = title.bottom() + 10.0 + 11.0;
    let (left, right) = (title.left(), 440.0 - title.left());
    // The card takes 50% to 108%; 60% and 100% are chosen.
    let x = |percent: f32| left + 8.0 + (percent - 50.0) / 58.0 * (right - left - 16.0);
    let power = |low, high| set(Control { low, high, ..CONTROL }, Fans::default());
    assert_eq!(page.drag(pos2(x(60.0), y), pos2(left, y)), power(50, 100));
    assert_eq!(page.drag(pos2(x(100.0), y), pos2(right, y)), power(50, 108));
    assert_eq!(page.drag(pos2(x(50.0), y), pos2(right, y)), power(108, 108), "they cannot cross");
}

#[test]
fn warns_about_a_very_hot_max_temp() {
    let mut page = Page::on(Tab::Gpu);
    page.find("Stay below");
    assert!(page.draw(vec![]).0.iter().all(|t| t.text != "Very hot for this graphics card"));
    page.view.snapshot.state = state(Control { target: 95, ..CONTROL }, Fans::default()).map(Ok);
    page.find("Very hot for this graphics card");
    // A card that says it runs cooler is warned about sooner.
    let mut page = Page::on(Tab::Gpu);
    page.view.snapshot.gpus[0].max_celsius = Some(75.0);
    page.find("Very hot for this graphics card");
}

#[test]
fn fan_controls_ask_the_service() {
    let fixed = Fans { mode: Mode::Fixed, ..Fans::default() };
    let mut page = Page::on(Tab::Gpu);
    assert_eq!(page.click("Fixed"), set(CONTROL, fixed));
    assert_eq!(page.click("Auto"), set(CONTROL, Fans::default()));
    assert_eq!(page.click("Auto"), None, "it is already chosen");
}

#[test]
fn curve_points_drag_between_their_neighbours() {
    let fans = Fans { mode: Mode::Curve, ..Fans::default() };
    let mut page = Page::on(Tab::Gpu);
    page.view.snapshot.state = state(CONTROL, fans).map(Ok);
    let title = page.find("Speed by temperature");
    // The plot spans 30 to 100 °C; the middle point is at 65 °C and 65%.
    let (left, right) = (title.left() + 7.0, 440.0 - title.left() - 34.0);
    let x = left + (65.0 - 30.0) / 70.0 * (right - left);
    let top = title.bottom() + 10.0 + 7.0;
    let y = top + 0.35 * (170.0 - 27.0);
    let mut middle = |from, to| match page.drag(from, to) {
        Some(Command::Set(state)) => state.fans.curve[2],
        other => panic!("{other:?} does not move a point"),
    };
    assert_eq!(middle(pos2(x, y), pos2(x, top - 40.0)), (65, 85), "no faster than the next point");
    let moved = middle(pos2(x, top + 0.15 * 143.0), pos2(left - 40.0, y));
    assert_eq!(moved.0, 51, "a degree past the one before");
}

#[test]
fn the_slowest_steady_speed_is_set_or_searched_for() {
    let fans = Fans { mode: Mode::Fixed, ..Fans::default() };
    let mut page = Page::on(Tab::Gpu);
    page.view.snapshot.state = state(CONTROL, fans).map(Ok);
    assert_eq!(page.click("Find it for me"), Some(Command::Calibrate("0000:01:00.0".into())));
    let title = page.find("Slowest steady speed");
    let y = title.bottom() + 10.0 + 11.0;
    let asked = page.drag(pos2(title.left() + 8.0, y), pos2(440.0, y));
    assert_eq!(asked, Some(Command::Floor("0000:01:00.0".into(), 60)));

    page.view.snapshot.fan_status.calibrating = "0000:01:00.0".into();
    page.find("Finding the slowest steady speed. This takes about a minute.");
    assert!(page.draw(vec![]).0.iter().all(|t| t.text != "Find it for me"));
}

#[test]
fn explains_missing_power_control() {
    let mut page = Page::on(Tab::Gpu);
    page.view.snapshot.state = Some(Err("not installed".into()));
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
