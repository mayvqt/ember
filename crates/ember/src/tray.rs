//! One tray icon with its tooltip and menu. Every action goes to the main loop.

use std::sync::mpsc::Sender;

use ember_core::config::{Config, Show};
use ember_core::gpu::Gpu;
use ember_core::palette::{CPU, GPU, HOT, Rgb};
use ember_core::power::{DEFAULT_TARGET, Preset};
use ksni::menu::{CheckmarkItem, MenuItem, RadioGroup, RadioItem, StandardItem, SubMenu};
use ksni::{Category, Icon, ToolTip, Tray};

use crate::icon;
use crate::monitor::Latest;

/// Offered in the menu; the window's slider has the values between.
const TARGETS: [u8; 6] = [60, 65, 70, 75, 80, 85];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    OpenWindow,
    Show(Show),
    Alerts(bool),
    Preset(Preset),
    Auto(bool, u8),
    Quit,
}

pub struct TrayIcon {
    /// Hottest, CPU or GPU; "both" is two of these.
    pub show: Show,
    pub config: Config,
    pub latest: Latest,
    pub actions: Sender<Action>,
}

impl TrayIcon {
    fn headline(&self) -> (Option<f32>, Rgb) {
        let cpu = (self.latest.cpu, CPU, self.config.cpu_alert);
        let gpu = (self.latest.gpu(), GPU, self.config.gpu_alert);
        let (celsius, colour, alert) = match self.show {
            Show::Cpu => cpu,
            Show::Gpu => gpu,
            Show::Hottest | Show::Both if gpu.0 > cpu.0 => gpu,
            Show::Hottest | Show::Both => cpu,
        };
        let hot = celsius.is_some_and(|c| c >= f32::from(alert));
        (celsius, if hot { HOT } else { colour })
    }

    fn send(&self, action: Action) {
        // The main loop only goes away when the program is quitting.
        let _ = self.actions.send(action);
    }

    fn gpu_menu(&self) -> Option<MenuItem<Self>> {
        if !self.latest.can_limit_gpu() {
            return None;
        }
        let control = self.latest.control;
        let target = control.map_or(DEFAULT_TARGET, |c| c.target);
        let auto = control.is_some_and(|c| c.auto);
        let presets = radio(
            Preset::ALL.map(|p| (p.title().to_string(), p)),
            control.map(|c| c.preset),
            Action::Preset,
        );
        let targets = radio(TARGETS.map(|t| (format!("{t} °C"), t)), Some(target), move |t| {
            Action::Auto(auto, t)
        });
        let submenu = vec![
            presets,
            MenuItem::Separator,
            CheckmarkItem {
                label: format!("Automatic above {target} °C"),
                checked: auto,
                activate: Box::new(move |tray: &mut Self| tray.send(Action::Auto(!auto, target))),
                ..Default::default()
            }
            .into(),
            SubMenu {
                label: "Automatic temperature".into(),
                submenu: vec![targets],
                ..Default::default()
            }
            .into(),
        ];
        Some(SubMenu { label: "GPU power".into(), submenu, ..Default::default() }.into())
    }
}

impl Tray for TrayIcon {
    fn id(&self) -> String {
        match self.show {
            Show::Gpu => "ember-gpu".into(),
            Show::Cpu => "ember-cpu".into(),
            Show::Hottest | Show::Both => "ember".into(),
        }
    }

    fn title(&self) -> String {
        "Ember".into()
    }

    fn category(&self) -> Category {
        Category::Hardware
    }

    fn icon_pixmap(&self) -> Vec<Icon> {
        let (celsius, colour) = self.headline();
        icon::badge(celsius, colour)
    }

    fn tool_tip(&self) -> ToolTip {
        let degrees = |c: Option<f32>| c.map_or("–".into(), |c| format!("{c:.0} °C"));
        let gpu = ember_core::gpu::hottest(&self.latest.gpus);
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
        menu.extend(self.gpu_menu());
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
