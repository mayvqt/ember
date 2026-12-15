# Ember

Lightweight temperature monitor for Linux. Your CPU or GPU temperature sits in
the system tray, a click opens a window with everything else, and you can cap
your GPU's power to run cooler and quieter. Made for KDE Plasma and MangoWM on
Arch; any bar with a StatusNotifierItem tray should work.

- CPU, GPU, NVMe, SATA and motherboard temperatures
- GPU power draw, clock and fan speed
- Notifications when something stays hot
- GPU power presets, and an automatic mode that holds a temperature you choose

## Install

On Arch, build the package and start the tray now and at every login:

```sh
git clone https://github.com/mayvqt/ember.git
cd ember/packaging
makepkg -si
systemctl --user enable --now ember
```

If your compositor does not start systemd's `graphical-session.target`, start
`ember` from its autostart instead, such as `exec_once = ember` in MangoWM.

`sudo pacman -Rns ember-monitor-git` removes it. Stop `emberd.service` first if
you have a preset active, so your card gets its default limit back.

## GPU power

| Preset | Share of the card's default limit |
| ------ | --------------------------------- |
| Full   | 100%                              |
| Quiet  | 85%                               |
| Cool   | 70%                               |

Automatic mode starts from your preset. Above your chosen temperature it lowers
the limit in 5% steps, to no less than 60%, and raises it again once the card is
8 °C below.

- Each card has its own lowest limit. Many recent Radeons allow only about 10%
  below default, so Quiet and Cool end up the same there.
- Many laptop GPUs have a fixed limit. Ember then shows readings only.
- AMD support follows the kernel's documented interface but has not been tried
  on a real card yet. Reports are welcome.
- A GPU that hybrid graphics has powered down is shown as asleep and left
  alone, because reading it would wake it.

Setting a limit needs root, so a small system service, `emberd`, does that part.
It starts when Ember first asks for it and accepts changes only from whoever is
logged in at the PC; anyone else needs an administrator's password. Until you
pick a preset it changes nothing.

## Development

`scripts/check` runs everything CI does. `cargo run -p ember -- status` prints
the readings once, which is also useful in a bug report. The power controls need
the installed package, since D-Bus and polkit only trust files in `/usr`.

## Licence

BSD-2-Clause. The window includes the [Inter](https://rsms.me/inter/) typeface
under the SIL Open Font License.
