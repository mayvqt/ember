//! The tray icon with its tooltip and menu. Every action goes to the main loop.

use std::sync::mpsc::Sender;

use ember_core::config::{Config, Show};
use ember_core::fan::{Fans, Mode};
use ember_core::gpu::{Gpu, hottest};
use ember_core::palette::{CPU, GPU, HOT};
use ember_core::power::Control;
use ksni::menu::{CheckmarkItem, MenuItem, RadioGroup, RadioItem, StandardItem, SubMenu};
use ksni::{Category, Icon, ToolTip, Tray};

use crate::icon::{self, Row};
use crate::monitor::Latest;

/// Offered in the menu; the window's slider has the values between.
const TARGETS: [u8; 6] = [60, 65, 70, 75, 80, 85];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    OpenWindow,
    Show(Show),
    Alerts(bool),
    Control(Control),
    Fans(Fans),
    Quit,
}

pub struct TrayIcon {
    pub config: Config,
    pub latest: Latest,
    pub actions: Sender<Action>,
}

impl TrayIcon {
    fn rows(&self) -> Vec<Row> {
        let cpu = self.latest.cpu;
        let gpu = self.latest.gpu();
        let row = |celsius: Option<f32>, colour, alert: u8| {
            let hot = celsius.is_some_and(|c| c >= f32::from(alert));
            (celsius, if hot { HOT } else { colour })
        };
        let cpu_row = row(cpu, CPU, self.config.cpu_alert);
        let gpu_row = row(gpu, GPU, self.config.gpu_alert);
        match self.config.icon {
            Show::Cpu => vec![cpu_row],
            Show::Gpu => vec![gpu_row],
            Show::Both => vec![cpu_row, gpu_row],
            Show::Hottest => vec![if gpu > cpu { gpu_row } else { cpu_row }],
        }
    }

    fn send(&self, action: Action) {
        // The main loop only goes away when the program is quitting.
        let _ = self.actions.send(action);
    }

    fn power_menu(&self) -> Option<MenuItem<Self>> {
        if !self.latest.can_limit_gpu() {
            return None;
        }
        // Without the service, trying a choice explains what is missing.
        let control = self.latest.state.unwrap_or_default().control;
        let presets = radio(
            Control::PRESETS.map(|(title, high)| (title.to_string(), high)),
            Some(control.high),
            move |high| Action::Control(control.with_high(high)),
        );
        let targets =
            radio(TARGETS.map(|t| (format!("{t} °C"), t)), Some(control.target), move |target| {
                Action::Control(Control { target, auto: true, ..control })
            });
        let switched = Control { auto: !control.auto, ..control };
        let submenu = vec![
            presets,
            MenuItem::Separator,
            CheckmarkItem {
                label: format!("Stay below {} °C", control.target),
                checked: control.auto,
                activate: Box::new(move |tray: &mut Self| tray.send(Action::Control(switched))),
                ..Default::default()
            }
            .into(),
            SubMenu { label: "Max temp".into(), submenu: vec![targets], ..Default::default() }
                .into(),
        ];
        Some(SubMenu { label: "GPU power".into(), submenu, ..Default::default() }.into())
    }

    /// Speeds and curve points are set in the window.
    fn fan_menu(&self) -> Option<MenuItem<Self>> {
        if !self.latest.can_set_fans() {
            return None;
        }
        let fans = self.latest.state.unwrap_or_default().fans;
        let modes =
            radio(Mode::ALL.map(|m| (m.title().to_string(), m)), Some(fans.mode), move |mode| {
                Action::Fans(Fans { mode, ..fans })
            });
        Some(
            SubMenu { label: "GPU fans".into(), submenu: vec![modes], ..Default::default() }.into(),
        )
    }
}

impl Tray for TrayIcon {
    fn id(&self) -> String {
        "ember".into()
    }

    fn title(&self) -> String {
        "Ember".into()
    }

    fn category(&self) -> Category {
        Category::Hardware
    }

    fn icon_pixmap(&self) -> Vec<Icon> {
        icon::badge(&self.rows())
    }

    fn tool_tip(&self) -> ToolTip {
        let degrees = |c: Option<f32>| c.map_or("–".into(), |c| format!("{c:.0} °C"));
        let gpu = hottest(&self.latest.gpus);
        ToolTip {
            title: format!("CPU {}   GPU {}", degrees(self.latest.cpu), degrees(self.latest.gpu())),
            description: gpu.map(gpu_details).unwrap_or_default(),
            ..Default::default()
        }
    }

    fn activate(&mut self, _x: i32, _y: i32) {
        self.send(Action::OpenWindow);
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        let shown = radio(
            Show::ALL.map(|s| (s.title().to_string(), s)),
            Some(self.config.icon),
            Action::Show,
        );
        let alerts = self.config.alerts;
        let mut menu = vec![button("Open Ember", Action::OpenWindow), MenuItem::Separator];
        menu.extend(self.power_menu());
        menu.extend(self.fan_menu());
        menu.extend([
            SubMenu { label: "Icon shows".into(), submenu: vec![shown], ..Default::default() }
                .into(),
            CheckmarkItem {
                label: "Heat alerts".into(),
                checked: alerts,
                activate: Box::new(move |tray: &mut Self| tray.send(Action::Alerts(!alerts))),
                ..Default::default()
            }
            .into(),
            MenuItem::Separator,
            button("Quit", Action::Quit),
        ]);
        menu
    }
}

pub fn gpu_details(gpu: &Gpu) -> String {
    let parts = [
        gpu.hotspot.map(|h| format!("Hotspot {h:.0} °C")),
        gpu.watts.map(|w| format!("{w:.0} W")),
        gpu.megahertz.map(|m| format!("{m} MHz")),
        gpu.fan.map(|f| format!("Fan {}", f.to_string().to_lowercase())),
    ];
    parts.into_iter().flatten().collect::<Vec<_>>().join("  ·  ")
}

fn button(label: &str, action: Action) -> MenuItem<TrayIcon> {
    StandardItem {
        label: label.into(),
        activate: Box::new(move |tray: &mut TrayIcon| tray.send(action)),
        ..Default::default()
    }
    .into()
}

fn radio<T, const N: usize>(
    choices: [(String, T); N],
    chosen: Option<T>,
    action: impl Fn(T) -> Action + Send + 'static,
) -> MenuItem<TrayIcon>
where
    T: Copy + PartialEq + Send + 'static,
{
    let values = choices.each_ref().map(|(_, value)| *value);
    RadioGroup {
        // Out of range selects nothing, for a value that is not offered.
        selected: values.iter().position(|v| Some(*v) == chosen).unwrap_or(usize::MAX),
        select: Box::new(move |tray: &mut TrayIcon, index| tray.send(action(values[index]))),
        options: choices
            .map(|(label, _)| RadioItem { label, ..Default::default() })
            .into_iter()
            .collect(),
    }
    .into()
}
